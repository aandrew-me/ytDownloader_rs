//! Shared application state across Home, Logs, and Preferences views.

use std::path::PathBuf;

use gpui_kit::base::{LayoutDirection, LogicalStyledExt as _};
use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{Anchor, App, ClipboardItem, Div, Entity, EventEmitter, Styled as _, Window, div};
use ytdownloader_core::binaries::{
    BinaryPaths, YtDlpUpdateEvent, ffmpeg_version, ffprobe_version, js_runtime_version, ytdlp_version,
};
use ytdownloader_core::config::{AppConfig, ProxyPolicy};
use ytdownloader_core::history::{DownloadHistory, HistoryItem};
use ytdownloader_core::i18n::{Translations, is_rtl_locale};
use ytdownloader_core::logs::{LogBuffer, LogLevel, SystemDiagnostics};

pub(crate) const MISSING_YTDLP_OVERRIDE: &str =
    "YTDOWNLOADER_YTDLP_PATH is set, but no file exists there.";

/// Horizontal flex row that flips to right-to-left when `LayoutDirection::global(cx)` is RTL.
pub fn h_flex_dir(cx: &App) -> Div {
    gpui_kit::component::h_flex().flex_row_dir(cx)
}

pub(crate) fn copy_url(url: &str, tr: &Translations, window: &mut Window, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(url.to_owned()));
    let message = tr.t("urlCopiedToClipboard").to_owned();
    window.push_notification(
        Notification::success(message).placement(Anchor::BottomLeft),
        cx,
    );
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

struct ProbedBinaries {
    binaries: BinaryPaths,
    ytdlp_version: Option<String>,
    ffmpeg_version: Option<String>,
    ffprobe_version: Option<String>,
    js_runtime_version: Option<String>,
}

fn probe_binary_versions(binaries: BinaryPaths) -> ProbedBinaries {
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

fn log_binary_paths(logs: &LogBuffer, binaries: &BinaryPaths) {
    let runtime_path = binaries
        .js_runtime
        .as_deref()
        .and_then(|spec| spec.split_once(':'))
        .map(|(_, path)| std::path::Path::new(path));
    for (tool, path) in [
        ("yt-dlp", binaries.yt_dlp.as_deref()),
        ("ffmpeg", binaries.ffmpeg.as_deref()),
        ("JS runtime", runtime_path),
    ] {
        let message = match path {
            Some(path) => format!("{tool} path: {}", path.display()),
            None => format!("{tool} path: not resolved"),
        };
        logs.push(LogLevel::Info, "binaries", message);
    }
}

/// Tracks exclusive access to write the yt-dlp executable and the self-updater's progress.
#[derive(Debug, Default)]
struct YtDlpUpdateGateInner {
    running: bool,
    downloading: bool,
    percent: Option<f32>,
}

#[derive(Clone, Default)]
pub struct YtDlpUpdateGate {
    inner: std::sync::Arc<std::sync::Mutex<YtDlpUpdateGateInner>>,
}

pub(crate) struct YtDlpUpdatePermit(YtDlpUpdateGate);

impl YtDlpUpdateGate {
    pub fn is_running(&self) -> bool {
        self.inner.lock().map(|g| g.running).unwrap_or(false)
    }

    pub(crate) fn try_begin(&self) -> Option<YtDlpUpdatePermit> {
        let mut state = self.inner.lock().ok()?;
        if state.running {
            return None;
        }
        state.running = true;
        Some(YtDlpUpdatePermit(self.clone()))
    }

    pub fn snapshot(&self) -> (bool, Option<f32>) {
        self.inner
            .lock()
            .map(|g| (g.downloading, g.percent))
            .unwrap_or((false, None))
    }
}

impl YtDlpUpdatePermit {
    pub(crate) fn report(&self, event: YtDlpUpdateEvent) {
        if let Ok(mut state) = self.0.inner.lock() {
            match event {
                YtDlpUpdateEvent::Started => state.downloading = true,
                YtDlpUpdateEvent::Percent(percent) => {
                    state.percent = Some(percent.clamp(0.0, 100.0));
                }
            }
        }
    }

    pub(crate) fn finish(self, cx: &mut gpui_kit::Context<AppState>) {
        drop(self);
        cx.emit(AppStateEvent::YtDlpUpdateFinished);
        cx.notify();
    }
}

impl Drop for YtDlpUpdatePermit {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.inner.lock() {
            *state = YtDlpUpdateGateInner::default();
        }
    }
}

