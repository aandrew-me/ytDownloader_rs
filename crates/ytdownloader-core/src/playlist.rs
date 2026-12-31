//! Playlist metadata, batch/selective downloads, and YouTube search (`src/playlist.js` & `searchYoutube` equivalent).

use std::path::PathBuf;
use std::process::Stdio;

use serde::Deserialize;

use crate::args::{filter_playlist_args, parse_custom_args};
use crate::binaries::BinaryPaths;
use crate::logs::{LogBuffer, LogLevel};
use crate::subprocess;
use crate::utils::{build_codec_filter, format_time};
use crate::ytdlp::{
    CancelHandle, ProgressEvent, YtdlError, check_download_status,
    log_download_error, new_command, parse_ytdlp_line, process_error, stream_output, validate_url,
};

#[derive(Debug, Clone, Default)]
pub struct SearchResultItem {
    pub view_count: Option<u64>,
    pub published: i64,
    pub date_only: bool,
    pub id: String,
    pub title: String,
    pub channel: String,
    pub url: String,
    pub thumbnail: String,
    pub duration: f64,
    pub duration_string: String,
}

#[derive(Debug, Clone, Default)]
pub struct PlaylistEntry {
    pub id: String,
    pub index: usize,
    pub title: String,
    pub channel: String,
    pub duration: f64,
    pub duration_str: String,
    pub thumbnail: String,
    pub url: String,
}

#[derive(Debug, Clone, Default)]
pub struct PlaylistMetadata {
    pub title: String,
    pub channel: String,
    pub entries: Vec<PlaylistEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchPlaylistKind {
    Video,
    Audio,
    Thumbnails,
    Links,
}

#[derive(Debug, Clone)]
pub struct BatchPlaylistSpec {
    pub url: String,
    pub download_dir: PathBuf,
    pub foldername_format: String,
    pub filename_format: String,
    pub kind: BatchPlaylistKind,
    pub video_quality: String,
    pub video_type: String,
    pub preferred_codec: String,
    pub audio_format: String,
    pub audio_quality: String,
    pub range_start: u32,
    pub range_end: Option<u32>,
    pub download_subtitles: bool,
    pub embed_thumbnail: bool,
    pub concurrent_fragments: u32,
    pub custom_args: String,
    pub proxy: Option<String>,
    pub cookie_args: crate::config::PreparedCookieArgs,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlaylistBatchEvent {
    PlaylistTitle(String),
    ItemStarted {
        index: String,
        title: String,
        thumbnail: String,
        total_count: Option<usize>,
    },
    Progress(ProgressEvent),
}

#[derive(Debug, Deserialize)]
struct RawThumbnail {
    #[serde(default)]
    url: String,
}

#[derive(Debug, Deserialize)]
struct RawSearchResult {
    #[serde(flatten)]
    entry: RawFlatEntry,
    view_count: Option<u64>,
    timestamp: Option<i64>,
    upload_date: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawFlatEntry {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    duration_string: Option<String>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default, deserialize_with = "crate::formats::deserialize_null_default")]
    thumbnails: Vec<RawThumbnail>,
}

#[derive(Debug, Deserialize)]
struct RawPlaylistJson {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default, deserialize_with = "crate::formats::deserialize_null_default")]
    entries: Vec<Option<RawFlatEntry>>,
}

/// Replaces path-unsafe characters in playlist folder titles matching `src/playlist.js`.
pub fn sanitize_playlist_folder_name(raw: &str) -> String {
    let mut s = raw
        .replace('|', "｜")
        .replace('"', "＂")
        .replace('*', "＊")
        .replace('/', "⧸")
        .replace('\\', "⧹")
        .replace(':', "：")
        .replace('?', "？")
        .replace('<', "＜")
        .replace('>', "＞");
    if cfg!(windows) && s.ends_with('.') {
        s.pop();
        s.push('#');
    }
    if s.trim().is_empty() {
        "Playlist".to_string()
    } else {
        s
    }
}

fn resolve_entry_url(raw_url: Option<&str>, id: &str, fallback: &str) -> String {
    if let Some(u) = raw_url.map(str::trim).filter(|u| !u.is_empty()) {
        if u.starts_with("http://") || u.starts_with("https://") {
            return u.to_string();
        }
        return format!("https://www.youtube.com/watch?v={u}");
    }
    if !id.is_empty() {
        format!("https://www.youtube.com/watch?v={id}")
    } else {
        fallback.to_string()
    }
}

