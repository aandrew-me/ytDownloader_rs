//! Pull bounded chunks on demand. Only the worker owns the files and decodes data.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
use ytdownloader_core::{
    media::Playback,
    ytdlp::{CancelHandle, ProgressEvent, YtdlError},
};

const LOST: YtdlError = YtdlError::Media(
    "Playback was interrupted or buffered data was lost. Reload the page and start saving earlier.",
);
type Request = (&'static str, mpsc::Sender<String>);
struct Reader {
    tx: async_channel::Sender<Request>,
    follow: bool,
    seen: std::sync::Mutex<std::collections::HashSet<String>>,
    capture: super::frames::Capture,
}

impl BrowserView {
    pub(super) fn playback(
        &self,
        player: (u32, u32),
        follow: bool,
        cx: &mut Context<Self>,
    ) -> Arc<dyn Playback> {
        let (tx, rx) = async_channel::bounded::<Request>(2);
        let epoch = self.guest_navigation.load(Ordering::Acquire);
        let generation = self.generation;
        let page = self.current.clone();
        static NEXT_OWNER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let owner = NEXT_OWNER.fetch_add(1, Ordering::Relaxed);
        let (frame, id) = player;
        cx.spawn(async move |view, cx| {
            while let Ok((action, reply)) = rx.recv().await {
                if view
                    .update(cx, |v, cx| {
                        if v.generation != generation
                            || epoch != v.guest_navigation.load(Ordering::Acquire)
                            || (!matches!(action, "stop" | "restore") && v.live_url(cx) != page)
                        {
                            return;
                        }
                        if let Some(guest) = &v.guest {
                            let raw = guest.read(cx).raw();
                            if frame != 0 {
                                if let Some(seq) = v.capture.request(frame, reply) {
                                    let script = format!(r#"window.__ytdRoute?.({{ytdFrame:{frame},seq:{seq},id:{id},owner:{owner},action:"{action}"}})"#);
                                    let _ = raw.evaluate_script(&script);
                                }
                                return;
                            }
                            let script = format!(r#"window.__ytdPlayback?.("{action}",{id},{owner})"#);
                            let _ = raw.evaluate_script_with_callback(
                                &script,
                                move |json| {
                                    let _ = reply.send(json);
                                },
                            );
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Arc::new(Reader {
            tx,
            follow,
            seen: Default::default(),
            capture: self.capture.clone(),
        })
    }
}

impl Reader {
    fn read(&self, action: &'static str, cancel: &CancelHandle) -> Result<Value, YtdlError> {
        let (tx, rx) = mpsc::channel();
        self.tx.try_send((action, tx)).map_err(|_| LOST)?;
        for _ in 0..100 {
            if cancel.is_cancelled() {
                return Err(YtdlError::Cancelled);
            }
            if cancel.is_paused() {
                return Err(YtdlError::Paused);
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(raw) if raw.len() < 400_000 => {
                    return serde_json::from_str::<Value>(&raw)
                        .ok()
                        .filter(Value::is_object)
                        .ok_or(LOST);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                _ => return Err(LOST),
            }
        }
        Err(LOST)
    }

    fn drain(
        &self,
        dir: &Path,
        cancel: &CancelHandle,
        report: &mut dyn FnMut(ProgressEvent),
    ) -> Result<Vec<PathBuf>, YtdlError> {
        let start = self.read("start", cancel)?;
        let mut paths = vec![dir.join("video")];
        if start["audio"] == true {
            paths.push(dir.join("audio"));
        }
        let mut files = paths
            .iter()
            .map(File::create)
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|_| LOST)?;
        let mut last = Instant::now();
        loop {
            let item = self.read("take", cancel)?;
            if let Some(data) = item["data"].as_str() {
                let index = match item["kind"].as_str() {
                    Some("video") => 0,
                    Some("audio") => 1,
                    _ => return Err(LOST),
                };
                let bytes = STANDARD.decode(data).map_err(|_| LOST)?;
                if bytes.is_empty() || bytes.len() > 256 * 1024 {
                    return Err(LOST);
                }
                files
                    .get_mut(index)
                    .ok_or(LOST)?
                    .write_all(&bytes)
                    .map_err(|_| LOST)?;
                last = Instant::now();
            } else {
                if item["done"] == true
                    && files
                        .iter()
                        .all(|f| f.metadata().is_ok_and(|m| m.len() > 0))
                {
                    return Ok(paths);
                }
                if item["ended"] == true || last.elapsed() > Duration::from_secs(35) {
                    return Err(LOST);
                }
                report(ProgressEvent {
                    percent: item["percent"].as_f64().map(|p| p.clamp(0., 99.) as f32),
                    status: Some("Saving playback…".into()),
                    ..Default::default()
                });
                std::thread::sleep(Duration::from_millis(150));
            }
        }
    }
}

impl Playback for Reader {
    fn follows_hls(&self) -> bool {
        self.follow
    }
    fn begin(&self, cancel: &CancelHandle) -> Result<(), YtdlError> {
        self.seen.lock().map_err(|_| LOST)?.clear();
        // A cancelled read can race a successful JS acquisition. Cleanup
        // is owner-checked in the frame, even when the reply was lost.
        self.read("follow", cancel)
            .map(|_| ())
            .inspect_err(|_| self.finish())
    }
    fn finish(&self) {
        let _ = self.tx.try_send(("restore", mpsc::channel().0));
    }
    fn wait_for(
        &self,
        url: &Url,
        range: Option<(u64, u64)>,
        cancel: &CancelHandle,
    ) -> Result<(), YtdlError> {
        let target = match range {
            Some((a, b)) => format!("{url} bytes={a}-{b}"),
            None => url.to_string(),
        };
        let start = Instant::now();
        loop {
            if self.capture.received(&target)
                || self.seen.lock().map_err(|_| LOST)?.contains(&target)
            {
                return Ok(());
            }
            let batch = self.read("seen", cancel)?;
            if let Some(entries) = batch["entries"].as_array() {
                let mut seen = self.seen.lock().map_err(|_| LOST)?;
                for value in entries
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|s| s.len() <= 4200)
                {
                    if seen.len() >= 12000 {
                        seen.clear();
                    }
                    seen.insert(value.to_owned());
                }
                if seen.contains(&target) {
                    return Ok(());
                }
            }
            if start.elapsed() > Duration::from_secs(30)
                || (batch["ended"] == true && batch["more"] != true)
            {
                return Err(YtdlError::Media(
                    "The player did not request the selected segments. Match the player's quality or choose the MSE player.",
                ));
            }
            if batch["more"] != true {
                std::thread::sleep(Duration::from_millis(150));
            }
        }
    }

    fn save(
        &self,
        folder: &Path,
        cancel: &CancelHandle,
        report: &mut dyn FnMut(ProgressEvent),
    ) -> Result<Vec<PathBuf>, YtdlError> {
        let result = self.drain(folder, cancel, report);
        let _ = self.tx.try_send(("stop", mpsc::channel().0));
        result
    }
}
