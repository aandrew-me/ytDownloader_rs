//! Shared application state across Home, Logs, and Preferences views.

use std::path::PathBuf;

use gpui_kit::base::{LayoutDirection, LogicalStyledExt as _};
use gpui_kit::{App, Div, EventEmitter, Styled as _, div};
use ytdl_core::binaries::{
    BinaryPaths, ffmpeg_version, ffprobe_version, js_runtime_version, ytdlp_version,
};
use ytdl_core::config::AppConfig;
use ytdl_core::history::{DownloadHistory, HistoryItem};
use ytdl_core::i18n::{Translations, is_rtl_locale};
use ytdl_core::logs::{LogBuffer, LogLevel, SystemDiagnostics};

/// Horizontal flex row that flips to right-to-left when `LayoutDirection::global(cx)` is RTL.
pub fn h_flex_dir(cx: &App) -> Div {
    gpui_kit::component::h_flex().flex_row_dir(cx)
}

pub fn select_option_cursor() -> impl gpui_kit::IntoElement {
    // Select supplies the positioned row and handles clicks. Cover its padding too.
    let cursor = div().absolute().inset_0().cursor_pointer();
    #[cfg(test)]
    let cursor = {
        use gpui_kit::{InteractiveElement as _, TestSupportExt as _};
        cursor.id("select-option-cursor").test_support()
    };
    cursor
}

pub struct ProbedBinaries {
    pub binaries: BinaryPaths,
    pub ytdlp_version: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_version: Option<String>,
    pub js_runtime_version: Option<String>,
}

/// Resolves binary paths and queries tool versions (runs subprocesses; call off the UI thread).
pub fn probe_binaries(
    ytdlp_source: &str,
    ytdlp_path: &str,
    ffmpeg_source: &str,
) -> ProbedBinaries {
    let binaries = BinaryPaths::resolve_for_config(ytdlp_source, ytdlp_path, ffmpeg_source);
    let ytdlp_ver = binaries.yt_dlp.as_deref().and_then(ytdlp_version);
    let ffmpeg_ver = binaries.ffmpeg.as_deref().and_then(ffmpeg_version);
    let ffprobe_ver = binaries.ffprobe.as_deref().and_then(ffprobe_version);
    let js_runtime_ver = binaries.js_runtime.as_deref().and_then(js_runtime_version);
    ProbedBinaries {
        binaries,
        ytdlp_version: ytdlp_ver,
        ffmpeg_version: ffmpeg_ver,
        ffprobe_version: ffprobe_ver,
        js_runtime_version: js_runtime_ver,
    }
}

pub enum AppStateEvent {
    SyncTray,
    SyncHotkey,
    SetHotkeyPaused(bool),
    InstallAppUpdate,
    ShowManualAppUpdate { version: String, url: String },
}

impl EventEmitter<AppStateEvent> for AppState {}

pub struct AppState {
    pub config: AppConfig,
    pub binaries: BinaryPaths,
    pub translations: Translations,
    pub logs: LogBuffer,
    pub ytdlp_version: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_version: Option<String>,
    pub js_runtime_version: Option<String>,
    pub history: DownloadHistory,
    pub resolved_proxy: Option<String>,
    pub ytdlp_download_progress: Option<f32>,
    pub ytdlp_download_error: Option<String>,
    pub app_update: crate::updater::Status,
    pub app_update_epoch: u64,
    session_download_dir: Option<PathBuf>,
    persist: bool,
}

impl AppState {
    pub fn load() -> Self {
        let config = AppConfig::load();
        let probed = probe_binaries(
            &config.ytdlp_source,
            &config.ytdlp_path,
            &config.ffmpeg_source,
        );
        let translations = Translations::load(&config.locale);
        let logs = LogBuffer::new();
        let history = DownloadHistory::load();
        let active_proxy = config.effective_proxy();
        crate::http_img::set_proxy_policy(&config.proxy_mode, active_proxy.clone());

        logs.push(
            LogLevel::Info,
            "app",
            format!(
                "Initialized ytDownloader v{} (OS: {} ({}), locale: {}, yt-dlp: {}, FFmpeg: {}, JS Runtime: {}, proxy: {})",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                translations.locale,
                probed.ytdlp_version.as_deref().unwrap_or("version unavailable"),
                probed.ffmpeg_version.as_deref().unwrap_or("version unavailable"),
                probed.js_runtime_version.as_deref().unwrap_or("version unavailable"),
                active_proxy.as_deref().unwrap_or("direct")
            ),
        );

        Self {
            config,
            binaries: probed.binaries,
            translations,
            logs,
            ytdlp_version: probed.ytdlp_version,
            ffmpeg_version: probed.ffmpeg_version,
            ffprobe_version: probed.ffprobe_version,
            js_runtime_version: probed.js_runtime_version,
            history,
            resolved_proxy: active_proxy,
            ytdlp_download_progress: None,
            ytdlp_download_error: None,
            app_update: Default::default(),
            app_update_epoch: 0,
            session_download_dir: None,
            persist: true,
        }
    }