fn extract_best_thumbnail(entry: &RawFlatEntry) -> String {
    entry
        .thumbnails
        .last()
        .map(|t| t.url.clone())
        .filter(|u| !u.is_empty())
        .or_else(|| entry.thumbnail.clone())
        .unwrap_or_default()
}

/// Parses newline-delimited JSON objects returned by `yt-dlp --flat-playlist -j -- ytsearch12:<query>`.
pub fn parse_search_results_ndjson(stdout: &str) -> Vec<SearchResultItem> {
    let mut results = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(result) = serde_json::from_str::<RawSearchResult>(trimmed) else {
            continue;
        };
        let raw = result.entry;
        let url = resolve_entry_url(raw.url.as_deref(), &raw.id, "");
        if url.is_empty() {
            continue;
        }
        let duration = raw.duration.unwrap_or_else(|| {
            crate::utils::time_to_seconds(raw.duration_string.as_deref().unwrap_or_default())
        });
        let duration_string = raw
            .duration_string
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if duration > 0.0 {
                    format_time(Some(duration.ceil()))
                } else {
                    String::new()
                }
            });
        let thumbnail = raw
            .thumbnail
            .filter(|u| !u.is_empty())
            .or_else(|| raw.thumbnails.last().map(|t| t.url.clone()))
            .unwrap_or_default();
        let published = result
            .timestamp
            .or_else(|| {
                let d = result.upload_date?;
                let date = jiff::civil::Date::strptime("%Y%m%d", d).ok()?;
                Some(
                    date.at(0, 0, 0, 0)
                        .in_tz("UTC")
                        .ok()?
                        .timestamp()
                        .as_second(),
                )
            })
            .unwrap_or_default();
        results.push(SearchResultItem {
            published,
            date_only: result.timestamp.is_none(),
            view_count: result.view_count,
            id: raw.id,
            title: raw.title.unwrap_or_else(|| "No Title".to_string()),
            channel: raw.channel.or(raw.uploader).unwrap_or_default(),
            url,
            thumbnail,
            duration,
            duration_string,
        });
    }
    results
}

pub const SEARCH_PAGE_SIZE: usize = 12;

pub fn search_youtube(
    binaries: &BinaryPaths,
    query: &str,
    proxy: Option<&str>,
    cookie_args: &[String],
    logs: Option<&LogBuffer>,
) -> Result<Vec<SearchResultItem>, YtdlError> {
    search_youtube_page(binaries, query, 0, proxy, cookie_args, logs)
}

/// Fetch a page after the specified number of raw results, including duplicates.
pub fn search_youtube_page(
    binaries: &BinaryPaths,
    query: &str,
    offset: usize,
    proxy: Option<&str>,
    cookie_args: &[String],
    logs: Option<&LogBuffer>,
) -> Result<Vec<SearchResultItem>, YtdlError> {
    search_youtube_page_with_cancel(
        binaries, query, offset, proxy, cookie_args, logs, &CancelHandle::new(),
    )
}

