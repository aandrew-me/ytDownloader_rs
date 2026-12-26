//! Download history persistence, filtering, stats, and export (`src/history.js` equivalent).

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::user_data_dir;
use crate::logs::{LogBuffer, LogLevel};

pub const MAX_HISTORY_ITEMS: usize = 800;

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    #[serde(default)]
    pub id: String,
    #[serde(default = "default_unknown_title")]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub file_size: u64,
    #[serde(default = "default_unknown_format")]
    pub format: String,
    #[serde(default)]
    pub thumbnail: String,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub download_date: String,
    #[serde(default)]
    pub timestamp: u64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

fn default_unknown_title() -> String {
    "Unknown".to_string()
}

fn default_unknown_format() -> String {
    "unknown".to_string()
}

impl Default for HistoryItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: default_unknown_title(),
            url: String::new(),
            filename: String::new(),
            file_path: String::new(),
            file_size: 0,
            format: default_unknown_format(),
            thumbnail: String::new(),
            duration: 0.0,
            download_date: String::new(),
            timestamp: 0,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryStats {
    pub total_downloads: usize,
    pub total_size: u64,
    pub by_format: BTreeMap<String, usize>,
    pub most_common_format: Option<String>,
}

pub fn history_file_path() -> PathBuf {
    user_data_dir().join("download_history.json")
}

/// Converts a UNIX millisecond timestamp to an ISO-8601 UTC string (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
pub fn format_iso_utc(millis: u64) -> String {
    let secs = (millis / 1000) as i64;
    let ms = millis % 1000;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil-from-days algorithm (0 = 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z")
}

/// Formats an ISO-8601 date string cleanly for display (`YYYY-MM-DD`).
pub fn format_display_date(iso: &str) -> String {
    let trimmed = iso.trim();
    if trimmed.is_empty() {
        return "N/A".to_string();
    }
    if let Some((date_part, _)) = trimmed.split_once('T') {
        return date_part.to_string();
    }
    trimmed.to_string()
}

/// Formats history item duration like `src/history_ui.js` (`1h 05m`, `4m 12s`, `38s`).
pub fn format_duration_short(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return String::new();
    }
    let total = seconds.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{s}s")
    }
}

pub(crate) fn current_epoch_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn generate_unique_id(ts_millis: u64) -> String {
    let seq = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{ts_millis:x}-{seq:06x}")
}

fn sanitize_csv_field(value: &str) -> String {
    let mut sanitized = value.replace('"', "\"\"");
    if sanitized.starts_with(['=', '+', '-', '@']) {
        sanitized.insert(0, '\'');
    }
    format!("\"{sanitized}\"")
}

fn write_history(path: &Path, items: &[HistoryItem]) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    {
        let mut out = io::BufWriter::new(temp.as_file_mut());
        serde_json::to_writer(&mut out, items).map_err(io::Error::other)?;
        out.flush()?;
    }
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

type Snapshot = Arc<Vec<HistoryItem>>;

#[derive(Default)]
struct PendingWrite {
    items: Option<Snapshot>,
    confirmations: Vec<Box<dyn FnOnce() + Send>>,
}

impl std::fmt::Debug for PendingWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingWrite")
            .field("confirmations", &self.confirmations.len())
            .finish_non_exhaustive()
    }
}

/// A single replaceable pending snapshot, never a queue of whole histories.
/// The writer releases the lock before touching the filesystem.
#[derive(Debug)]
struct HistoryWriter {
    pending: Arc<Mutex<PendingWrite>>,
    wake: SyncSender<()>,
    worker: JoinHandle<io::Result<()>>,
}

