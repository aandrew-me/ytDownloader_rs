use super::*;
use crate::{
    binaries::BinaryPaths,
    http, subprocess,
    ytdlp::{ProgressEvent, new_command, sanitize_filename_part},
};
use reqwest::{blocking::Response, header};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

const NETWORK_MESSAGE: &str = "Media transfer failed. Restart playback and scan again.";
const NETWORK: YtdlError = YtdlError::Media(NETWORK_MESSAGE);
const ACCESS: YtdlError = YtdlError::Media(
    "The site refused the media request. Restart playback or use Save as it plays.",
);
const DISK: YtdlError = YtdlError::Media(
    "Could not write the media file. Check the download folder and available space.",
);
const MUX: YtdlError = YtdlError::Media("FFmpeg could not combine the downloaded media tracks.");

fn check(cancel: &CancelHandle) -> Result<()> {
    if cancel.is_cancelled() {
        Err(YtdlError::Cancelled)
    } else if cancel.is_paused() {
        Err(YtdlError::Paused)
    } else {
        Ok(())
    }
}

impl BrowserMedia {
    fn request(
        &self,
        part: &Part,
        hosts: &HashSet<Origin>,
        proxy: &ProxyPolicy,
        cancel: &CancelHandle,
    ) -> Result<Response> {
        let mut url = part.url.clone();
        for _ in 0..=5 {
            check(cancel)?;
            if (!self.allowed.contains(&url.origin()) && !hosts.contains(&url.origin()))
                || (self.url.scheme() == "https" && url.scheme() != "https")
            {
                return Err(YtdlError::Media(
                    "Start playback so the browser can verify the media host, then scan again.",
                ));
            }
            let origin = self.page.ascii_serialization();
            let mut request = http::pooled_get(url.as_str(), proxy, http::Redirects::None)
                .map_err(|_| NETWORK)?
                .header(header::REFERER, format!("{origin}/"))
                .header(header::USER_AGENT, &self.agent)
                .header(header::ACCEPT_ENCODING, "identity");
            if url.origin() != self.page {
                request = request.header(header::ORIGIN, &origin);
            }
            if let Some((a, b)) = part.range {
                request = request.header(header::RANGE, format!("bytes={a}-{b}"));
            }
            let response = request.send().map_err(|_| NETWORK)?;
            match response.status().as_u16() {
                301 | 302 | 303 | 307 | 308 => {
                    let target = response
                        .headers()
                        .get(header::LOCATION)
                        .and_then(|h| h.to_str().ok())
                        .ok_or(NETWORK)?;
                    url = join(&url, target)?;
                }
                401 | 403 => return Err(ACCESS),
                200 if part.range.is_none() => return Ok(response),
                206 if part.range.is_some() => {
                    let (a, b) = part.range.ok_or(INVALID)?;
                    let range = response
                        .headers()
                        .get(header::CONTENT_RANGE)
                        .and_then(|h| h.to_str().ok())
                        .ok_or(NETWORK)?;
                    if !range.starts_with(&format!("bytes {a}-{b}/")) {
                        return Err(NETWORK);
                    }
                    return Ok(response);
                }
                _ => return Err(NETWORK),
            }
        }
        Err(NETWORK)
    }

    pub(super) fn manifest(
        &self,
        url: &Url,
        proxy: &ProxyPolicy,
        cancel: &CancelHandle,
    ) -> Result<(Url, String)> {
        let response = self.request(
            &Part {
                url: url.clone(),
                range: None,
            },
            &HashSet::new(),
            proxy,
            cancel,
        )?;
        let url = response.url().clone();
        let data = http::read_limited(response, 4 * 1024 * 1024).map_err(|_| NETWORK)?;
        Ok((url, String::from_utf8(data).map_err(|_| INVALID)?))
    }

    fn parts(
        &self,
        track: &Track,
        proxy: &ProxyPolicy,
        cancel: &CancelHandle,
    ) -> Result<Vec<Part>> {
        match &track.source {
            Source::File => Ok(vec![Part {
                url: self.url.clone(),
                range: None,
            }]),
            Source::Parts(parts) => Ok(parts.clone()),
            Source::Playlist(url) => {
                let (base, text) = self.manifest(url, proxy, cancel)?;
                match hls::parse(&base, &text)?.tracks.pop().map(|t| t.source) {
                    Some(Source::Parts(parts)) => Ok(parts),
                    _ => Err(INVALID),
                }
            }
        }
    }