pub fn search_youtube_page_with_cancel(
    binaries: &BinaryPaths,
    query: &str,
    offset: usize,
    proxy: Option<&str>,
    cookie_args: &[String],
    logs: Option<&LogBuffer>,
    cancel: &CancelHandle,
) -> Result<Vec<SearchResultItem>, YtdlError> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let yt_dlp = binaries.yt_dlp.as_deref().ok_or(YtdlError::YtDlpNotFound)?;

    let mut args = vec![
        "--flat-playlist".to_string(),
        "-j".to_string(),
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
    let end = offset.saturating_add(SEARCH_PAGE_SIZE);
    args.extend([
        "--playlist-start".into(),
        offset.saturating_add(1).to_string(),
        "--".into(),
        format!("ytsearch{end}:{q}"),
    ]);

    if let Some(log) = logs {
        log.push(
            LogLevel::Info,
            "yt-dlp",
            "Searching for videos",
        );
    }

    let output = subprocess::capture(
        new_command(yt_dlp).args(&args).stdin(Stdio::null()),
        cancel,
    )
    .map_err(|err| process_error(cancel, err))?;
    if cancel.is_cancelled() {
        return Err(YtdlError::Cancelled);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stderr.trim().is_empty() && let Some(log) = logs {
        for line in stderr.lines() {
            if !line.trim().is_empty() {
                log.push(LogLevel::Warn, "yt-dlp", line);
            }
        }
    }

    if !output.status.success() {
        let msg = stderr.trim();
        return Err(YtdlError::ProcessFailed(if msg.is_empty() {
            format!("yt-dlp exited with status {}", output.status)
        } else {
            msg.to_string()
        }));
    }
    complete_search_page(&stdout)
}

fn complete_search_page(stdout: &str) -> Result<Vec<SearchResultItem>, YtdlError> {
    let items = parse_search_results_ndjson(stdout);
    if items.len() != stdout.lines().filter(|line| !line.trim().is_empty()).count() {
        return Err(YtdlError::ProcessFailed("Incomplete search results".into()));
    }
    Ok(items)
}

/// Parses `--flat-playlist -J` playlist JSON into normalized entries.
pub fn parse_playlist_json(stdout: &str, fallback_url: &str) -> Result<PlaylistMetadata, YtdlError> {
    let raw: RawPlaylistJson = serde_json::from_str(stdout.trim())
        .map_err(|e| YtdlError::ProcessFailed(format!("Failed to parse playlist JSON: {e}")))?;
    let playlist_channel = raw.channel.or(raw.uploader).unwrap_or_default();
    let entries: Vec<PlaylistEntry> = raw
        .entries
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(idx, entry)| {
            let index = idx + 1;
            let duration = entry.duration.unwrap_or(0.0);
            let duration_str = if duration > 0.0 {
                format_time(Some(duration))
            } else {
                String::new()
            };
            let thumbnail = extract_best_thumbnail(&entry);
            let url = resolve_entry_url(entry.url.as_deref(), &entry.id, fallback_url);
            PlaylistEntry {
                id: if entry.id.is_empty() {
                    format!("entry_{index}")
                } else {
                    entry.id
                },
                index,
                title: entry.title.unwrap_or_else(|| format!("Video {index}")),
                channel: entry
                    .channel
                    .or(entry.uploader)
                    .unwrap_or_else(|| playlist_channel.clone()),
                duration,
                duration_str,
                thumbnail,
                url,
            }
        })
        .collect();

    if entries.is_empty() {
        return Err(YtdlError::ProcessFailed(
            "No video entries found in playlist".to_string(),
        ));
    }

    Ok(PlaylistMetadata {
        title: raw.title.unwrap_or_else(|| "Playlist".to_string()),
        channel: playlist_channel,
        entries,
    })
}

/// Fetches flat playlist entries via `yt-dlp --yes-playlist --flat-playlist -J`.
pub fn fetch_playlist_metadata(
    binaries: &BinaryPaths,
    raw_url: &str,
    proxy: Option<&str>,
    cookie_args: &[String],
    logs: Option<&LogBuffer>,
) -> Result<PlaylistMetadata, YtdlError> {
    let url = validate_url(raw_url)?;
    let yt_dlp = binaries.yt_dlp.as_deref().ok_or(YtdlError::YtDlpNotFound)?;

    let mut args = vec![
        "--yes-playlist".to_string(),
        "--flat-playlist".to_string(),
        "-J".to_string(),
        "--no-warnings".to_string(),
        "--compat-options".to_string(),
        "no-youtube-unavailable-videos".to_string(),
    ];
    args.extend(cookie_args.iter().cloned());
    if let Some(p) = proxy.filter(|s| !s.trim().is_empty()) {
        args.push("--proxy".to_string());
        args.push(p.trim().to_string());
    }
    if let Some(js) = binaries.js_runtime.as_deref() {
        args.push("--no-js-runtimes".to_string());
        args.push("--js-runtime".to_string());
        args.push(js.to_string());
    }
    args.push("--".to_string());
    args.push(url.clone());

    if let Some(log) = logs {
        log.push(
            LogLevel::Info,
            "yt-dlp",
            "Fetching playlist metadata",
        );
    }

    let output = subprocess::capture(
        new_command(yt_dlp).args(&args).stdin(Stdio::null()),
        &CancelHandle::new(),
    )?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stderr.trim().is_empty() && let Some(log) = logs {
        for line in stderr.lines() {
            if !line.trim().is_empty() {
                log.push(LogLevel::Warn, "yt-dlp", line);
            }
        }
    }

    if stdout.trim().is_empty() {
        let msg = stderr.trim();
        return Err(YtdlError::ProcessFailed(if msg.is_empty() {
            "Failed to fetch playlist data".to_string()
        } else {
            msg.to_string()
        }));
    }

    parse_playlist_json(&stdout, &url)
}

