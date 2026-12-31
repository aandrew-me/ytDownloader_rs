//! Blocking work for one listing, destination scan, or download.
use super::source::{self, Listing};
use super::{Entry, Options, Settings};
use crate::binaries::BinaryPaths;
use crate::config::{AppConfig, ProxyPolicy};
use crate::history::HistoryItem;
use crate::subprocess::{self, CancelHandle};
use crate::ytdlp::{YtdlError, new_command};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

pub const VIDEO_FORMATS: &[&str] = &["auto", "mp4", "mkv", "webm"];
pub const AUDIO_FORMATS: &[&str] = &["m4a", "mp3", "opus", "flac", "wav"];
pub const RESOLUTIONS: &[&str] = &[
    "best", "144", "240", "360", "480", "720", "1080", "1440", "2160", "4320",
];
pub const BITRATES: &[&str] = &["best", "96", "128", "192", "256", "320"];
pub const CODECS: &[&str] = &["auto", "h264", "hevc", "vp9", "av1"];
pub const FRAME_RATES: &[&str] = &["best", "30", "60"];

impl Options {
    pub fn normalize(&mut self) {
        fn validate(value: &mut String, choices: &[&str]) {
            if !choices.contains(&value.as_str()) {
                *value = choices[0].to_owned()
            }
        }
        fn language(value: &mut String) {
            let mut parts = value.split('-');
            let lang = parts.next().unwrap_or_default();
            if !(2..=3).contains(&lang.len())
                || !lang.bytes().all(|c| c.is_ascii_lowercase())
                || !parts.all(|s| {
                    (2..=8).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric())
                })
            {
                value.clear();
            }
        }
        language(&mut self.audio_language);
        if self.media_type == "audio" {
            validate(&mut self.format, AUDIO_FORMATS);
            validate(&mut self.quality, BITRATES);
            if matches!(self.format.as_str(), "wav" | "flac") {
                self.quality = "best".into()
            }
            self.codec = "auto".into();
            self.frame_rate = "best".into();
            self.subtitles.clear();
        } else {
            self.media_type = "video".into();
            validate(&mut self.format, VIDEO_FORMATS);
            validate(&mut self.quality, RESOLUTIONS);
            validate(&mut self.codec, CODECS);
            validate(&mut self.frame_rate, FRAME_RATES);
            language(&mut self.subtitles);
        }
    }

    pub(super) fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        let audio = self.media_type == "audio";
        if !self.audio_language.is_empty() {
            let filter = format!("[language^={}]", self.audio_language);
            args.extend([
                "-f".into(),
                if audio {
                    format!("ba{filter}/b{filter}/ba/b")
                } else {
                    format!("bv+ba{filter}/b{filter}/bv*+ba/b")
                },
            ]);
        }
        if audio {
            let quality = if self.quality == "best" {
                "0".into()
            } else {
                format!("{}K", self.quality)
            };
            args.extend([
                "-x".into(),
                "--audio-format".into(),
                self.format.clone(),
                "--audio-quality".into(),
                quality,
            ]);
            return args;
        }
        let mut sort = Vec::new();
        if self.quality != "best" {
            sort.push(format!("res:{}", self.quality))
        }
        if self.codec != "auto" {
            sort.push(format!("vcodec:{}", self.codec))
        }
        if self.frame_rate != "best" {
            sort.push(format!("fps:{}", self.frame_rate))
        }
        if !sort.is_empty() {
            args.extend(["-S".into(), sort.join(",")])
        }
        if self.format != "auto" {
            args.extend([
                "--merge-output-format".into(),
                self.format.clone(),
                "--recode-video".into(),
                self.format.clone(),
            ])
        }
        if !self.subtitles.is_empty() {
            args.extend([
                "--write-subs".into(),
                "--write-auto-subs".into(),
                "--sub-langs".into(),
                self.subtitles.clone(),
            ])
        }
        args
    }
}

fn media_file(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "mp4"
            | "mkv"
            | "webm"
            | "mov"
            | "avi"
            | "flv"
            | "m4v"
            | "mpg"
            | "mpeg"
            | "ts"
            | "m2ts"
            | "3gp"
            | "ogv"
            | "wmv"
            | "mp3"
            | "m4a"
            | "aac"
            | "opus"
            | "ogg"
            | "oga"
            | "flac"
            | "wav"
            | "wma"
            | "mka"
            | "aiff"
    )
}

