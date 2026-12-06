//! yt-dlp URL validation, metadata fetching, download execution, and progress parsing.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;
use url::Url;

use crate::args::parse_custom_args;
use crate::binaries::{BinaryPaths, safe_cwd};
use crate::formats::VideoMetadata;
use crate::logs::{LogBuffer, LogLevel};
use crate::utils::{build_codec_filter, time_to_seconds};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Error)]
pub enum YtdlError {
    #[error("Invalid URL. Please provide a valid http:// or https:// video link.")]
    InvalidUrl,
    #[error("This link is a playlist. Playlist support will be added in a later wave.")]
    PlaylistUrl,
    #[error("yt-dlp binary not found. Install yt-dlp or place ytdlp.exe in ~/.ytDownloader.")]
    YtDlpNotFound,
    #[error("Failed to run yt-dlp: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("Failed to parse yt-dlp metadata: {0}")]
    Parse(String),
    #[error("{0}")]
    ProcessFailed(String),
    #[error("Download paused")]
    Paused,
    #[error("Download cancelled")]
    Cancelled,
}

/// Validates and normalizes a video URL.
pub fn validate_url(raw: &str) -> Result<String, YtdlError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(YtdlError::InvalidUrl);
    }
    let parsed = Url::parse(trimmed).map_err(|_| YtdlError::InvalidUrl)?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(YtdlError::InvalidUrl);
    }
    Ok(parsed.to_string())
}

/// Extracts deduplicated HTTP(S) URLs from multi-line or whitespace-separated text.
pub fn extract_urls_from_text(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    for token in text.split_whitespace() {
        if let Ok(u) = validate_url(token)
            && seen.insert(u.clone())
        {
            urls.push(u);
        }
    }
    urls
}

/// Detects playlist URLs matching `isPlaylistUrl` in `src/renderer.js`.
pub fn is_playlist_url(raw_url: &str) -> bool {
    let Ok(u) = Url::parse(raw_url) else {
        return false;
    };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let path = u.path().to_ascii_lowercase();

    if host.contains("youtube.com") || host.contains("youtu.be") {
        if path.contains("/playlist") {
            return true;
        }
        if u.query_pairs().any(|(k, _)| k == "list") {
            let has_v_param = u.query_pairs().any(|(k, _)| k == "v");
            let is_short_yt = host.contains("youtu.be") && path.len() > 1;
            let is_video_path = ["/shorts/", "/embed/", "/live/", "/v/"]
                .iter()
                .any(|p| path.starts_with(p) && path.len() > p.len());
            return !(has_v_param || is_short_yt || is_video_path);
        }
        return false;
    }

    if host.contains("soundcloud.com") && path.contains("/sets/") {
        return true;
    }
    path.contains("/playlist/") || path.contains("/album/")
}

pub(crate) fn new_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(safe_cwd());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub(crate) fn download_output_lines(pipe: impl Read) -> impl Iterator<Item = String> {
    // ffmpeg and custom tools can still emit non-UTF-8 bytes. Keep draining the pipe.
    BufReader::new(pipe)
        .split(b'\n')
        .map_while(Result::ok)
        .map(|line| String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(&line)).into_owned())
}

/// Fetches video metadata synchronously via `yt-dlp -j --no-playlist`.
pub fn fetch_metadata(binaries: &BinaryPaths, url: &str) -> Result<VideoMetadata, YtdlError> {
    fetch_metadata_with_opts(binaries, url, None, &[], None)
}

