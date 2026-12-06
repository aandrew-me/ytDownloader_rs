//! Download history persistence, filtering, stats, and export (`src/history.js` equivalent).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::user_data_dir;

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

fn current_epoch_millis() -> u64 {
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

#[derive(Debug, Clone)]
pub struct DownloadHistory {
    path: PathBuf,
    items: Vec<HistoryItem>,
}

impl DownloadHistory {
    /// Empty history bound to the default on-disk path; contents load off-thread at startup.
    pub fn empty() -> Self {
        Self {
            path: history_file_path(),
            items: Vec::new(),
        }
    }

    pub fn load_from(path: impl AsRef<Path>) -> Self {
        let mut history = Self {
            path: path.as_ref().to_path_buf(),
            items: Vec::new(),
        };
        history.reload();
        history
    }

    pub fn reload(&mut self) {
        self.items = std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<HistoryItem>>(&raw).ok())
            .unwrap_or_default();
    }

    pub fn load() -> Self {
        Self::load_from(history_file_path())
    }

    pub fn save(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.items).map_err(io::Error::other)?;
        std::fs::write(&self.path, json)
    }

    pub fn items(&self) -> &[HistoryItem] {
        &self.items
    }

    pub fn add_download(&mut self, mut item: HistoryItem) -> io::Result<HistoryItem> {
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

        self.items.insert(0, item.clone());
        if self.items.len() > MAX_HISTORY_ITEMS {
            self.items.truncate(MAX_HISTORY_ITEMS);
        }
        self.save()?;
        Ok(item)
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
                let matches_format =
                    fmt.is_empty() || item.format.to_ascii_lowercase() == fmt;
                matches_search && matches_format
            })
            .collect()
    }

    pub fn remove_item(&mut self, id: &str) -> io::Result<bool> {
        let Some(pos) = self.items.iter().position(|item| item.id == id) else {
            return Ok(false);
        };
        self.items.remove(pos);
        self.save()?;
        Ok(true)
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.items.clear();
        self.save()
    }

    pub fn stats(&self) -> HistoryStats {
        let mut by_format: BTreeMap<String, usize> = BTreeMap::new();
        let mut total_size = 0u64;

        for item in &self.items {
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
        serde_json::to_string_pretty(&self.items).unwrap_or_else(|_| "[]".to_string())
    }

    pub fn export_csv(&self) -> String {
        if self.items.is_empty() {
            return "No history to export\n".to_string();
        }
        let mut out = String::from("Title,URL,Filename,Format,File Size (bytes),Download Date\n");
        for item in &self.items {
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
        assert_eq!(format_display_date("2023-11-14T22:13:20.123Z"), "2023-11-14");
        assert_eq!(format_duration_short(45.0), "45s");
        assert_eq!(format_duration_short(125.0), "2m 5s");
        assert_eq!(format_duration_short(3725.0), "1h 2m");
    }

    #[test]
    fn enforces_max_cap_and_persists_electron_schema() {
        let path = temp_history_path("cap");
        let mut hist = DownloadHistory::load_from(&path);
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

        let reloaded = DownloadHistory::load_from(&path);
        assert_eq!(reloaded.items().len(), MAX_HISTORY_ITEMS);
        assert_eq!(reloaded.items()[0].title, "Video 804");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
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