impl HistoryWriter {
    fn start(path: PathBuf, logs: LogBuffer) -> io::Result<Self> {
        let pending: Arc<Mutex<PendingWrite>> = Arc::default();
        let latest = pending.clone();
        let (wake, rx) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("history-writer".into())
            .spawn(move || {
                let mut result = Ok(());
                while rx.recv().is_ok() {
                    // Batch bursts of completions without indefinitely deferring a busy queue.
                    // Closing the channel on quit interrupts the wait and flushes now.
                    let deadline = Instant::now() + Duration::from_millis(40);
                    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
                        if rx.recv_timeout(remaining).is_err() {
                            break;
                        }
                    }
                    let (items, mut confirmations) = {
                        let mut pending = latest.lock().unwrap_or_else(|e| e.into_inner());
                        let Some(items) = pending.items.take() else {
                            continue;
                        };
                        (items, std::mem::take(&mut pending.confirmations))
                    };
                    result = write_history(&path, &items);
                    if let Err(err) = &result {
                        logs.push(
                            LogLevel::Error,
                            "history",
                            format!("Failed to save history: {err}"),
                        );
                        latest
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .confirmations
                            .append(&mut confirmations);
                    } else {
                        for confirm in confirmations {
                            confirm();
                        }
                    }
                }
                result
            })?;
        Ok(Self {
            pending,
            wake,
            worker,
        })
    }

    fn queue(&self, items: &Snapshot, confirm: Option<Box<dyn FnOnce() + Send>>) -> io::Result<()> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.items = Some(items.clone());
        pending.confirmations.extend(confirm);
        drop(pending);
        match self.wake.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) => Ok(()),
            Err(TrySendError::Disconnected(())) => Err(io::Error::other("history writer stopped")),
        }
    }

    fn finish(self) -> io::Result<()> {
        drop(self.wake);
        self.worker
            .join()
            .map_err(|_| io::Error::other("history writer stopped"))?
    }
}

#[derive(Debug)]
pub struct DownloadHistory {
    path: PathBuf,
    items: Snapshot,
    load_error: Option<String>,
    writer: Option<HistoryWriter>,
}

impl DownloadHistory {
    /// Empty history bound to the default on-disk path; contents load off-thread at startup.
    pub fn empty() -> Self {
        Self::empty_at(history_file_path())
    }

    fn empty_at(path: PathBuf) -> Self {
        Self {
            path,
            items: Arc::default(),
            load_error: None,
            writer: None,
        }
    }

    pub fn load_from(path: impl AsRef<Path>) -> Self {
        let mut history = Self::empty_at(path.as_ref().to_path_buf());
        history.reload();
        history
    }

    pub fn reload(&mut self) {
        let loaded = self.flush().and_then(|_| match std::fs::read(&self.path) {
            Ok(raw) => serde_json::from_slice::<Vec<HistoryItem>>(&raw).map_err(io::Error::other),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => Err(err),
        });
        match loaded {
            Ok(mut items) => {
                items.truncate(MAX_HISTORY_ITEMS);
                self.items = Arc::new(items);
                self.load_error = None;
            }
            Err(err) => {
                self.load_error = Some(format!(
                    "Could not read history. Saving is disabled to preserve the original file: {err}"
                ))
            }
        }
    }

    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    pub fn load() -> Self {
        Self::load_from(history_file_path())
    }

    /// Opt in after startup. Other callers retain synchronous saves.
    pub fn enable_background_saves(&mut self, logs: LogBuffer) -> io::Result<()> {
        if self.writer.is_none() && self.load_error.is_none() {
            self.writer = Some(HistoryWriter::start(self.path.clone(), logs)?);
        }
        Ok(())
    }

    /// Drain all pending work on shutdown, including the last coalesced snapshot.
    pub fn flush(&mut self) -> io::Result<()> {
        if let Some(writer) = self.writer.take() {
            writer.finish()?;
        }
        Ok(())
    }

    pub fn save(&self) -> io::Result<()> {
        if let Some(err) = &self.load_error {
            return Err(io::Error::other(err.clone()));
        }
        match &self.writer {
            Some(writer) => writer.queue(&self.items, None),
            None => write_history(&self.path, &self.items),
        }
    }

    fn items_mut(&mut self) -> &mut Vec<HistoryItem> {
        // The edit immediately queues a newer snapshot. Reclaim a not-yet-started
        // one so only a concurrent write can force a deep copy.
        if let Some(writer) = &self.writer {
            writer
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .items
                .take();
        }
        Arc::make_mut(&mut self.items)
    }

    pub fn items(&self) -> &[HistoryItem] {
        &self.items
    }

    /// Share a consistent view with background folder scans without copying every entry.
    pub fn snapshot(&self) -> Arc<Vec<HistoryItem>> {
        self.items.clone()
    }

    /// Acknowledge a replayable item only after its snapshot reaches disk.
    pub fn add_confirmed(
        &mut self,
        item: HistoryItem,
        confirm: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        if item.id.is_empty() || !self.items.iter().any(|old| old.id == item.id) {
            self.insert_download(item);
        }
        if let Some(writer) = &self.writer {
            writer.queue(&self.items, Some(Box::new(confirm)))
        } else {
            self.save()?;
            confirm();
            Ok(())
        }
    }

    pub fn add_download(&mut self, item: HistoryItem) -> io::Result<HistoryItem> {
        let item = self.insert_download(item);
        self.save()?;
        Ok(item)
    }