/// Fetches video metadata with optional proxy, cookies, and live log recording.
pub fn fetch_metadata_with_opts(
    binaries: &BinaryPaths,
    url: &str,
    proxy: Option<&str>,
    cookie_args: &[String],
    logs: Option<&LogBuffer>,
) -> Result<VideoMetadata, YtdlError> {
    let yt_dlp = binaries.yt_dlp.as_deref().ok_or(YtdlError::YtDlpNotFound)?;
    let safe_url = validate_url(url)?;
    if is_playlist_url(&safe_url) {
        return Err(YtdlError::PlaylistUrl);
    }

    let mut args = vec![
        "-j".to_string(),
        "--no-playlist".to_string(),
        "--no-warnings".to_string(),
    ];
    if let Some(p) = proxy.filter(|s| !s.trim().is_empty()) {
        args.push("--proxy".to_string());
        args.push(p.trim().to_string());
    }
    args.extend(cookie_args.iter().cloned());
    if let Some(js) = binaries.js_runtime.as_deref() {
        args.push("--no-js-runtimes".to_string());
        args.push("--js-runtime".to_string());
        args.push(js.to_string());
    }
    args.push("--".to_string());
    args.push(safe_url);

    if let Some(log) = logs {
        log.push(
            LogLevel::Info,
            "yt-dlp",
            format!("Spawned: {} {}", yt_dlp.display(), args.join(" ")),
        );
    }

    let output = new_command(yt_dlp)
        .args(&args)
        .stdin(Stdio::null())
        .output()?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if !stderr.trim().is_empty()
        && let Some(log) = logs
    {
        log.push(LogLevel::Warn, "yt-dlp", stderr.trim());
    }

    if stdout.trim().is_empty() {
        let msg = stderr.trim();
        if msg.contains("is a playlist") || msg.contains("--flat-playlist") {
            return Err(YtdlError::PlaylistUrl);
        }
        return Err(YtdlError::ProcessFailed(if msg.is_empty() {
            format!("yt-dlp exited with status {}", output.status)
        } else {
            msg.to_string()
        }));
    }

    let meta = serde_json::from_str::<VideoMetadata>(stdout.trim()).map_err(|e| {
        let detail = if stderr.trim().is_empty() {
            e.to_string()
        } else {
            format!("{e}: {}", stderr.trim())
        };
        YtdlError::Parse(detail)
    })?;

    if let Some(log) = logs {
        log.push(
            LogLevel::Info,
            "yt-dlp",
            format!("Fetched metadata: \"{}\" ({} formats)", meta.title, meta.formats.len()),
        );
    }

    Ok(meta)
}

#[derive(Debug, Clone)]
pub enum DownloadMode {
    Video {
        video_format_id: String,
        video_ext: String,
        video_codec: String,
        video_has_audio: bool,
        audio_format_id: String,
        audio_ext: String,
        output_format: String,
        compatible_mode: bool,
    },
    Audio {
        format_id: String,
        ext: String,
    },
    Extract {
        format: String,
        quality: String,
    },
    Subtitles {
        sub_lang: String,
        sub_format: String,
    },
    AutoPreset {
        is_video: bool,
        quality: String,
        format: String,
        preferred_codec: String,
        compatible_mode: bool,
    },
}