/// Builds `yt-dlp` arguments for Batch Playlist downloads matching `src/playlist.js`.
pub fn build_batch_playlist_args(binaries: &BinaryPaths, spec: &BatchPlaylistSpec) -> Vec<String> {
    let folder_tpl = if spec.foldername_format.trim().is_empty() {
        "%(playlist_title)s"
    } else {
        spec.foldername_format.trim()
    };
    let file_tpl = if spec.filename_format.trim().is_empty() {
        "%(playlist_index)s.%(title)s.%(ext)s"
    } else {
        spec.filename_format.trim()
    };
    let output_path = spec.download_dir.join(folder_tpl).join(file_tpl);
    let start = spec.range_start.max(1);
    let end_str = spec.range_end.map(|e| e.to_string()).unwrap_or_default();

    let mut args = vec![
        "--yes-playlist".to_string(),
        "-o".to_string(),
        output_path.to_string_lossy().into_owned(),
        "-I".to_string(),
        format!("{start}:{end_str}"),
        "--newline".to_string(),
        "--progress".to_string(),
        "--no-quiet".to_string(),
        "--encoding".to_string(),
        "utf-8".to_string(),
    ];

    if spec.concurrent_fragments > 1 {
        args.push("--concurrent-fragments".to_string());
        args.push(spec.concurrent_fragments.to_string());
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
    args.extend(spec.cookie_args.iter().cloned());
    if let Some(p) = spec.proxy.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push("--proxy".to_string());
        args.push(p.trim().to_string());
    }
    if !spec.custom_args.trim().is_empty() {
        args.extend(filter_playlist_args(&parse_custom_args(&spec.custom_args)));
    }
    args.push("--compat-options".to_string());
    args.push("no-youtube-unavailable-videos".to_string());
    args.push("--print".to_string());
    args.push(
        "before_dl:[Item info] %(.{playlist_index,title,thumbnail,playlist_count})j"
            .to_string(),
    );

    let is_youtube = spec.url.contains("youtube.com/") || spec.url.contains("youtu.be/");
    let can_embed_thumb = !cfg!(target_os = "macos") && spec.embed_thumbnail;
    let codec_filter = build_codec_filter(Some(spec.preferred_codec.as_str()));

    match spec.kind {
        BatchPlaylistKind::Video => {
            let quality = spec.video_quality.as_str();
            let vtype = spec.video_type.as_str();
            if quality == "best" {
                args.push("-f".to_string());
                args.push(format!("bv*{codec_filter}+ba/bv*+ba/best"));
            } else if quality == "worst" {
                args.push("-f".to_string());
                args.push("wv+wa/worst".to_string());
            } else if vtype == "mp4" {
                args.push("-f".to_string());
                args.push(format!(
                    "bestvideo[height<={quality}]{codec_filter}+bestaudio[ext=m4a]/bestvideo[height<={quality}]+bestaudio[ext=m4a]/best[height<={quality}]/best"
                ));
                args.push("--merge-output-format".to_string());
                args.push("mp4".to_string());
                args.push("--recode-video".to_string());
                args.push("mp4".to_string());
            } else if vtype == "webm" {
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
            }
            args.push("--embed-metadata".to_string());
            if spec.download_subtitles {
                args.extend([
                    "--write-subs".into(),
                    "--sub-format".into(),
                    "srt/best".into(),
                    "--convert-subs".into(),
                    "srt".into(),
                    "--sub-langs".into(),
                    "all".into(),
                ]);
            }
            if vtype == "mp4" && is_youtube && can_embed_thumb {
                args.push("--embed-thumbnail".to_string());
            }
        }
        BatchPlaylistKind::Audio => {
            let format = spec.audio_format.as_str();
            let quality = spec.audio_quality.as_str();
            if is_youtube && format == "m4a" && quality == "auto" {
                args.push("-f".to_string());
                args.push("ba[ext=m4a]/ba".to_string());
                args.push("--embed-metadata".to_string());
                if can_embed_thumb {
                    args.push("--embed-thumbnail".to_string());
                }
            } else {
                args.push("-x".to_string());
                args.push("--audio-format".to_string());
                args.push(format.to_string());
                args.push("--audio-quality".to_string());
                args.push(quality.to_string());
                args.push("--embed-metadata".to_string());
                if (format == "mp3" || (format == "m4a" && is_youtube)) && can_embed_thumb {
                    args.push("--embed-thumbnail".to_string());
                }
            }
        }
        BatchPlaylistKind::Thumbnails => {
            args.extend([
                "--write-thumbnail".into(),
                "--convert-thumbnails".into(),
                "png".into(),
                "--skip-download".into(),
            ]);
        }
        BatchPlaylistKind::Links => {
            let links_path = spec.download_dir.join(folder_tpl).join("links.txt");
            args.extend([
                "--skip-download".into(),
                "--print-to-file".into(),
                "webpage_url".into(),
                links_path.to_string_lossy().into_owned(),
            ]);
        }
    }

    args.push("--".to_string());
    args.push(spec.url.clone());
    args
}