/// Waits for exclusive access to the yt-dlp executable to be released.
pub async fn wait_for_ytdlp_update(state: &Entity<AppState>, cx: &gpui_kit::AsyncApp) {
    while state.read_with(cx, |st, _| st.ytdlp_update.is_running()) {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(200))
            .await;
    }
}

pub enum AppStateEvent {
    SyncTray,
    SyncHotkey,
    SetHotkeyPaused(bool),
    InstallAppUpdate,
    ShowAppUpdate,
    YtDlpSourceChanged,
    YtDlpUpdateFinished,
}

impl EventEmitter<AppStateEvent> for AppState {}

pub struct AppState {
    pub feeds: crate::subscriptions::Feeds,
    pub config: AppConfig,
    pub binaries: BinaryPaths,
    pub translations: Translations,
    pub logs: LogBuffer,
    pub ytdlp_version: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_version: Option<String>,
    pub js_runtime_version: Option<String>,
    pub probing_binaries: bool,
    binary_probe_epoch: u64,
    pub history: DownloadHistory,
    history_loaded: bool,
    pending_history: Vec<HistoryItem>,
    pub proxy_policy: ProxyPolicy,
    pub ytdlp_download_progress: Option<f32>,
    pub ytdlp_update: YtDlpUpdateGate,
    pub ytdlp_download_error: Option<String>,
    pub app_update: crate::updater::Status,
    pub app_update_epoch: u64,
    session_download_dir: Option<PathBuf>,
    persist: bool,
}

impl AppState {
    pub(crate) fn missing_ytdlp_source_error(&self) -> Option<String> {
        if self.binaries.yt_dlp.is_some() {
            return None;
        }
        if std::env::var_os("YTDOWNLOADER_YTDLP_PATH").is_some() {
            return Some(MISSING_YTDLP_OVERRIDE.into());
        }
        if self.config.normalized_ytdlp_source() == "custom" {
            let path = self.config.ytdlp_custom_path.trim();
            let hint = if path.is_empty() { "yt-dlp" } else { path };
            return Some(format!(
                "{}: {hint}",
                self.translations.t_or("notFound", "Not found")
            ));
        }
        None
    }

    /// Loads settings and paths needed by the first window. Version probes and history run off-thread.
    pub fn load() -> Self {
        let config = AppConfig::load();
        let binaries = BinaryPaths::resolve_for_config(
            &config.ytdlp_source,
            &config.ytdlp_custom_path,
            &config.ffmpeg_source,
        );
        let translations = Translations::load(&config.locale);
        let logs = LogBuffer::new();
        let history = DownloadHistory::empty();
        let proxy_policy = config.proxy_policy();
        crate::http_img::set_proxy_policy(proxy_policy.clone());

        logs.push(
            LogLevel::Info,
            "app",
            format!(
                "Initialized {} v{} (OS: {} ({}), locale: {}, proxy mode: {})",
                crate::APP_DISPLAY_NAME,
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                translations.locale,
                config.proxy_mode,
            ),
        );
        log_binary_paths(&logs, &binaries);

        Self {
            feeds: Default::default(),
            config,
            binaries,
            translations,
            logs,
            ytdlp_version: None,
            ffmpeg_version: None,
            ffprobe_version: None,
            js_runtime_version: None,
            probing_binaries: false,
            binary_probe_epoch: 0,
            history,
            history_loaded: false,
            pending_history: Vec::new(),
            proxy_policy,
            ytdlp_download_progress: None,
            ytdlp_update: YtDlpUpdateGate::default(),
            ytdlp_download_error: None,
            app_update: Default::default(),
            app_update_epoch: 0,
            session_download_dir: None,
            persist: true,
        }
    }

    pub fn apply_loaded_history(&mut self, history: DownloadHistory) {
        if !self.history_loaded {
            self.history = history;
            self.history_loaded = true;
            if let Some(err) = self.history.load_error() {
                self.logs.push(LogLevel::Error, "history", err);
            } else if let Err(err) = self.history.enable_background_saves(self.logs.clone()) {
                self.logs.push(
                    LogLevel::Warn,
                    "history",
                    format!("Using synchronous history saves: {err}"),
                );
            }
            self.replay_pending_history();
        }
    }

    fn replay_pending_history(&mut self) {
        for item in std::mem::take(&mut self.pending_history) {
            self.record_history(item);
        }
    }