#[derive(Debug, Clone)]
pub struct DownloadSpec {
    pub url: String,
    pub title: String,
    pub download_dir: PathBuf,
    pub mode: DownloadMode,
    pub custom_args: String,
    pub proxy: Option<String>,
    pub cookie_args: Vec<String>,
    pub concurrent_fragments: u32,
    pub embed_thumbnail: bool,
    /// Optional `--download-sections` range, e.g. `"*0:00:10-0:01:20"`.
    pub range_cmd: Option<String>,
    /// Optional chapter label appended to the filename.
    pub chapter_title: Option<String>,
    /// Optional sidecar `(sub_lang, sub_format)` downloaded alongside media.
    pub sidecar_subs: Option<(String, String)>,
    /// Target trimmed duration in seconds when `range_cmd` is active.
    pub target_duration_secs: Option<f64>,
    /// Optional custom `-o` output filename template (defaults to `"%(title)s.%(ext)s"`).
    pub filename_template: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PreparedCommand {
    pub args: Vec<String>,
    pub temp_path_file: PathBuf,
}

fn sanitize_filename_part(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | '?' | '%' | '*' | ':' | '|' | '"' | '<' | '>') {
                '_'
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Builds the yt-dlp argument list and temp path capture file for a download.
pub fn build_download_args(binaries: &BinaryPaths, spec: &DownloadSpec) -> PreparedCommand {
    let mut args = vec!["--encoding".to_string(), "utf-8".to_string()];
    let mut template = spec
        .filename_template
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("%(title)s.%(ext)s")
        .to_string();

    if let Some(ch) = spec.chapter_title.as_deref().filter(|s| !s.trim().is_empty()) {
        let safe_ch = sanitize_filename_part(ch);
        template = template.replace(".%(ext)s", &format!(" - {safe_ch}.%(ext)s"));
    } else if let Some(range) = spec.range_cmd.as_deref().filter(|s| !s.trim().is_empty())
        && !matches!(spec.mode, DownloadMode::Subtitles { .. })
    {
        let mut range_txt = range.replace('*', "");
        if cfg!(windows) {
            range_txt = range_txt.replace(':', "_");
        }
        template = template.replace(".%(ext)s", &format!(" [{range_txt}].%(ext)s"));
    }

    let is_youtube = spec.url.contains("youtube.com/") || spec.url.contains("youtu.be/");

    match &spec.mode {
        DownloadMode::Video {
            video_format_id,
            video_ext,
            video_codec,
            video_has_audio,
            audio_format_id,
            audio_ext,
            output_format,
            compatible_mode,
        } => {
            let audio_suffix = if *video_has_audio || audio_format_id == "none" {
                String::new()
            } else {
                format!("+{audio_format_id}")
            };
            args.push("-f".to_string());
            args.push(format!("{video_format_id}{audio_suffix}"));

            if *compatible_mode {
                args.push("--merge-output-format".to_string());
                args.push("mp4".to_string());
                args.push("--recode-video".to_string());
                args.push("mp4".to_string());
                args.push("--embed-metadata".to_string());
                args.push("--postprocessor-args".to_string());
                args.push(
                    "Metadata+ffmpeg_o:-c:v libx264 -preset fast -crf 23 -c:a aac -b:a 128k"
                        .to_string(),
                );
            } else if !output_format.is_empty() && output_format != "auto" {
                args.push("--recode-video".to_string());
                args.push(output_format.clone());
                args.push("--merge-output-format".to_string());
                args.push(output_format.clone());
            } else {
                let final_audio_ext = if audio_ext == "webm" {
                    "opus"
                } else {
                    audio_ext.as_str()
                };
                if video_ext == "mp4" && final_audio_ext == "opus" {
                    if video_codec.contains("avc") {
                        args.push("--merge-output-format".to_string());
                        args.push("mkv".to_string());
                    } else if video_codec.contains("av01") {
                        args.push("--merge-output-format".to_string());
                        args.push("webm".to_string());
                    }
                } else if video_ext == "webm" && matches!(final_audio_ext, "m4a" | "mp4") {
                    args.push("--merge-output-format".to_string());
                    args.push("mkv".to_string());
                }
            }
        }
        DownloadMode::Audio { format_id, ext } => {
            args.push("-f".to_string());
            args.push(format_id.clone());
            if spec.embed_thumbnail && matches!(ext.as_str(), "m4a" | "mp3" | "mp4") {
                args.push("--embed-thumbnail".to_string());
            }
        }
        DownloadMode::Extract { format, quality } => {
            let ext = if format == "alac" { "m4a" } else { format.as_str() };
            args.push("-x".to_string());
            args.push("--audio-format".to_string());
            args.push(format.clone());
            args.push("--audio-quality".to_string());
            args.push(quality.clone());
            if spec.embed_thumbnail && matches!(ext, "mp3" | "m4a") {
                args.push("--embed-thumbnail".to_string());
            }
        }
        DownloadMode::Subtitles {
            sub_lang,
            sub_format,
        } => {
            args.push("--skip-download".to_string());
            args.push("--write-subs".to_string());
            if sub_lang != "all" {
                args.push("--write-auto-subs".to_string());
            }
            args.push("--sub-format".to_string());
            args.push(format!("{sub_format}/best"));
            args.push("--convert-subs".to_string());
            args.push(sub_format.clone());
            args.push("--sub-langs".to_string());
            args.push(sub_lang.clone());
        }
        DownloadMode::AutoPreset {
            is_video,
            quality,
            format,
            preferred_codec,
            compatible_mode,
        } => {
            let effective_fmt = if *compatible_mode && *is_video {
                "mp4"
            } else {
                format.as_str()
            };
            if *is_video {
                let codec_filter = build_codec_filter(Some(preferred_codec.as_str()));
                if quality == "best" {
                    args.push("-f".to_string());
                    args.push(format!("bv*{codec_filter}+ba/bv*+ba/best"));
                    if effective_fmt != "auto" {
                        args.push("--merge-output-format".to_string());
                        args.push(effective_fmt.to_string());
                    }
                } else if quality == "worst" {
                    args.push("-f".to_string());
                    args.push("wv+wa/worst".to_string());
                    if effective_fmt != "auto" {
                        args.push("--merge-output-format".to_string());
                        args.push(effective_fmt.to_string());
                    }
                } else if effective_fmt == "mp4" {
                    args.push("-f".to_string());
                    args.push(format!(
                        "bestvideo[height<={quality}]{codec_filter}+bestaudio[ext=m4a]/bestvideo[height<={quality}]+bestaudio[ext=m4a]/best[height<={quality}]/best"
                    ));
                    args.push("--merge-output-format".to_string());
                    args.push("mp4".to_string());
                    args.push("--recode-video".to_string());
                    args.push("mp4".to_string());
                } else if effective_fmt == "webm" {
                    args.push("-f".to_string());
                    args.push(format!(
                        "bestvideo[height<={quality}]{codec_filter}+bestaudio[ext=webm]/bestvideo[height<={quality}]+bestaudio[ext=webm]/best[height<={quality}]/best"
                    ));
                    args.push("--merge-output-format".to_string());
                    args.push("webm".to_string());
                    args.push("--recode-video".to_string());
                    args.push("webm".to_string());
                } else {
                    args.push("-f".to_string());
                    args.push(format!(
                        "bv*[height<={quality}]{codec_filter}+ba/bv*[height<={quality}]+ba/best[height<={quality}]/best"
                    ));
                    if effective_fmt != "auto" {
                        args.push("--merge-output-format".to_string());
                        args.push(effective_fmt.to_string());
                    }
                }
                args.push("--embed-metadata".to_string());
                if *compatible_mode {
                    args.push("--postprocessor-args".to_string());
                    args.push(
                        "Metadata+ffmpeg_o:-c:v libx264 -preset fast -crf 23 -c:a aac -b:a 128k"
                            .to_string(),
                    );
                }
                if effective_fmt == "mp4" && is_youtube && spec.embed_thumbnail && !cfg!(target_os = "macos") {
                    args.push("--embed-thumbnail".to_string());
                }
            } else {
                args.push("-x".to_string());
                args.push("--audio-format".to_string());
                args.push(effective_fmt.to_string());
                args.push("--audio-quality".to_string());
                args.push("0".to_string());
                args.push("--embed-metadata".to_string());
                if (effective_fmt == "mp3" || (effective_fmt == "m4a" && is_youtube))
                    && spec.embed_thumbnail
                    && !cfg!(target_os = "macos")
                {
                    args.push("--embed-thumbnail".to_string());
                }
            }
        }
    }

    args.push("-P".to_string());
    args.push(spec.download_dir.to_string_lossy().into_owned());
    args.push("-o".to_string());
    args.push(template);
    args.push("--no-playlist".to_string());
    args.push("--no-mtime".to_string());
    args.push("--newline".to_string());
    args.push("--progress".to_string());

    if spec.concurrent_fragments > 1 {
        args.push("--concurrent-fragments".to_string());
        args.push(spec.concurrent_fragments.to_string());
    }
    args.extend(spec.cookie_args.iter().cloned());
    if let Some(p) = spec.proxy.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push("--proxy".to_string());
        args.push(p.trim().to_string());
    }

    if let Some(ff_dir) = binaries.ffmpeg_dir() {
        args.push("--ffmpeg-location".to_string());
        args.push(ff_dir.to_string_lossy().into_owned());
    }
    if let Some(js) = binaries.js_runtime.as_deref() {
        args.push("--no-js-runtimes".to_string());
        args.push("--js-runtime".to_string());
        args.push(js.to_string());
    }

    if !matches!(spec.mode, DownloadMode::Subtitles { .. }) {
        if let Some((sub_lang, sub_format)) = spec.sidecar_subs.as_ref() {
            args.push("--write-subs".to_string());
            if sub_lang != "all" {
                args.push("--write-auto-subs".to_string());
            }
            args.push("--sub-format".to_string());
            args.push(format!("{sub_format}/best"));
            args.push("--convert-subs".to_string());
            args.push(sub_format.clone());
            args.push("--sub-langs".to_string());
            args.push(sub_lang.clone());
        }
        if let Some(range) = spec.range_cmd.as_deref().filter(|s| !s.trim().is_empty()) {
            args.push("--download-sections".to_string());
            args.push(range.to_string());
            args.push("--force-keyframes-at-cuts".to_string());
        }
    }

    if !spec.custom_args.trim().is_empty() {
        args.extend(parse_custom_args(&spec.custom_args));
    }

    let sanitized_title = if spec.title.trim().is_empty() {
        "Unknown Title".to_string()
    } else {
        spec.title.replace('"', "'")
    };
    args.push("--replace-in-metadata".to_string());
    args.push("title".to_string());
    args.push("^.*$".to_string());
    args.push(sanitized_title);

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_path_file = std::env::temp_dir().join(format!("ytdlp_path_{stamp}.txt"));
    args.push("--print-to-file".to_string());
    args.push("after_move:filepath".to_string());
    args.push(temp_path_file.to_string_lossy().into_owned());

    args.push("--".to_string());
    args.push(spec.url.clone());

    PreparedCommand {
        args,
        temp_path_file,
    }
}

/// Formats a shell-printable `yt-dlp` command preview, hiding internal `--print-to-file` plumbing.
pub fn format_ytdlp_command(yt_dlp: Option<&Path>, args: &[String]) -> String {
    let bin = yt_dlp
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "yt-dlp".to_string());
    let bin_fmt = if bin.contains(' ') {
        format!("\"{bin}\"")
    } else {
        bin
    };