    fn insert_download(&mut self, mut item: HistoryItem) -> HistoryItem {
        let now = current_epoch_millis();
        if item.timestamp == 0 {
            item.timestamp = now;
        }
        if item.download_date.trim().is_empty() {
            item.download_date = format_iso_utc(item.timestamp);
        }
        if item.id.trim().is_empty() {
            item.id = generate_unique_id(item.timestamp);
        }
        if item.title.trim().is_empty() {
            item.title = default_unknown_title();
        }
        if item.format.trim().is_empty() {
            item.format = default_unknown_format();
        }

        let items = self.items_mut();
        items.insert(0, item.clone());
        items.truncate(MAX_HISTORY_ITEMS);
        item
    }

    pub fn filter(&self, search_term: &str, format: &str) -> Vec<&HistoryItem> {
        let term = search_term.trim().to_ascii_lowercase();
        let fmt = format.trim().to_ascii_lowercase();

        self.items
            .iter()
            .filter(|item| {
                let matches_search = term.is_empty()
                    || item.title.to_ascii_lowercase().contains(&term)
                    || item.url.to_ascii_lowercase().contains(&term);
                let matches_format = fmt.is_empty() || item.format.to_ascii_lowercase() == fmt;
                matches_search && matches_format
            })
            .collect()
    }

    pub fn remove_item(&mut self, id: &str) -> io::Result<bool> {
        let Some(pos) = self.items.iter().position(|item| item.id == id) else {
            return Ok(false);
        };
        self.items_mut().remove(pos);
        self.save()?;
        Ok(true)
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.items_mut().clear();
        self.save()
    }

    pub fn stats(&self) -> HistoryStats {
        let mut by_format: BTreeMap<String, usize> = BTreeMap::new();
        let mut total_size = 0u64;

        for item in self.items.iter() {
            total_size = total_size.saturating_add(item.file_size);
            let fmt = item.format.to_ascii_lowercase();
            *by_format.entry(fmt).or_insert(0) += 1;
        }

        let most_common_format = by_format
            .iter()
            .max_by(|(fmt_a, cnt_a), (fmt_b, cnt_b)| {
                cnt_a.cmp(cnt_b).then_with(|| fmt_b.cmp(fmt_a))
            })
            .map(|(fmt, _)| fmt.to_ascii_uppercase());

        HistoryStats {
            total_downloads: self.items.len(),
            total_size,
            by_format,
            most_common_format,
        }
    }

    pub fn export_json(&self) -> String {
        serde_json::to_string_pretty(self.items()).unwrap_or_else(|_| "[]".to_string())
    }