    fn download_part(
        &self,
        part: &Part,
        hosts: &HashSet<Origin>,
        file: &mut File,
        proxy: &ProxyPolicy,
        cancel: &CancelHandle,
        mut report: impl FnMut(f32),
    ) -> Result<()> {
        let start = file.stream_position().map_err(|_| DISK)?;
        for attempt in 0..3 {
            check(cancel)?;
            if attempt > 0 {
                file.set_len(start).map_err(|_| DISK)?;
                file.seek(SeekFrom::Start(start)).map_err(|_| DISK)?;
                std::thread::sleep(Duration::from_millis(250 * attempt));
            }
            let mut response = match self.request(part, hosts, proxy, cancel) {
                Err(YtdlError::Media(NETWORK_MESSAGE)) => continue,
                other => other?,
            };
            if response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|s| s.starts_with("text/html") || s.starts_with("application/json"))
            {
                return Err(ACCESS);
            }
            let size = part
                .range
                .map(|(a, b)| b - a + 1)
                .or_else(|| response.content_length());
            let mut buf = vec![0; 128 * 1024];
            let mut written = 0u64;
            loop {
                check(cancel)?;
                match response.read(&mut buf) {
                    Ok(0) if written > 0 && size.is_none_or(|n| n == written) => return Ok(()),
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        written += n as u64;
                        if size.is_some_and(|s| written > s) {
                            return Err(NETWORK);
                        }
                        file.write_all(&buf[..n]).map_err(|_| DISK)?;
                        if let Some(total) = size {
                            report(written as f32 / total as f32);
                        }
                    }
                }
            }
        }
        Err(NETWORK)
    }
}

#[derive(Clone)]
pub struct MediaJob {
    pub media: Arc<BrowserMedia>,
    pub quality: usize,
    pub playback: Option<Arc<dyn Playback>>,
}

pub trait Playback: Send + Sync {
    /// HLS follows browser requests in playlist order, independently of MSE.
    fn follows_hls(&self) -> bool {
        false
    }
    fn begin(&self, _cancel: &CancelHandle) -> Result<()> {
        Err(INVALID)
    }
    fn wait_for(
        &self,
        _url: &Url,
        _range: Option<(u64, u64)>,
        _cancel: &CancelHandle,
    ) -> Result<()> {
        Err(INVALID)
    }
    fn finish(&self) {}

    fn save(
        &self,
        folder: &Path,
        cancel: &CancelHandle,
        report: &mut dyn FnMut(ProgressEvent),
    ) -> Result<Vec<PathBuf>>;
}

struct Restore<'a>(&'a dyn Playback);
impl Drop for Restore<'_> {
    fn drop(&mut self) {
        self.0.finish();
    }
}