    let mut clean = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--print-to-file" {
            i += 3;
            continue;
        }
        let is_safe_flag = arg.starts_with('-')
            && arg
                .trim_start_matches('-')
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
        if is_safe_flag || arg == "--" {
            clean.push(arg.clone());
        } else {
            clean.push(format!("\"{}\"", arg.replace('"', "\\\"")));
        }
        i += 1;
    }

    format!("{bin_fmt} {}", clean.join(" "))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProgressEvent {
    pub percent: Option<f32>,
    pub speed: Option<String>,
    pub eta: Option<String>,
    pub status: Option<String>,
    pub detected_path: Option<String>,
}

/// Parses a single stdout/stderr line from `yt-dlp` into progress or output path updates.
pub fn parse_ytdlp_line(line: &str) -> Option<ProgressEvent> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(rest) = trimmed.strip_prefix("[download]") {
        let rest = rest.trim();
        if let Some(before) = rest.strip_suffix("has already been downloaded") {
            let path = before.trim().trim_matches(|c| c == '"' || c == '\'');
            return Some(ProgressEvent {
                percent: Some(100.0),
                status: Some("Already downloaded".to_string()),
                detected_path: (!path.is_empty()).then(|| path.to_string()),
                ..Default::default()
            });
        }
        if let Some(dest) = rest.strip_prefix("Destination:") {
            let path = dest.trim().trim_matches(|c| c == '"' || c == '\'');
            return Some(ProgressEvent {
                detected_path: (!path.is_empty()).then(|| path.to_string()),
                ..Default::default()
            });
        }

        let tokens: Vec<&str> = rest.split_whitespace().collect();
        if let Some(pct_tok) = tokens.first().and_then(|t| t.strip_suffix('%'))
            && let Ok(pct) = pct_tok.parse::<f32>()
        {
            let speed = tokens
                .windows(2)
                .find(|w| w[0] == "at")
                .map(|w| w[1].to_string())
                .filter(|s| s != "Unknown");
            let eta = tokens
                .windows(2)
                .find(|w| w[0] == "ETA")
                .map(|w| w[1].to_string())
                .filter(|s| s != "Unknown");
            let status = if pct >= 100.0 {
                "Processing...".to_string()
            } else {
                format!("Downloading {}%", pct.round() as u32)
            };
            return Some(ProgressEvent {
                percent: Some(pct.clamp(0.0, 100.0)),
                speed,
                eta,
                status: Some(status),
                detected_path: None,
            });
        }
    }

    if let Some(idx) = trimmed.find("Merging formats into ") {
        let path = trimmed[idx + "Merging formats into ".len()..]
            .trim()
            .trim_matches(|c| c == '"' || c == '\'');
        return Some(ProgressEvent {
            status: Some("Merging formats...".to_string()),
            detected_path: (!path.is_empty()).then(|| path.to_string()),
            ..Default::default()
        });
    }

    if let Some(idx) = trimmed.find("Destination:")
        && (trimmed.starts_with("[ExtractAudio]") || trimmed.starts_with("[VideoConvertor]"))
    {
        let path = trimmed[idx + "Destination:".len()..]
            .trim()
            .trim_matches(|c| c == '"' || c == '\'');
        return Some(ProgressEvent {
            status: Some("Processing...".to_string()),
            detected_path: (!path.is_empty()).then(|| path.to_string()),
            ..Default::default()
        });
    }

    if trimmed.starts_with("[Merger]")
        || trimmed.starts_with("[ffmpeg]")
        || trimmed.starts_with("[Metadata]")
        || trimmed.starts_with("[ExtractAudio]")
    {
        return Some(ProgressEvent {
            status: Some("Processing...".to_string()),
            ..Default::default()
        });
    }

    None
}