    pub fn export_csv(&self) -> String {
        if self.items.is_empty() {
            return "No history to export\n".to_string();
        }
        let mut out = String::from("Title,URL,Filename,Format,File Size (bytes),Download Date\n");
        for item in self.items.iter() {
            let size_str = item.file_size.to_string();
            let row = [
                sanitize_csv_field(&item.title),
                sanitize_csv_field(&item.url),
                sanitize_csv_field(&item.filename),
                sanitize_csv_field(&item.format),
                sanitize_csv_field(&size_str),
                sanitize_csv_field(&item.download_date),
            ]
            .join(",");
            out.push_str(&row);
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_history_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ytdl_hist_test_{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("download_history.json")
    }

    #[test]
    fn formats_iso_timestamps_and_durations() {
        assert_eq!(format_iso_utc(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            format_iso_utc(1_700_000_000_123),
            "2023-11-14T22:13:20.123Z"
        );
        assert_eq!(
            format_display_date("2023-11-14T22:13:20.123Z"),
            "2023-11-14"
        );
        assert_eq!(format_duration_short(45.0), "45s");
        assert_eq!(format_duration_short(125.0), "2m 5s");
        assert_eq!(format_duration_short(3725.0), "1h 2m");
    }

    #[test]
    fn enforces_max_cap_and_persists_electron_schema() {
        let path = temp_history_path("cap");
        let mut hist = DownloadHistory::load_from(&path);
        hist.enable_background_saves(LogBuffer::new()).unwrap();
        for i in 0..805 {
            hist.add_download(HistoryItem {
                id: format!("id-{i}"),
                title: format!("Video {i}"),
                url: format!("https://example.com/{i}"),
                filename: format!("video_{i}.mp4"),
                file_path: format!("/tmp/video_{i}.mp4"),
                file_size: 1000,
                format: "mp4".into(),
                duration: 60.0,
                ..Default::default()
            })
            .expect("save history");
        }
        assert_eq!(hist.items().len(), MAX_HISTORY_ITEMS);
        assert_eq!(hist.items()[0].id, "id-804");

        hist.flush().unwrap();
        let reloaded = DownloadHistory::load_from(&path);
        assert_eq!(reloaded.items().len(), MAX_HISTORY_ITEMS);
        assert_eq!(reloaded.items()[0].title, "Video 804");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn unreadable_and_corrupt_history_are_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        std::fs::write(&path, b"not-json").unwrap();
        let mut history = DownloadHistory::load_from(&path);
        assert!(history.load_error().is_some());
        history.enable_background_saves(LogBuffer::new()).unwrap();
        assert!(history.add_download(HistoryItem::default()).is_err());
        assert!(history.clear().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"not-json");
        let directory = DownloadHistory::load_from(dir.path());
        assert!(directory.load_error().is_some());
        assert!(directory.save().is_err());
    }

    #[test]
    fn background_updates_preserve_order_and_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        std::fs::write(&path, r#"[{"id":"old","extraField":{"v":1}}]"#).unwrap();
        let mut history = DownloadHistory::load_from(&path);
        history.enable_background_saves(LogBuffer::new()).unwrap();
        let added = history.add_download(HistoryItem::default()).unwrap();
        history.remove_item(&added.id).unwrap();
        history.flush().unwrap();
        let loaded = DownloadHistory::load_from(&path);
        assert_eq!(loaded.items(), history.items());
        assert_eq!(loaded.items()[0].extra["extraField"]["v"], 1);

        history.enable_background_saves(LogBuffer::new()).unwrap();
        history.clear().unwrap();
        history.add_download(HistoryItem::default()).unwrap();
        history.flush().unwrap();
        assert_eq!(DownloadHistory::load_from(&path).items(), history.items());
        assert_eq!(history.items().len(), 1);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_background_write_surfaces_on_flush_and_in_logs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let logs = LogBuffer::new();
        let mut history = DownloadHistory::load_from(&path);
        history.enable_background_saves(logs.clone()).unwrap();
        std::fs::create_dir(&path).unwrap();
        history.add_download(HistoryItem::default()).unwrap();
        assert!(history.flush().is_err());
        assert!(path.is_dir());
        assert_eq!(logs.snapshot()[0].level, LogLevel::Error);
    }

    #[test]
    fn filters_stats_and_sanitizes_csv_export() {
        let path = temp_history_path("csv");
        let mut hist = DownloadHistory::load_from(&path);
        assert_eq!(hist.export_csv(), "No history to export\n");

        hist.add_download(HistoryItem {
            id: "1".into(),
            title: "=CMD(\"evil\")".into(),
            url: "https://youtu.be/abc".into(),
            filename: "song.mp3".into(),
            file_path: "C:\\Downloads\\song.mp3".into(),
            file_size: 2048,
            format: "mp3".into(),
            download_date: "2026-11-26T10:00:00.000Z".into(),
            timestamp: 1,
            ..Default::default()
        })
        .unwrap();
        hist.add_download(HistoryItem {
            id: "2".into(),
            title: "Rust Tutorial".into(),
            url: "https://youtu.be/def".into(),
            filename: "rust.mp4".into(),
            file_path: "C:\\Downloads\\rust.mp4".into(),
            file_size: 4096,
            format: "mp4".into(),
            download_date: "2026-11-26T11:00:00.000Z".into(),
            timestamp: 2,
            ..Default::default()
        })
        .unwrap();
        hist.add_download(HistoryItem {
            id: "3".into(),
            title: "Clip 2".into(),
            url: "https://youtu.be/ghi".into(),
            filename: "clip.mp4".into(),
            file_path: "C:\\Downloads\\clip.mp4".into(),
            file_size: 1024,
            format: "mp4".into(),
            download_date: "2026-11-26T12:00:00.000Z".into(),
            timestamp: 3,
            ..Default::default()
        })
        .unwrap();

        assert_eq!(hist.filter("rust", "").len(), 1);
        assert_eq!(hist.filter("", "MP4").len(), 2);

        let stats = hist.stats();
        assert_eq!(stats.total_downloads, 3);
        assert_eq!(stats.total_size, 7168);
        assert_eq!(stats.most_common_format.as_deref(), Some("MP4"));

        let csv = hist.export_csv();
        assert!(csv.starts_with("Title,URL,Filename,Format,File Size (bytes),Download Date\n"));
        assert!(csv.contains("\"'=CMD(\"\"evil\"\")\""));

        assert!(hist.remove_item("2").unwrap());
        assert_eq!(hist.items().len(), 2);
        hist.clear().unwrap();
        assert!(hist.items().is_empty());

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