impl MediaJob {
    pub fn run(
        &self,
        binaries: &BinaryPaths,
        proxy: &ProxyPolicy,
        dir: &Path,
        title: &str,
        cancel: &CancelHandle,
        mut report: impl FnMut(ProgressEvent),
    ) -> Result<PathBuf> {
        check(cancel)?;
        fs::create_dir_all(dir).map_err(|_| DISK)?;
        let temp = tempfile::Builder::new()
            .prefix(".yt-media-")
            .tempdir_in(dir)
            .map_err(|_| DISK)?;
        report(ProgressEvent {
            status: Some("Downloading…".into()),
            ..Default::default()
        });
        let mut inputs = vec![];
        // MSE can carry WebM codecs such as VP8 which MP4 cannot mux.
        let mut ext = String::from("mkv");
        let mut direct = false;
        if let Some(playback) = &self.playback
            && !playback.follows_hls()
        {
            inputs = playback.save(temp.path(), cancel, &mut report)?;
        } else {
            if self.media.catalog.get().is_none() {
                self.media.inspect(proxy)?;
            }
            let catalog = self.media.catalog.get().ok_or(INVALID)?;
            let selected = catalog.tracks.get(self.quality).ok_or(INVALID)?;
            direct = matches!(selected.source, Source::File);
            ext.clone_from(&selected.format.ext);
            let mut tracks = vec![self.media.parts(selected, proxy, cancel)?];
            if !selected.format.has_audio()
                && let Some(audio) = catalog
                    .tracks
                    .iter()
                    .find(|a| a.format.is_audio_only() && a.group == selected.group)
            {
                tracks.push(self.media.parts(audio, proxy, cancel)?);
                if ext == "webm" && audio.format.ext != "webm" {
                    ext = "mkv".into();
                }
            }
            let follow = self.playback.as_deref();
            if let Some(player) = follow {
                if self.media.kind != "HLS" {
                    return Err(INVALID);
                }
                player.begin(cancel)?;
            }
            let _restore = follow.map(Restore);
            let total = tracks.iter().map(Vec::len).sum::<usize>() as f32;
            let mut done = 0.;
            let mut files = Vec::new();
            for _ in &tracks {
                let path = temp.path().join(format!("track{}", inputs.len()));
                files.push(File::create(&path).map_err(|_| DISK)?);
                inputs.push(path);
            }
            // Consume both renditions as playback advances, before the
            // browser's bounded request history evicts early audio.
            let hosts: Vec<_> = tracks
                .iter()
                .map(|parts| self.media.segment_hosts(parts))
                .collect();
            let mut positions = vec![0usize; tracks.len()];
            while let Some(index) = (0..tracks.len())
                .filter(|&i| positions[i] < tracks[i].len())
                .min_by_key(|&i| (positions[i] as u64 * MAX_PARTS as u64) / tracks[i].len() as u64)
            {
                let part = &tracks[index][positions[index]];
                if let Some(player) = follow {
                    player.wait_for(&part.url, part.range, cancel)?;
                }
                self.media.download_part(
                    part,
                    &hosts[index],
                    &mut files[index],
                    proxy,
                    cancel,
                    |fraction| {
                        report(ProgressEvent {
                            percent: Some(99. * (done + fraction) / total),
                            ..Default::default()
                        })
                    },
                )?;
                positions[index] += 1;
                done += 1.;
            }
        }
        check(cancel)?;
        let output = if direct {
            inputs.pop().ok_or(INVALID)?
        } else {
            report(ProgressEvent {
                status: Some("Merging…".into()),
                ..Default::default()
            });
            let file = temp.path().join(format!("output.{ext}"));
            mux(binaries, &inputs, &file, cancel)?;
            file
        };
        check(cancel)?;
        let title = sanitize_filename_part(title);
        let title = title
            .trim_matches([' ', '.'])
            .chars()
            .take(120)
            .collect::<String>();
        let stem = if title.is_empty() { "Video" } else { &title };
        let mut output = tempfile::TempPath::try_from_path(output).map_err(|_| DISK)?;
        for i in 0..10000 {
            let suffix = if i == 0 {
                String::new()
            } else {
                format!(" ({i})")
            };
            let limit = 255usize.saturating_sub(suffix.len() + 1 + ext.len());
            let stem = stem[..stem.floor_char_boundary(limit)].trim_end_matches([' ', '.']);
            let path = dir.join(format!("{stem}{suffix}.{ext}"));
            match output.persist_noclobber(&path) {
                Ok(()) => return Ok(path),
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => output = e.path,
                Err(_) => return Err(DISK),
            }
        }
        Err(DISK)
    }
}

fn mux(
    binaries: &BinaryPaths,
    inputs: &[PathBuf],
    file: &Path,
    cancel: &CancelHandle,
) -> Result<()> {
    let ffmpeg = binaries
        .ffmpeg
        .as_deref()
        .ok_or(YtdlError::Media("Install FFmpeg to merge media tracks."))?;
    let mut cmd = new_command(ffmpeg);
    cmd.args(["-nostdin", "-v", "error", "-n"]);
    for input in inputs {
        cmd.args([
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "mov,matroska,webm,mpegts,aac,mp3,mpeg,ogg,flac",
            "-i",
        ])
        .arg(input);
    }
    if inputs.len() == 2 {
        cmd.args(["-map", "0:v:0", "-map", "1:a:0"]);
    }
    cmd.args(["-c", "copy"]).arg(file).stdin(Stdio::null());
    let output = subprocess::capture(&mut cmd, cancel).map_err(|_| MUX)?;
    check(cancel)?;
    if !output.status.success() || !file.metadata().is_ok_and(|m| m.len() > 0) {
        return Err(MUX);
    }
    Ok(())
}