/// Parses ffmpeg stderr `time=... speed=...` progress during trimmed `--download-sections` runs.
pub fn parse_ffmpeg_trim_line(line: &str, target_duration_secs: Option<f64>) -> Option<ProgressEvent> {
    let time_idx = line.rfind("time=")?;
    let after_time = line[time_idx + "time=".len()..].trim_start();
    let time_tok = after_time.split_whitespace().next()?;
    if !time_tok.contains(':') {
        return None;
    }
    let current_secs = time_to_seconds(time_tok);

    let speed = line.rfind("speed=").and_then(|s_idx| {
        let tok = line[s_idx + "speed=".len()..].split_whitespace().next()?;
        if tok == "N/A" || tok.is_empty() {
            None
        } else if tok.ends_with('x') {
            Some(tok.to_string())
        } else {
            Some(format!("{tok}x"))
        }
    });

    if let Some(total) = target_duration_secs.filter(|&d| d > 0.0) {
        let pct = ((current_secs / total) * 100.0).clamp(0.0, 99.0) as f32;
        Some(ProgressEvent {
            percent: Some(pct),
            speed,
            status: Some(format!("Downloading {}%", pct.round() as u32)),
            ..Default::default()
        })
    } else {
        Some(ProgressEvent {
            speed,
            status: Some(format!("Downloading... {time_tok}")),
            ..Default::default()
        })
    }
}