    #[cfg(test)]
    pub fn new_for_test() -> Self {
        Self {
            config: AppConfig::default(),
            binaries: BinaryPaths::default(),
            translations: Translations::load("en"),
            logs: LogBuffer::new(),
            ytdlp_version: None,
            ffmpeg_version: None,
            ffprobe_version: None,
            js_runtime_version: None,
            history: DownloadHistory::load_from(
                &std::env::temp_dir().join("ytdl_app_test_history_nonexistent.json"),
            ),
            resolved_proxy: None,
            ytdlp_download_progress: None,
            ytdlp_download_error: None,
            app_update: Default::default(),
            app_update_epoch: 0,
            session_download_dir: None,
            persist: false,
        }
    }

    pub fn record_history(&mut self, item: HistoryItem) {
        if !self.persist {
            return;
        }
        if let Err(err) = self.history.add_download(item) {
            self.logs.push(
                LogLevel::Error,
                "history",
                format!("Failed to save download history: {err}"),
            );
        }
    }

    /// Persists config to disk without running blocking system-proxy detection on the UI thread.
    pub fn save(&mut self) {
        if self.config.proxy_mode != "system" {
            self.resolved_proxy = self.config.effective_proxy();
        }
        crate::http_img::set_proxy_policy(&self.config.proxy_mode, self.resolved_proxy.clone());
        if !self.persist {
            return;
        }
        if let Err(err) = self.config.save() {
            self.logs
                .push(LogLevel::Error, "config", format!("Failed to save config: {err}"));
        }
    }

    pub fn apply_system_proxy(&mut self, detected: Option<String>) {
        self.resolved_proxy = detected;
        crate::http_img::set_proxy_policy(&self.config.proxy_mode, self.resolved_proxy.clone());
    }

    pub fn apply_probed_binaries(&mut self, probed: ProbedBinaries) {
        self.binaries = probed.binaries;
        self.ytdlp_version = probed.ytdlp_version;
        self.ffmpeg_version = probed.ffmpeg_version;
        self.ffprobe_version = probed.ffprobe_version;
        self.js_runtime_version = probed.js_runtime_version;
        self.logs.push(
            LogLevel::Info,
            "binaries",
            format!(
                "Reloaded binaries (yt-dlp: {}, ffmpeg: {})",
                self.binaries
                    .yt_dlp
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "missing".into()),
                self.binaries
                    .ffmpeg
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "missing".into()),
            ),
        );
    }

    pub fn reload_binaries(&mut self) {
        let probed = probe_binaries(
            &self.config.ytdlp_source,
            &self.config.ytdlp_path,
            &self.config.ffmpeg_source,
        );
        self.apply_probed_binaries(probed);
    }

    pub fn set_locale(&mut self, locale: &str) {
        self.config.locale = locale.to_string();
        self.config.right_to_left = Some(is_rtl_locale(locale));
        self.translations = Translations::load(locale);
        self.save();
    }

    pub fn layout_direction(&self) -> LayoutDirection {
        if self.config.is_rtl() {
            LayoutDirection::Rtl
        } else {
            LayoutDirection::Ltr
        }
    }

    pub fn sync_layout_direction(&self, cx: &mut App) {
        self.layout_direction().set_global(cx);
    }

    pub fn download_dir(&self) -> PathBuf {
        self.session_download_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from(&self.config.download_path))
    }

    pub fn set_session_download_dir(&mut self, path: PathBuf) {
        self.session_download_dir = Some(path);
    }

    pub fn diagnostics(&self) -> SystemDiagnostics {
        SystemDiagnostics {
            version: env!("CARGO_PKG_VERSION").to_string(),
            platform: format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH),
            yt_dlp_path: self
                .binaries
                .yt_dlp
                .as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "Not resolved".into()),
            ffmpeg_path: self
                .binaries
                .ffmpeg
                .as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "Not resolved".into()),
            js_runtime_path: self
                .binaries
                .js_runtime
                .clone()
                .unwrap_or_else(|| "Not resolved".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ytdl_core::config::config_file_path;

    #[test]
    fn test_state_save_does_not_touch_user_config() {
        let cfg_path = config_file_path();
        let before = std::fs::read(&cfg_path).ok();

        let mut st = AppState::new_for_test();
        st.config.cookie_source = "netscape".into();
        st.config.proxy_mode = "custom".into();
        st.save();

        let after = std::fs::read(&cfg_path).ok();
        assert_eq!(before, after);
    }

    #[test]
    fn session_download_dir_overrides_config_without_changing_it() {
        let mut st = AppState::new_for_test();
        let configured = st.config.download_path.clone();
        let session = std::env::temp_dir().join("ytdl_session_downloads");

        st.set_session_download_dir(session.clone());

        assert_eq!(st.download_dir(), session);
        assert_eq!(st.config.download_path, configured);
    }
}