fn marker(path: &Path) -> Option<&str> {
    let (_, id) = path
        .file_stem()?
        .to_str()?
        .strip_suffix(']')?
        .rsplit_once('[')?;
    (!id.is_empty() && !id.contains([']', '\\', '/']) && !id.contains(char::is_whitespace))
        .then_some(id)
}

pub(super) fn existing_ids<'a>(
    dir: &Path,
    create_directory: bool,
    entries: impl Iterator<Item = &'a Entry>,
    history: &[HistoryItem],
    cancel: &CancelHandle,
) -> Result<HashSet<String>, String> {
    let mut ids = HashSet::new();
    let mut stack = vec![dir.to_owned()];
    let unavailable = |e: std::io::Error| format!("{} — {e}", dir.display());
    if cancel.is_cancelled() {
        return Err("cancel".into());
    }
    // Never recreate an established destination that may be offline.
    if create_directory {
        std::fs::create_dir_all(dir).map_err(unavailable)?;
    }
    while let Some(path) = stack.pop() {
        for file in path.read_dir().map_err(unavailable)? {
            if cancel.is_cancelled() {
                return Err("cancel".into());
            }
            let file = file.map_err(unavailable)?;
            let ty = file.file_type().map_err(unavailable)?;
            if ty.is_dir() && !ty.is_symlink() {
                stack.push(file.path())
            } else if ty.is_file()
                && media_file(&file.path())
                && let Some(id) = marker(&file.path())
            {
                ids.insert(id.to_owned());
            }
        }
    }
    let by_url: HashMap<_, _> = entries.map(|e| (e.url.as_str(), e.id.as_str())).collect();
    let root = dir.canonicalize().map_err(unavailable)?;
    for item in history {
        if cancel.is_cancelled() {
            return Err("cancel".into());
        }
        let raw = if item.file_path.is_empty() {
            &item.filename
        } else {
            &item.file_path
        };
        let path = dir.join(raw);
        if !path.starts_with(dir) || !media_file(&path) {
            continue;
        }
        let name = marker(&path);
        let explicit = item
            .extra
            .get("videoId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let listed = source::item_url(&item.url).and_then(|u| by_url.get(u.as_str()).copied());
        let yt = source::youtube_id(&item.url);
        let url_id = listed.or(yt.as_deref());
        if explicit.zip(url_id).is_some_and(|(a, b)| a != b) {
            continue;
        }
        let Some(id) = explicit.or(url_id).or(name) else {
            continue;
        };
        if name.is_some_and(|n| {
            n != id
                && (!listed.is_some_and(|l| l.starts_with("source-")) || n.starts_with("source-"))
        }) {
            continue;
        }
        if !ids.contains(id)
            && path
                .canonicalize()
                .is_ok_and(|p| p.starts_with(&root) && p.is_file())
        {
            ids.insert(id.to_owned());
        }
    }
    Ok(ids)
}

pub struct Runtime {
    pub binaries: BinaryPaths,
    pub config: AppConfig,
    pub proxy: ProxyPolicy,
    pub history: Arc<Vec<HistoryItem>>,
}

impl Runtime {
    fn run(
        &self,
        args: &[String],
        url: &str,
        cancel: &CancelHandle,
        timeout: Duration,
        error: &str,
    ) -> Result<Vec<u8>, String> {
        let path = self
            .binaries
            .yt_dlp
            .as_deref()
            .ok_or_else(|| YtdlError::YtDlpNotFound.to_string())?;
        let prepared = self
            .config
            .cookie_args()
            .map_err(|_| crate::config::COOKIE_PREPARATION_ERROR.to_string())?;
        let mut cmd = new_command(path);
        cmd.stdin(Stdio::null())
            .arg("--ignore-config")
            .args(prepared.iter());
        if let Some(proxy) = self.proxy.url() {
            cmd.args(["--proxy", proxy]);
        } else if self.proxy == ProxyPolicy::Direct {
            cmd.args(["--proxy", ""]);
        }
        if let Some(ffmpeg) = &self.binaries.ffmpeg {
            cmd.arg("--ffmpeg-location").arg(ffmpeg);
        }
        if let Some(js) = &self.binaries.js_runtime {
            cmd.args(["--no-js-runtimes", "--js-runtime", js]);
        }
        cmd.args(args).args(["--", url]);
        let (done, rx) = std::sync::mpsc::channel::<()>();
        let output = std::thread::scope(|scope| {
            scope.spawn(move || {
                if matches!(
                    rx.recv_timeout(timeout),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ) {
                    cancel.cancel()
                }
            });
            let output = subprocess::capture(&mut cmd, cancel);
            drop(done);
            output
        })
        .map_err(|e| e.to_string())?;
        if !output.status.success() || cancel.is_cancelled() {
            return Err(error.into());
        }
        Ok(output.stdout)
    }

    fn list(&self, source: &str, cancel: &CancelHandle) -> Result<Listing, String> {
        let (url, yt) = source::listing_url(source)?;
        let mut args = vec![
            "--yes-playlist".into(),
            "--flat-playlist".into(),
            "--dump-single-json".into(),
        ];
        if yt {
            args.extend([
                "--compat-options".into(),
                "no-youtube-unavailable-videos".into(),
            ])
        }
        let output = self.run(&args, &url, cancel, Duration::from_secs(180), "checkFailed")?;
        source::parse_listing(&output, yt)
    }

    fn download(
        &self,
        settings: &Settings,
        entry: &Entry,
        cancel: &CancelHandle,
    ) -> Result<HistoryItem, String> {
        let url = source::item_url(&entry.url).ok_or("invalidUrl")?;
        if entry.unverified || !source::valid_id(&entry.id) {
            return Err("invalidUrl".into());
        }
        let mut args: Vec<_> = [
            "--no-playlist",
            "--no-simulate",
            "--no-progress",
            "--no-overwrites",
            "--windows-filenames",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        args.extend(settings.download_options.args());
        args.extend([
            "-P".into(),
            settings.directory.clone(),
            "-o".into(),
            format!("%(title).160s [{}].%(ext)s", entry.id),
            "--print".into(),
            "after_move:%(filepath)j".into(),
        ]);
        let output = self.run(
            &args,
            url.as_str(),
            cancel,
            Duration::from_secs(1800),
            "Could not download the video. Check the connection and destination folder.",
        )?;
        let line = output
            .rsplit(|c| *c == b'\n')
            .find(|s| !s.trim_ascii().is_empty())
            .unwrap_or_default();
        verify_download(Path::new(&settings.directory), entry, line)
    }
}

pub(super) fn verify_download(
    dir: &Path,
    entry: &Entry,
    line: &[u8],
) -> Result<HistoryItem, String> {
    const ERROR: &str = "Could not verify the downloaded file.";
    let file_path: String = serde_json::from_slice(line).map_err(|_| ERROR)?;
    let path = Path::new(&file_path);
    if !path.is_absolute() || path.parent() != Some(dir) {
        return Err(ERROR.into());
    }
    let metadata = path.symlink_metadata().map_err(|_| ERROR)?;
    if !metadata.is_file() {
        return Err(ERROR.into());
    }
    Ok(HistoryItem {
        title: entry.title.clone(),
        url: entry.url.clone(),
        filename: path
            .file_name()
            .ok_or(ERROR)?
            .to_string_lossy()
            .into_owned(),
        format: path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        file_size: metadata.len(),
        file_path,
        ..Default::default()
    })
}

pub(super) enum Task {
    Inspect {
        source: Option<String>,
        pending: Vec<Entry>,
    },
    Download(Entry),
}

pub struct Work {
    pub(super) task: Task,
    pub(super) settings: Settings,
    pub(super) create_directory: bool,
    pub(super) cancel: CancelHandle,
}

pub(super) enum Outcome {
    Inspected {
        listing: Option<Listing>,
        existing: Result<HashSet<String>, String>,
    },
    Downloaded(HistoryItem),
}

pub struct Completion(pub(super) Result<Outcome, String>);

impl Work {
    pub fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
    pub fn run(self, rt: Runtime) -> Completion {
        if self.cancelled() {
            return Completion(Err("cancel".into()));
        }
        Completion(match self.task {
            Task::Download(entry) => rt
                .download(&self.settings, &entry, &self.cancel)
                .map(Outcome::Downloaded),
            Task::Inspect { source, pending } => source
                .map(|url| rt.list(&url, &self.cancel))
                .transpose()
                .map(|listing| {
                    let entries = pending
                        .iter()
                        .chain(listing.iter().flat_map(|l| l.entries.iter()));
                    let existing = existing_ids(
                        Path::new(&self.settings.directory),
                        self.create_directory,
                        entries,
                        &rt.history,
                        &self.cancel,
                    );
                    Outcome::Inspected { listing, existing }
                }),
        })
    }
}