/// Handle allowing the UI to pause or cancel a running download process tree.
#[derive(Debug, Clone, Default)]
pub struct CancelHandle {
    cancelled: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    pid: Arc<AtomicU32>,
}

impl CancelHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let pid = self.pid.load(Ordering::SeqCst);
        if pid != 0 {
            kill_process_tree(pid);
        }
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        let pid = self.pid.load(Ordering::SeqCst);
        if pid != 0 {
            kill_process_tree(pid);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub(crate) fn set_pid(&self, pid: u32) {
        self.pid.store(pid, Ordering::SeqCst);
        if self.is_cancelled() || self.is_paused() {
            kill_process_tree(pid);
        }
    }
}

/// Kills a process and its children (`taskkill /T /F` on Windows).
pub fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/pid", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Runs a download synchronously, streaming parsed `ProgressEvent`s to `on_progress`.
pub fn run_download(
    binaries: &BinaryPaths,
    spec: &DownloadSpec,
    cancel: &CancelHandle,
    on_progress: impl FnMut(ProgressEvent),
) -> Result<PathBuf, YtdlError> {
    run_download_with_logs(binaries, spec, cancel, None, on_progress)
}

pub(crate) fn log_download_error(
    logs: Option<&LogBuffer>,
    error: impl Into<YtdlError>,
) -> YtdlError {
    let error = error.into();
    if let Some(log) = logs {
        log.push(LogLevel::Error, "yt-dlp", error.to_string());
    }
    error
}

pub(crate) fn check_download_status(
    status: ExitStatus,
    stderr: &str,
    logs: Option<&LogBuffer>,
) -> Result<(), YtdlError> {
    let msg = stderr.trim();
    if let Some(log) = logs {
        let lines = || msg.split(['\r', '\n']).map(str::trim);
        let mut logged_error = false;
        for line in lines().filter(|line| line.starts_with("ERROR:")) {
            log.push(LogLevel::Error, "yt-dlp", line);
            logged_error = true;
        }
        if !status.success() && !logged_error {
            let detail = lines().rev().find(|line| {
                !line.is_empty()
                    && !line.starts_with('[')
                    && !line.starts_with("WARNING:")
                    && !line.starts_with("frame=")
                    && !line.starts_with("size=")
            });
            let message = match detail {
                Some(detail) => format!("yt-dlp exited with status {status}: {detail}"),
                None => format!("yt-dlp exited with status {status}"),
            };
            log.push(LogLevel::Error, "yt-dlp", message);
        }
    }

    if status.success() {
        Ok(())
    } else {
        Err(YtdlError::ProcessFailed(if msg.is_empty() {
            format!("yt-dlp exited with status {status}")
        } else {
            msg.to_string()
        }))
    }
}

