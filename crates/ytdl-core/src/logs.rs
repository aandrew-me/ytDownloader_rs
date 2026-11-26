//! In-app ring-buffer logging, system diagnostics, and GitHub issue report builder.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use url::form_urlencoded;

pub const MAX_LOGS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub time: String,
    pub level: LogLevel,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct SystemDiagnostics {
    pub version: String,
    pub platform: String,
    pub yt_dlp_path: String,
    pub ffmpeg_path: String,
    pub js_runtime_path: String,
}

/// Truncates a single log message to 2000 characters like `formatLogArg` in `src/logs.js`.
pub fn truncate_log_message(message: &str) -> String {
    let char_count = message.chars().count();
    if char_count > 2000 {
        let prefix: String = message.chars().take(2000).collect();
        format!("{prefix}... [truncated]")
    } else {
        message.to_string()
    }
}

fn current_hms_string() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() % 86_400)
        .unwrap_or(0);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}Z")
}

/// Thread-safe ring buffer of recent app & subprocess log entries.
#[derive(Debug, Clone, Default)]
pub struct LogBuffer {
    inner: Arc<Mutex<VecDeque<LogEntry>>>,
}

impl LogBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, level: LogLevel, source: impl Into<String>, message: impl AsRef<str>) {
        let entry = LogEntry {
            time: current_hms_string(),
            level,
            source: source.into(),
            message: truncate_log_message(message.as_ref()),
        };
        if let Ok(mut guard) = self.inner.lock() {
            if guard.len() >= MAX_LOGS {
                guard.pop_front();
            }
            guard.push_back(entry);
        }
    }

    pub fn snapshot(&self) -> Vec<LogEntry> {
        self.inner
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.clear();
        }
    }
}

pub fn format_logs_text(entries: &[LogEntry]) -> String {
    entries
        .iter()
        .map(|e| format!("[{}] [{}] [{}] {}", e.time, e.source, e.level.as_str(), e.message))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn build_issue_markdown(diag: &SystemDiagnostics, entries: &[LogEntry]) -> String {
    let logs_text = format_logs_text(entries);
    let body_logs = if logs_text.is_empty() {
        "No logs recorded."
    } else {
        logs_text.as_str()
    };

    [
        "### Environment",
        &format!("- **ytDownloader Version:** v{}", diag.version),
        &format!("- **Platform / OS:** {}", diag.platform),
        &format!("- **yt-dlp Path:** `{}`", diag.yt_dlp_path),
        &format!("- **FFmpeg Path:** `{}`", diag.ffmpeg_path),
        &format!("- **JS Runtime:** `{}`", diag.js_runtime_path),
        "",
        "### Description",
        "<!-- Please describe the issue and what you were trying to download or do -->",
        "",
        "### Steps to Reproduce",
        "1. ",
        "2. ",
        "",
        "### Logs",
        "```text",
        body_logs,
        "```",
    ]
    .join("\n")
}

pub fn build_github_issue_url(diag: &SystemDiagnostics, repo: &str) -> String {
    let body = [
        "### Environment",
        &format!("- **ytDownloader Version:** v{}", diag.version),
        &format!("- **Platform / OS:** {}", diag.platform),
        &format!("- **yt-dlp Path:** `{}`", diag.yt_dlp_path),
        &format!("- **FFmpeg Path:** `{}`", diag.ffmpeg_path),
        &format!("- **JS Runtime:** `{}`", diag.js_runtime_path),
        "",
        "### Description",
        "<!-- Please describe the issue and what you were trying to download or do -->",
        "",
        "### Steps to Reproduce",
        "1. ",
        "2. ",
        "",
        "### Relevant Logs",
        "<!-- Full logs & diagnostics were copied to your clipboard. Paste them below (Ctrl+V / Cmd+V) -->",
        "```text",
        "",
        "```",
    ]
    .join("\n");

    let query: String = form_urlencoded::Serializer::new(String::new())
        .append_pair("title", "[Bug]: ")
        .append_pair("body", &body)
        .finish();
    format!("https://github.com/{repo}/issues/new?{query}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_ring_buffer_limit() {
        let buf = LogBuffer::new();
        for i in 0..(MAX_LOGS + 25) {
            buf.push(LogLevel::Info, "app", format!("msg {i}"));
        }
        assert_eq!(buf.len(), MAX_LOGS);
        let items = buf.snapshot();
        assert_eq!(items.first().map(|e| e.message.as_str()), Some("msg 25"));
    }

    #[test]
    fn builds_markdown_and_github_url() {
        let diag = SystemDiagnostics {
            version: "0.1.0".into(),
            platform: "windows (x86_64)".into(),
            yt_dlp_path: "C:\\yt-dlp.exe".into(),
            ffmpeg_path: "C:\\ffmpeg.exe".into(),
            js_runtime_path: "node:C:\\node.exe".into(),
        };
        let buf = LogBuffer::new();
        buf.push(LogLevel::Warn, "yt-dlp", "sample warning");
        let md = build_issue_markdown(&diag, &buf.snapshot());
        assert!(md.contains("v0.1.0"));
        assert!(md.contains("sample warning"));
        let url = build_github_issue_url(&diag, "aandrew-me/ytDownloader");
        assert!(url.starts_with("https://github.com/aandrew-me/ytDownloader/issues/new?"));
    }
}