/// Parses a single stdout line during a Batch Playlist download.
pub fn parse_batch_playlist_line(line: &str) -> Option<PlaylistBatchEvent> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(json) = trimmed.strip_prefix("[Item info] ") {
        #[derive(Deserialize)]
        struct ItemInfo {
            playlist_index: Option<usize>,
            title: Option<String>,
            thumbnail: Option<String>,
            playlist_count: Option<usize>,
        }

        let item: ItemInfo = serde_json::from_str(json).ok()?;
        return Some(PlaylistBatchEvent::ItemStarted {
            index: item.playlist_index.map_or_else(|| "NA".into(), |n| n.to_string()),
            title: item.title.unwrap_or_else(|| "NA".into()),
            thumbnail: item.thumbnail.unwrap_or_default(),
            total_count: item.playlist_count.filter(|&n| n > 0),
        });
    }

    if let Some((_, after)) = trimmed.split_once("Downloading playlist: ") {
        let name = sanitize_playlist_folder_name(after.trim());
        return Some(PlaylistBatchEvent::PlaylistTitle(name));
    }

    parse_ytdlp_line(trimmed).map(PlaylistBatchEvent::Progress)
}

/// Runs a Batch Playlist download synchronously, emitting structured playlist & item progress events.
pub fn run_batch_playlist(
    binaries: &BinaryPaths,
    spec: &BatchPlaylistSpec,
    cancel: &CancelHandle,
    logs: Option<&LogBuffer>,
    mut on_event: impl FnMut(PlaylistBatchEvent),
) -> Result<(), YtdlError> {
    validate_url(&spec.url).map_err(|err| log_download_error(logs, err))?;
    let yt_dlp = binaries
        .yt_dlp
        .as_deref()
        .ok_or_else(|| log_download_error(logs, YtdlError::YtDlpNotFound))?;
    let args = build_batch_playlist_args(binaries, spec);

    if let Some(log) = logs {
        log.push(
            LogLevel::Info,
            "yt-dlp",
            "Starting playlist download",
        );
    }

    let mut child = cancel
        .spawn(new_command(yt_dlp)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()))
        .map_err(|err| process_error(cancel, err))?;
    let result = stream_output(&mut child, false, |_, line| {
        if cancel.is_cancelled() {
            return false;
        }
        if let Some(event) = parse_batch_playlist_line(line) {
            on_event(event);
        }
        true
    });

    if cancel.is_cancelled() {
        return Err(YtdlError::Cancelled);
    }
    let (status, stderr_text) = result.map_err(|err| log_download_error(logs, err))?;
    check_download_status(status, &stderr_text, logs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_ndjson_with_fallback_urls_and_durations() {
        let input = r#"{"id":"abc123","title":"First Video","channel":"Chan A","view_count":55,"upload_date":"20240101","duration":125,"thumbnails":[{"url":"https://img/1.jpg"}]}
{"id":"xyz789","timestamp":1704067200,"title":"Second","uploader":"Up B","url":"https://youtu.be/xyz789","duration_string":"3:05"}
bad json line
"#;
        assert!(complete_search_page(input).is_err());
        let parsed = parse_search_results_ndjson(input);
        assert!(parsed[0].date_only);
        assert!(!parsed[1].date_only);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].url, "https://www.youtube.com/watch?v=abc123");
        assert_eq!(parsed[0].duration_string, "02:05");
        assert_eq!(parsed[0].channel, "Chan A");
        assert_eq!(parsed[1].url, "https://youtu.be/xyz789");
        assert_eq!(parsed[0].published, 1704067200);
        assert_eq!(parsed[0].view_count, Some(55));
        assert_eq!(parsed[1].duration, 185.);
        assert_eq!(parsed[1].duration_string, "3:05");
        assert_eq!(parsed[1].channel, "Up B");
    }

    #[test]
    fn parses_playlist_json_and_sanitizes_folder_names() {
        let json = r#"{
            "title": "My / Cool: Playlist?",
            "channel": "MainChan",
            "entries": [
                {"id": "v1", "title": "Ep 1", "duration": 90, "view_count": "unknown"},
                null,
                {"id": "v2", "title": "Ep 2", "url": "https://youtu.be/v2", "channel": "Guest"}
            ]
        }"#;
        let meta = parse_playlist_json(json, "https://youtube.com/playlist?list=PL1").unwrap();
        assert_eq!(meta.entries.len(), 2);
        assert_eq!(meta.entries[0].index, 1);
        assert_eq!(meta.entries[0].channel, "MainChan");
        assert_eq!(meta.entries[0].duration_str, "01:30");
        assert_eq!(meta.entries[1].index, 2);
        assert_eq!(meta.entries[1].url, "https://youtu.be/v2");
        assert_eq!(
            sanitize_playlist_folder_name("A:B/C?D*."),
            if cfg!(windows) {
                "A：B⧸C？D＊#"
            } else {
                "A：B⧸C？D＊."
            }
        );
    }

    #[test]
    fn builds_batch_args_and_parses_item_info_events() {
        let bins = BinaryPaths::default();
        let spec = BatchPlaylistSpec {
            url: "https://www.youtube.com/playlist?list=PL1".into(),
            download_dir: PathBuf::from("C:\\Downloads"),
            foldername_format: "%(playlist_title)s".into(),
            filename_format: "%(playlist_index)s.%(title)s.%(ext)s".into(),
            kind: BatchPlaylistKind::Video,
            video_quality: "1080".into(),
            video_type: "mp4".into(),
            preferred_codec: "avc1".into(),
            audio_format: "mp3".into(),
            audio_quality: "auto".into(),
            range_start: 2,
            range_end: Some(5),
            download_subtitles: true,
            embed_thumbnail: true,
            concurrent_fragments: 4,
            custom_args: "--no-playlist --retries 3".into(),
            proxy: Some("http://proxy.example.invalid:8080".into()),
            cookie_args: Default::default(),
        };
        let args = build_batch_playlist_args(&bins, &spec);
        assert!(args.contains(&"--yes-playlist".to_string()));
        assert!(args.contains(&"2:5".to_string()));
        assert!(args.contains(&"--write-subs".to_string()));
        assert!(!args.contains(&"--no-playlist".to_string()));
        assert!(args.contains(&"--retries".to_string()));
        assert!(args.iter().any(|arg| arg == "--proxy"));
        assert!(!args.iter().any(|arg| arg == "--no-check-certificate"));

        let ev1 = parse_batch_playlist_line("[download] Downloading playlist: Rust Talks")
            .expect("playlist title");
        assert_eq!(ev1, PlaylistBatchEvent::PlaylistTitle("Rust Talks".into()));

        let item_info = r#"[Item info] {"playlist_index":2,"title":"Intro ::: \"Video\"","thumbnail":"https://img/1.jpg?a=1&b=2","playlist_count":10}"#;
        assert_eq!(
            parse_batch_playlist_line(&format!("[Exec] Executing command: echo {item_info}")),
            None
        );

        let ev2 = parse_batch_playlist_line(item_info).expect("item info");
        assert_eq!(
            ev2,
            PlaylistBatchEvent::ItemStarted {
                index: "2".into(),
                title: "Intro ::: \"Video\"".into(),
                thumbnail: "https://img/1.jpg?a=1&b=2".into(),
                total_count: Some(10),
            }
        );
        assert_eq!(
            parse_batch_playlist_line(r#"[Item info] {"title":"Single video","thumbnail":null}"#),
            Some(PlaylistBatchEvent::ItemStarted {
                index: "NA".into(),
                title: "Single video".into(),
                thumbnail: String::new(),
                total_count: None,
            })
        );
    }
}