/// Runs a download synchronously while recording the command and errors into `LogBuffer`.
pub fn run_download_with_logs(
    binaries: &BinaryPaths,
    spec: &DownloadSpec,
    cancel: &CancelHandle,
    logs: Option<&LogBuffer>,
    mut on_progress: impl FnMut(ProgressEvent),
) -> Result<PathBuf, YtdlError> {
    let yt_dlp = binaries
        .yt_dlp
        .as_deref()
        .ok_or_else(|| log_download_error(logs, YtdlError::YtDlpNotFound))?;
    let prepared = build_download_args(binaries, spec);

    if let Some(log) = logs {
        log.push(
            LogLevel::Info,
            "yt-dlp",
            format!("Download spawned: {} {}", yt_dlp.display(), prepared.args.join(" ")),
        );
    }

    let mut child: Child = new_command(yt_dlp)
        .args(&prepared.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| log_download_error(logs, err))?;

    cancel.set_pid(child.id());

    let (tx, rx) = std::sync::mpsc::channel::<(bool, String)>();
    let stdout_handle = child.stdout.take().map(|out| {
        let tx_out = tx.clone();
        std::thread::spawn(move || {
            for line in download_output_lines(out) {
                if tx_out.send((false, line)).is_err() {
                    break;
                }
            }
        })
    });
    let stderr_handle = child.stderr.take().map(|err| {
        let tx_err = tx.clone();
        std::thread::spawn(move || {
            let mut buf = String::new();
            for line in download_output_lines(err) {
                if !buf.is_empty() {
                    buf.push('\n');
                }
                buf.push_str(&line);
                if tx_err.send((true, line)).is_err() {
                    break;
                }
            }
            buf
        })
    });
    drop(tx);

    let is_trim = spec.range_cmd.is_some();
    let target_dur = spec.target_duration_secs;
    let mut detected_path: Option<String> = None;

    for (is_err, line) in rx {
        if cancel.is_cancelled() || cancel.is_paused() {
            break;
        }
        if is_err {
            if is_trim && let Some(ev) = parse_ffmpeg_trim_line(&line, target_dur) {
                on_progress(ev);
            }
        } else if let Some(ev) = parse_ytdlp_line(&line) {
            if let Some(ref p) = ev.detected_path {
                detected_path = Some(p.clone());
            }
            on_progress(ev);
        }
    }

    let status = child.wait().map_err(|err| log_download_error(logs, err))?;
    if let Some(h) = stdout_handle {
        let _ = h.join();
    }
    let stderr_text = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    let printed_path = std::fs::read_to_string(&prepared.temp_path_file)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let _ = std::fs::remove_file(&prepared.temp_path_file);

    if cancel.is_paused() {
        return Err(YtdlError::Paused);
    }
    if cancel.is_cancelled() {
        return Err(YtdlError::Cancelled);
    }

    check_download_status(status, &stderr_text, logs)?;

    let final_str = printed_path
        .or(detected_path)
        .unwrap_or_else(|| spec.download_dir.to_string_lossy().into_owned());
    let path = PathBuf::from(&final_str);
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(spec.download_dir.join(path))
    }
}