    pub fn flush_history(&mut self) {
        // An immediate quit may precede the startup load callback. In that case
        // merge any early completions before shutdown rather than losing them.
        if !self.history_loaded && !self.pending_history.is_empty() {
            self.history.reload();
            self.history_loaded = true;
            self.replay_pending_history();
        }
        if let Err(err) = self.history.flush() {
            self.logs.push(
                LogLevel::Error,
                "history",
                format!("Failed to flush download history: {err}"),
            );
        }
    }

    #[cfg(test)]
    pub fn new_for_test() -> Self {
        Self {
            feeds: Default::default(),
            config: AppConfig::default(),
            binaries: BinaryPaths::default(),
            translations: Translations::load("en"),
            logs: LogBuffer::new(),
            ytdlp_version: None,
            ffmpeg_version: None,
            ffprobe_version: None,
            js_runtime_version: None,
            probing_binaries: false,
            binary_probe_epoch: 0,
            history: DownloadHistory::load_from(
                std::env::temp_dir().join("ytdl_app_test_history_nonexistent.json"),
            ),
            history_loaded: true,
            pending_history: Vec::new(),
            proxy_policy: ProxyPolicy::Direct,
            ytdlp_download_progress: None,
            ytdlp_update: YtDlpUpdateGate::default(),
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
        if !self.history_loaded {
            self.pending_history.push(item);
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

    pub fn save(&mut self) {
        let _ = self.try_save();
    }

    pub fn try_save(&mut self) -> std::io::Result<()> {
        self.proxy_policy = self.config.proxy_policy();
        if !self.persist {
            return Ok(());
        }
        crate::http_img::set_proxy_policy(self.proxy_policy.clone());
        self.config.save().inspect_err(|err| {
            self.logs
                .push(LogLevel::Error, "config", format!("Failed to save config: {err}"));
        })
    }

    pub fn proxy_url(&self) -> Option<String> {
        self.proxy_policy.url().map(str::to_owned)
    }

    /// Uses the already resolved paths at startup and rediscovers them for a settings reload.
    pub fn probe_binaries_async(state: &Entity<Self>, paths: Option<BinaryPaths>, cx: &mut App) {
        let (epoch, source, path, ffmpeg_source) = state.update(cx, |st, cx| {
            st.binary_probe_epoch = st.binary_probe_epoch.wrapping_add(1);
            st.probing_binaries = true;
            cx.notify();
            (
                st.binary_probe_epoch,
                st.config.ytdlp_source.clone(),
                st.config.ytdlp_custom_path.clone(),
                st.config.ffmpeg_source.clone(),
            )
        });
        let startup = paths.is_some();
        let task = cx.background_executor().spawn(async move {
            let binaries = paths
                .unwrap_or_else(|| BinaryPaths::resolve_for_config(&source, &path, &ffmpeg_source));
            probe_binary_versions(binaries)
        });
        let state = state.clone();
        cx.spawn(async move |cx| {
            let probed = task.await;
            state.update(cx, |st, cx| {
                if st.finish_binary_probe(epoch, startup, probed) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn finish_binary_probe(
        &mut self,
        epoch: u64,
        startup: bool,
        mut probed: ProbedBinaries,
    ) -> bool {
        if self.binary_probe_epoch != epoch {
            return false;
        }
        // The automatic yt-dlp update can finish before the startup version probe.
        if startup && self.ytdlp_version.is_some() {
            probed.ytdlp_version.clone_from(&self.ytdlp_version);
        }
        self.apply_probed_binaries(probed);
        true
    }

    fn apply_probed_binaries(&mut self, probed: ProbedBinaries) {
        self.probing_binaries = false;
        if self.binaries != probed.binaries {
            log_binary_paths(&self.logs, &probed.binaries);
        }
        self.binaries = probed.binaries;
        self.ytdlp_version = probed.ytdlp_version;
        self.ffmpeg_version = probed.ffmpeg_version;
        self.ffprobe_version = probed.ffprobe_version;
        self.js_runtime_version = probed.js_runtime_version;
        let unavailable = "version unavailable";
        self.logs.push(
            LogLevel::Info,
            "binaries",
            format!(
                "Binary versions (yt-dlp: {}, ffmpeg: {}, ffprobe: {}, JS runtime: {})",
                self.ytdlp_version.as_deref().unwrap_or(unavailable),
                self.ffmpeg_version.as_deref().unwrap_or(unavailable),
                self.ffprobe_version.as_deref().unwrap_or(unavailable),
                self.js_runtime_version.as_deref().unwrap_or(unavailable),
            ),
        );
    }

    pub fn reload_binaries(&mut self) {
        self.binary_probe_epoch = self.binary_probe_epoch.wrapping_add(1);
        let binaries = BinaryPaths::resolve_for_config(
            &self.config.ytdlp_source,
            &self.config.ytdlp_custom_path,
            &self.config.ffmpeg_source,
        );
        self.apply_probed_binaries(probe_binary_versions(binaries));
    }

    pub fn set_theme(&mut self, id: &str, cx: &mut App) {
        crate::themes::transition_theme(id, cx);
        self.config.theme = id.to_owned();
        self.save();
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
    use ytdownloader_core::config::config_file_path;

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
    fn binary_path_logs_include_windows_runtime_path_and_missing_tools() {
        let logs = LogBuffer::new();
        let binaries = BinaryPaths {
            yt_dlp: Some(PathBuf::from(r"C:\Tools\yt-dlp.exe")),
            js_runtime: Some(r"node:C:\Program Files\nodejs\node.exe".into()),
            ..Default::default()
        };
        log_binary_paths(&logs, &binaries);
        let entries = logs.snapshot();
        assert_eq!(entries[0].message, r"yt-dlp path: C:\Tools\yt-dlp.exe");
        assert_eq!(entries[1].message, "ffmpeg path: not resolved");
        assert_eq!(entries[2].message, r"JS runtime path: C:\Program Files\nodejs\node.exe");
    }

    #[test]
    fn recording_before_startup_history_load_preserves_existing_downloads() {
        let dir = tempfile::tempdir().expect("create temporary history directory");
        let path = dir.path().join("download_history.json");
        let mut st = AppState::new_for_test();
        st.persist = true;
        st.history = DownloadHistory::load_from(&path);
        st.history_loaded = false;

        let mut loaded = DownloadHistory::load_from(&path);
        loaded
            .add_download(HistoryItem {
                id: "old".into(),
                ..Default::default()
            })
            .expect("seed saved history");
        st.record_history(HistoryItem {
            id: "new".into(),
            ..Default::default()
        });
        st.apply_loaded_history(loaded);
        st.flush_history();

        let saved = DownloadHistory::load_from(&path);
        assert_eq!(st.history.items(), saved.items());
        let ids: Vec<_> = saved.items().iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["new", "old"]);
    }

    #[test]
    fn quitting_before_the_history_load_callback_keeps_early_completions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("download_history.json");
        let mut st = AppState::new_for_test();
        st.persist = true;
        st.history = DownloadHistory::load_from(&path);
        st.history_loaded = false;
        std::fs::write(&path, r#"[{"id":"old"}]"#).unwrap();

        for id in ["first", "second"] {
            st.record_history(HistoryItem {
                id: id.into(),
                ..Default::default()
            });
        }
        st.flush_history();
        let saved = DownloadHistory::load_from(&path);
        let ids: Vec<_> = saved.items().iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["second", "first", "old"]);
    }

    #[test]
    fn older_binary_probe_cannot_replace_newer_paths_or_updated_version() {
        let mut st = AppState::new_for_test();
        st.binary_probe_epoch = 2;
        st.binaries.yt_dlp = Some(PathBuf::from("current-yt-dlp"));
        st.ytdlp_version = Some("new".into());
        let startup_result = |binaries| ProbedBinaries {
            binaries,
            ytdlp_version: Some("old".into()),
            ffmpeg_version: None,
            ffprobe_version: None,
            js_runtime_version: None,
        };

        assert!(!st.finish_binary_probe(1, true, startup_result(BinaryPaths::default())));
        assert!(st.binaries.yt_dlp.is_some());
        assert!(st.finish_binary_probe(2, true, startup_result(st.binaries.clone())));
        assert_eq!(st.ytdlp_version.as_deref(), Some("new"));
    }

    #[test]
    fn ytdlp_update_gate_lifecycle() {
        let gate = YtDlpUpdateGate::default();
        assert!(!gate.is_running());
        let permit = gate.try_begin().expect("update slot");
        assert!(gate.is_running());
        assert!(gate.clone().try_begin().is_none());
        assert_eq!(gate.snapshot(), (false, None));
        permit.report(YtDlpUpdateEvent::Started);
        permit.report(YtDlpUpdateEvent::Percent(37.5));
        assert_eq!(gate.snapshot(), (true, Some(37.5)));
        drop(permit);
        assert!(!gate.is_running());
        assert_eq!(gate.snapshot(), (false, None));
        assert!(gate.try_begin().is_some());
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