/// Reveals a downloaded file in the OS file manager, or opens the folder if the path is a directory.
pub fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        if path.is_file() {
            use std::os::windows::process::CommandExt;

            Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{}\"", path.display()))
                .spawn()?;
        } else {
            let dir = if path.is_dir() {
                path
            } else {
                path.parent().unwrap_or(path)
            };
            Command::new("explorer").arg(dir).spawn()?;
        }
    }
    #[cfg(target_os = "macos")]
    {
        if path.is_file() {
            Command::new("open").args(["-R"]).arg(path).spawn()?;
        } else {
            Command::new("open").arg(path).spawn()?;
        }
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let dir = if path.is_file() {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        Command::new("xdg-open").arg(dir).spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_logs_keep_errors_and_skip_routine_output() {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;

        let logs = LogBuffer::new();
        let progress = "[download] 50%\rframe=120 time=00:00:15.00 speed=2x\n[debug] Finished";
        assert!(check_download_status(ExitStatus::from_raw(0), progress, Some(&logs)).is_ok());
        assert!(logs.is_empty());

        let stderr = format!("{progress}\nERROR: HTTP Error 403: Forbidden");
        assert!(check_download_status(ExitStatus::from_raw(256), &stderr, Some(&logs)).is_err());
        let entries = logs.snapshot();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].level, LogLevel::Error);
        assert_eq!(entries[0].message, "ERROR: HTTP Error 403: Forbidden");

        logs.clear();
        let stderr = format!("{progress}\nConnection refused\n[debug] Closing connection");
        assert!(check_download_status(ExitStatus::from_raw(256), &stderr, Some(&logs)).is_err());
        let entries = logs.snapshot();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].message.ends_with(": Connection refused"));
    }

    #[test]
    fn download_output_continues_after_non_utf8_bytes() {
        let output = b"title: \xcf\xe5\r\nprogress\nlast line";
        assert_eq!(
            download_output_lines(&output[..]).collect::<Vec<_>>(),
            ["title: ��", "progress", "last line"]
        );
    }

    #[test]
    fn validates_urls() {
        assert!(validate_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ").is_ok());
        assert!(validate_url("  http://youtu.be/dQw4w9WgXcQ  ").is_ok());
        assert!(validate_url("").is_err());
        assert!(validate_url("not a url").is_err());
        assert!(validate_url("ftp://example.com/file").is_err());
    }

    #[test]
    fn extracts_deduped_http_urls() {
        let input = "https://youtu.be/a\nnot-a-url\nhttps://youtu.be/a\nhttp://example.com/v";
        assert_eq!(
            extract_urls_from_text(input),
            vec!["https://youtu.be/a", "http://example.com/v"]
        );
    }

    #[test]
    fn detects_playlists_like_js() {
        assert!(is_playlist_url("https://www.youtube.com/playlist?list=PL123"));
        assert!(!is_playlist_url("https://www.youtube.com/watch?v=abc&list=PL123"));
        assert!(!is_playlist_url("https://youtu.be/abc?list=PL123"));
        assert!(is_playlist_url("https://soundcloud.com/user/sets/mix"));
        assert!(!is_playlist_url("https://www.youtube.com/watch?v=abc"));
    }

    #[test]
    fn parses_ytdlp_and_ffmpeg_progress() {
        let ev = parse_ytdlp_line("[download]  42.5% of   12.34MiB at    1.23MiB/s ETA 00:05")
            .expect("should parse progress");
        assert_eq!(ev.percent, Some(42.5));
        assert_eq!(ev.speed.as_deref(), Some("1.23MiB/s"));
        assert_eq!(ev.eta.as_deref(), Some("00:05"));

        let trim = parse_ffmpeg_trim_line("frame=120 fps=30 time=00:00:15.00 speed=2.0x", Some(60.0))
            .expect("should parse ffmpeg trim");
        assert_eq!(trim.percent, Some(25.0));
        assert_eq!(trim.speed.as_deref(), Some("2.0x"));
    }

    #[test]
    fn builds_extract_and_compatible_args() {
        let bins = BinaryPaths::default();
        let spec = DownloadSpec {
            url: "https://youtu.be/abc".into(),
            title: "Test".into(),
            download_dir: PathBuf::from("."),
            mode: DownloadMode::Extract {
                format: "mp3".into(),
                quality: "0".into(),
            },
            custom_args: String::new(),
            proxy: None,
            cookie_args: vec![],
            concurrent_fragments: 1,
            embed_thumbnail: true,
            range_cmd: Some("*0:00:05-0:00:25".into()),
            chapter_title: None,
            sidecar_subs: None,
            target_duration_secs: Some(20.0),
            filename_template: None,
        };
        let prep = build_download_args(&bins, &spec);
        assert!(prep.args.contains(&"-x".to_string()));
        assert!(prep.args.contains(&"--audio-format".to_string()));
        assert!(prep.args.contains(&"--download-sections".to_string()));
        assert!(prep.args.contains(&"--force-keyframes-at-cuts".to_string()));
        let cmd = format_ytdlp_command(None, &prep.args);
        assert!(!cmd.contains("--print-to-file"));
    }
}
