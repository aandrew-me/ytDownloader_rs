//! Application configuration and preferences persisted to `ytdownloader.json`.

use std::env;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::binaries::default_download_dir;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieBlock {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedProxyUrl {
    pub protocol: String,
    pub host: String,
    pub port: String,
    pub username: String,
    pub password: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxyPolicy {
    Direct,
    System(Option<String>),
    Custom(String),
    Unconfigured,
}

impl ProxyPolicy {
    pub fn url(&self) -> Option<&str> {
        match self {
            Self::System(Some(url)) | Self::Custom(url) => Some(url),
            Self::Direct | Self::System(None) | Self::Unconfigured => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default = "default_download_path_str")]
    pub download_path: String,
    #[serde(default = "default_video_quality")]
    pub preferred_video_quality: u32,
    #[serde(default = "default_video_codec")]
    pub preferred_video_codec: String,
    #[serde(default = "default_audio_format")]
    pub preferred_audio_format: String,
    #[serde(default = "default_true")]
    pub show_more_formats: bool,
    #[serde(default = "default_true")]
    pub embed_thumbnail: bool,
    #[serde(default = "default_max_downloads")]
    pub max_active_downloads: usize,
    #[serde(default = "default_concurrent_fragments")]
    pub concurrent_fragments: u32,
    #[serde(default)]
    pub custom_yt_dlp_args: String,
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String,
    #[serde(default = "default_proxy_type")]
    pub proxy_type: String,
    #[serde(default)]
    pub proxy: String,
    #[serde(default = "default_cookie_source")]
    pub cookie_source: String,
    #[serde(default = "default_browser")]
    pub browser: String,
    #[serde(default)]
    pub netscape_cookies: String,
    #[serde(default)]
    pub netscape_cookie_blocks: Vec<CookieBlock>,
    #[serde(default = "default_ytdlp_source")]
    pub ytdlp_source: String,
    #[serde(default = "default_ytdlp_channel")]
    pub ytdlp_channel: String,
    #[serde(default)]
    pub ytdlp_path: String,
    #[serde(default)]
    pub ytdlp_custom_path: String,
    #[serde(default = "default_ffmpeg_source")]
    pub ffmpeg_source: String,
    #[serde(default = "default_locale")]
    pub locale: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_to_left: Option<bool>,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_zoom_level", deserialize_with = "deserialize_zoom_level")]
    pub zoom_level: String,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(
        default,
        deserialize_with = "recent_searches",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub recent_youtube_searches: Vec<String>,
    #[serde(default)]
    pub auto_download_on_paste: bool,
    #[serde(default)]
    pub close_to_tray: bool,
    #[serde(default = "default_true")]
    pub auto_scroll_downloads: bool,
    #[serde(default)]
    pub global_hotkey_enabled: bool,
    #[serde(default = "default_hotkey_accelerator")]
    pub global_hotkey_accelerator: String,
    #[serde(default = "default_true")]
    pub auto_update: bool,
    #[serde(default = "default_update_channel")]
    pub update_channel: String,
    #[serde(default = "default_foldername_format")]
    pub foldername_format: String,
    #[serde(default = "default_filename_format")]
    pub filename_format: String,
    #[serde(default = "default_media_filename_format")]
    pub filename_template_video: String,
    #[serde(default = "default_media_filename_format")]
    pub filename_template_audio: String,
    #[serde(default = "default_window_mode")]
    pub default_window: String,
    /// Preserves unknown fields (such as Electron `bounds` / `isMaximized`).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

// Electron localStorage can supply a serialized array instead of a JSON array.
fn recent_searches<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let mut value = Value::deserialize(deserializer)?;
    if let Some(raw) = value.as_str() {
        value = serde_json::from_str(raw).unwrap_or_default();
    }
    Ok(value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|q| !q.trim().is_empty())
        .take(8)
        .map(str::to_owned)
        .collect())
}

fn default_download_path_str() -> String {
    default_download_dir().to_string_lossy().into_owned()
}
fn default_video_quality() -> u32 {
    1080
}
fn default_video_codec() -> String {
    "avc1".to_string()
}
fn default_audio_format() -> String {
    "m4a".to_string()
}
fn default_true() -> bool {
    true
}
fn default_max_downloads() -> usize {
    5
}
fn default_concurrent_fragments() -> u32 {
    1
}
fn default_proxy_mode() -> String {
    "none".to_string()
}
fn default_proxy_type() -> String {
    "socks5".to_string()
}
fn default_cookie_source() -> String {
    "none".to_string()
}
fn default_browser() -> String {
    "chrome".to_string()
}
fn default_ytdlp_source() -> String {
    // macOS defaults to the Homebrew/system binary; FreeBSD to the system package.
    if cfg!(target_os = "macos") || cfg!(target_os = "freebsd") {
        "system".to_string()
    } else {
        "bundled".to_string()
    }
}
fn default_ytdlp_channel() -> String {
    "nightly".to_string()
}
fn default_ffmpeg_source() -> String {
    "bundled".to_string()
}
fn default_locale() -> String {
    "en".to_string()
}
fn default_theme() -> String {
    "frappe".to_string()
}
fn default_zoom_level() -> String {
    "1".to_string()
}
pub fn default_hotkey_accelerator() -> String {
    if cfg!(target_os = "macos") {
        "Cmd+Shift+D".to_string()
    } else {
        "Ctrl+Shift+D".to_string()
    }
}
fn default_update_channel() -> String {
    "stable".to_string()
}
fn default_window_mode() -> String {
    "video".to_string()
}
fn deserialize_zoom_level<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => default_zoom_level(),
    })
}
fn default_foldername_format() -> String {
    "%(playlist_title)s".to_string()
}
fn default_filename_format() -> String {
    "%(playlist_index)s.%(title)s.%(ext)s".to_string()
}
fn default_media_filename_format() -> String {
    "%(title)s.%(ext)s".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            download_path: default_download_path_str(),
            preferred_video_quality: default_video_quality(),
            preferred_video_codec: default_video_codec(),
            preferred_audio_format: default_audio_format(),
            show_more_formats: true,
            embed_thumbnail: true,
            max_active_downloads: default_max_downloads(),
            concurrent_fragments: default_concurrent_fragments(),
            custom_yt_dlp_args: String::new(),
            proxy_mode: default_proxy_mode(),
            proxy_type: default_proxy_type(),
            proxy: String::new(),
            cookie_source: default_cookie_source(),
            browser: default_browser(),
            netscape_cookies: String::new(),
            netscape_cookie_blocks: Vec::new(),
            ytdlp_source: default_ytdlp_source(),
            ytdlp_channel: default_ytdlp_channel(),
            ytdlp_path: String::new(),
            ytdlp_custom_path: String::new(),
            ffmpeg_source: default_ffmpeg_source(),
            locale: default_locale(),
            right_to_left: None,
            theme: default_theme(),
            zoom_level: default_zoom_level(),
            sidebar_collapsed: false,
            recent_youtube_searches: Vec::new(),
            auto_download_on_paste: false,
            close_to_tray: false,
            auto_scroll_downloads: true,
            global_hotkey_enabled: false,
            global_hotkey_accelerator: default_hotkey_accelerator(),
            auto_update: true,
            update_channel: default_update_channel(),
            foldername_format: default_foldername_format(),
            filename_format: default_filename_format(),
            filename_template_video: default_media_filename_format(),
            filename_template_audio: default_media_filename_format(),
            default_window: default_window_mode(),
            extra: Map::new(),
        }
    }
}

/// Returns this app's own data directory in the OS config location
/// (`%APPDATA%/ytdownloader-rs` on Windows, `~/Library/Application Support/ytdownloader-rs`
/// on macOS, `$XDG_CONFIG_HOME/ytdownloader-rs` on Linux).
pub fn user_data_dir() -> PathBuf {
    #[cfg(windows)]
    let base = env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(crate::binaries::home_dir)
        .unwrap_or_else(env::temp_dir);

    #[cfg(target_os = "macos")]
    let base = crate::binaries::home_dir()
        .map(|h| h.join("Library").join("Application Support"))
        .unwrap_or_else(env::temp_dir);

    #[cfg(all(not(windows), not(target_os = "macos")))]
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| crate::binaries::home_dir().map(|h| h.join(".config")))
        .unwrap_or_else(env::temp_dir);

    base.join("ytdownloader-rs")
}

pub fn config_file_path() -> PathBuf {
    user_data_dir().join("ytdownloader.json")
}

/// A prepared cookie selection owns any temporary input jar until every
/// clone (preview, queued download and worker) has released it.
#[derive(Clone, Default)]
pub struct PreparedCookieArgs {
    args: Vec<String>,
    _file: Option<std::sync::Arc<tempfile::NamedTempFile>>,
}

impl std::ops::Deref for PreparedCookieArgs {
    type Target = [String];

    fn deref(&self) -> &[String] {
        &self.args
    }
}

impl std::fmt::Debug for PreparedCookieArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PreparedCookieArgs([private])")
    }
}

impl PreparedCookieArgs {
    pub fn ignore_config(mut self) -> Self {
        self.args.insert(0, "--ignore-config".into());
        self
    }
}

impl PreparedCookieArgs {
    /// A worker-local temporary input for the app's consented embedded session.
    /// The caller retains the guard only while its subprocess is active.
    pub fn embedded_in(directory: &Path, rows: &[u8]) -> io::Result<Self> {
        ensure_private_cookie_directory(directory)?;
        let mut file = tempfile::Builder::new()
            .prefix(EMBEDDED_COOKIE_INPUT_PREFIX)
            .rand_bytes(COOKIE_INPUT_RANDOM)
            .tempfile_in(directory)?;
        io::Write::write_all(&mut file, rows)?;
        file.as_file().sync_all()?;
        let args = vec![
            "--ignore-config".into(),
            "--cookies".into(),
            file.path().to_string_lossy().into_owned(),
        ];
        Ok(Self {
            args,
            _file: Some(std::sync::Arc::new(file)),
        })
    }
}

const EMBEDDED_COOKIE_INPUT_PREFIX: &str = "embedded-";
const COOKIE_INPUT_PREFIX: &str = "imported-";
const COOKIE_INPUT_RANDOM: usize = 24;

/// Shared location for short-lived downloader inputs, separate from the
/// compatible cookies.txt mirror. Only the single-instance owner cleans it.
pub fn cookie_input_directory() -> PathBuf {
    user_data_dir().join("cookie-inputs")
}

pub fn ensure_private_cookie_directory(path: &Path) -> io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    match builder.create(path) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.file_type().is_dir() {
        return Err(io::Error::other("Cookie input directory is not a real directory"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::other("Cookie input directory is not private"));
        }
    }
    Ok(())
}

pub fn cleanup_abandoned_cookie_inputs() -> io::Result<()> {
    cleanup_cookie_inputs_at(&cookie_input_directory())
}

fn cleanup_cookie_inputs_at(path: &Path) -> io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    ensure_private_cookie_directory(path)?;
    for item in std::fs::read_dir(path)? {
        let item = item?;
        let name = item.file_name();
        let name = name.to_string_lossy();
        let own = name.strip_prefix(COOKIE_INPUT_PREFIX)
            .or_else(|| name.strip_prefix(EMBEDDED_COOKIE_INPUT_PREFIX))
            .is_some_and(|suffix| {
            suffix.len() == COOKIE_INPUT_RANDOM
                && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
        });
        if own && item.file_type()?.is_file() {
            std::fs::remove_file(item.path())?;
        }
    }
    Ok(())
}

/// Safe message for all cookie-file preparation failures. Do not copy raw
/// filesystem errors (which may reveal private paths) into diagnostics.
pub const COOKIE_PREPARATION_ERROR: &str = "Could not prepare the cookies selected in Preferences. Check permissions and available disk space.";

pub fn cookies_file_path() -> PathBuf {
    user_data_dir().join("cookies.txt")
}

impl AppConfig {
    pub fn load_from(path: &Path) -> Self {
        Self::load_from_with_os_locale(path, None)
    }

    pub fn load_from_with_os_locale(path: &Path, os_locale: Option<&str>) -> Self {
        let raw = std::fs::read_to_string(path).ok();
        let mut config = raw
            .as_deref()
            .and_then(|s| serde_json::from_str::<Self>(s).ok())
            .unwrap_or_default();
        // An explicit saved preference always wins. Detect the OS locale only
        // for a new config or one that predates the locale setting.
        let saved = raw
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
        let has_saved_locale = saved
            .as_ref()
            .and_then(|value| value.get("locale"))
            .is_some_and(|value| value.is_string());
        // Current configs always write ytdlpCustomPath, including when it is empty.
        let has_legacy_binary_path = saved.as_ref().is_some_and(|value| {
            value.get("ytdlpCustomPath").is_none() && value.get("ytdlpPath").is_some()
        });
        config.normalize_ytdlp_source(has_legacy_binary_path);
        if !has_saved_locale && let Some(locale) = os_locale {
            config.locale = crate::i18n::normalize_locale(locale);
        }
        config
    }

    pub fn load() -> Self {
        Self::load_from_with_os_locale(&config_file_path(), sys_locale::get_locale().as_deref())
    }

    /// Normalizes the yt-dlp source to `bundled` / `system` / `custom` (legacy channel names count as bundled).
    pub fn normalized_ytdlp_source(&self) -> &'static str {
        match self.ytdlp_source.trim().to_ascii_lowercase().as_str() {
            "system" => "system",
            "custom" => "custom",
            _ => "bundled",
        }
    }

    fn normalize_ytdlp_source(&mut self, has_legacy_binary_path: bool) {
        let raw = self.ytdlp_source.trim().to_ascii_lowercase();
        if matches!(raw.as_str(), "nightly" | "stable" | "master") {
            if self.ytdlp_channel.trim() == "nightly" {
                self.ytdlp_channel = raw.clone();
            }
            self.ytdlp_source = "bundled".to_string();
        } else {
            self.ytdlp_source = self.normalized_ytdlp_source().to_string();
        }
        // Older Rust builds stored a browse-picked binary in ytdlp_path; move it to the custom source.
        let stored = self.ytdlp_path.trim().to_string();
        let is_managed = Path::new(&stored)
            .components()
            .any(|c| c.as_os_str() == ".ytDownloader");
        if has_legacy_binary_path
            && self.ytdlp_source == "bundled"
            && self.ytdlp_custom_path.trim().is_empty()
            && !stored.is_empty()
            && !is_managed
        {
            self.ytdlp_custom_path = stored;
            self.ytdlp_source = "custom".to_string();
        }
    }

    pub fn zoom_factor(&self) -> f32 {
        self.zoom_level
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(1.0)
            .clamp(0.5, 2.5)
    }

    pub fn is_rtl(&self) -> bool {
        self.right_to_left
            .unwrap_or_else(|| crate::i18n::is_rtl_locale(&self.locale))
    }

    /// Initialize the JSON file for a first-run user without replacing existing settings.
    pub fn ensure_file_at(&self, path: &Path) -> io::Result<()> {
        match std::fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => return Ok(()),
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Config path is not a file",
                ));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut file, self).map_err(io::Error::other)?;
        match file.persist_noclobber(path) {
            Ok(_) => Ok(()),
            Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists && path.is_file() => Ok(()),
            Err(err) => Err(err.error),
        }
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        io::Write::write_all(&mut file, &json)?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|err| err.error)?;

        if self.cookie_source == "netscape"
            && let Some(parent) = path.parent()
        {
            let cookies_path = parent.join("cookies.txt");
            if self.netscape_cookies.trim().is_empty() {
                let _ = std::fs::remove_file(&cookies_path);
            } else {
                let _ = self.write_legacy_cookies(&cookies_path);
            }
        }
        Ok(())
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&config_file_path())
    }

    /// Keep the compatible on-disk mirror separate from job inputs.
    fn write_legacy_cookies(&self, path: &Path) -> io::Result<()> {
        let parent = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        io::Write::write_all(&mut file, self.netscape_cookies.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|err| err.error)?;
        Ok(())
    }

    /// Prepare a unique input for the selected cookies. A failed write never
    /// exposes an old path; distinct preparations cannot overwrite each other.
    pub fn cookie_args(&self) -> io::Result<PreparedCookieArgs> {
        self.cookie_args_at(&cookie_input_directory())
    }

    pub fn cookie_args_at(&self, directory: &Path) -> io::Result<PreparedCookieArgs> {
        match self.cookie_source.as_str() {
            "browser" if !self.browser.trim().is_empty() => {
                Ok(PreparedCookieArgs { args: vec!["--cookies-from-browser".into(), self.browser.trim().into()], _file: None })
            }
            "netscape" if !self.netscape_cookies.trim().is_empty() => {
                ensure_private_cookie_directory(directory)?;
                let mut file = tempfile::Builder::new()
                    .prefix(COOKIE_INPUT_PREFIX)
                    .rand_bytes(COOKIE_INPUT_RANDOM)
                    .tempfile_in(directory)?;
                io::Write::write_all(&mut file, self.netscape_cookies.as_bytes())?;
                file.as_file().sync_all()?;
                let args = vec![
                    "--cookies".into(),
                    file.path().to_string_lossy().into_owned(),
                ];
                Ok(PreparedCookieArgs {
                    args,
                    _file: Some(std::sync::Arc::new(file)),
                })
            }
            _ => Ok(PreparedCookieArgs::default()),
        }
    }

    pub fn proxy_policy(&self) -> ProxyPolicy {
        match self.proxy_mode.as_str() {
            "none" => ProxyPolicy::Direct,
            "system" => ProxyPolicy::System(detect_system_proxy()),
            "custom" | "socks5" | "socks5h" | "http" | "https" => normalize_proxy_url(&self.proxy)
                .map_or(ProxyPolicy::Unconfigured, ProxyPolicy::Custom),
            _ => ProxyPolicy::Unconfigured,
        }
    }

    /// Returns the configured or detected proxy URL when available.
    pub fn effective_proxy(&self) -> Option<String> {
        match self.proxy_policy() {
            ProxyPolicy::Custom(url) => Some(url),
            ProxyPolicy::System(url) => url,
            ProxyPolicy::Direct | ProxyPolicy::Unconfigured => None,
        }
    }

    /// Reads saved window bounds `(x, y, width, height)` from Electron-compatible `bounds`.
    pub fn saved_window_bounds(&self) -> Option<(f32, f32, f32, f32)> {
        let obj = self.extra.get("bounds")?.as_object()?;
        let x = obj.get("x")?.as_f64()? as f32;
        let y = obj.get("y")?.as_f64()? as f32;
        let width = (obj.get("width")?.as_f64()? as f32).max(680.0);
        let height = (obj.get("height")?.as_f64()? as f32).max(500.0);
        Some((x, y, width, height))
    }

    /// Stores window bounds `(x, y, width, height)` in Electron-compatible `bounds`.
    pub fn set_window_bounds(&mut self, x: f32, y: f32, width: f32, height: f32) {
        let mut obj = Map::new();
        obj.insert("x".into(), Value::from(x.round() as i64));
        obj.insert("y".into(), Value::from(y.round() as i64));
        obj.insert("width".into(), Value::from(width.round().max(680.0) as i64));
        obj.insert("height".into(), Value::from(height.round().max(500.0) as i64));
        self.extra.insert("bounds".into(), Value::Object(obj));
    }

    /// Reads whether the window was maximized from Electron-compatible `isMaximized`.
    pub fn is_window_maximized(&self) -> bool {
        self.extra
            .get("isMaximized")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Stores whether the window is maximized in Electron-compatible `isMaximized`.
    pub fn set_window_maximized(&mut self, maximized: bool) {
        self.extra
            .insert("isMaximized".into(), Value::Bool(maximized));
    }
}

/// Acquires an OS-level advisory lock on `path` and returns the open file guard while running.
pub fn acquire_single_instance_lock_at(path: &Path) -> std::io::Result<Option<std::fs::File>> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

/// Acquires the app-wide single-instance lock under `user_data_dir()`.
pub fn acquire_single_instance_lock() -> std::io::Result<Option<std::fs::File>> {
    acquire_single_instance_lock_at(&user_data_dir().join(".ytdownloader.lock"))
}

/// Normalizes a raw proxy address by adding `http://` when no scheme is specified.
pub fn normalize_proxy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        Some(trimmed.to_string())
    } else {
        Some(format!("http://{trimmed}"))
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode_userinfo(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Parses a proxy URL (`protocol://[user[:pass]@]host[:port]`) into structured fields.
pub fn parse_proxy_url(raw: &str) -> ParsedProxyUrl {
    let mut s = raw.trim();
    if s.is_empty() {
        return ParsedProxyUrl {
            protocol: "socks5".into(),
            host: String::new(),
            port: String::new(),
            username: String::new(),
            password: String::new(),
        };
    }

    let mut protocol = "http";
    for proto in ["socks5h", "socks5", "https", "http"] {
        let prefix = format!("{proto}://");
        if let Some(rest) = s.strip_prefix(&prefix) {
            protocol = proto;
            s = rest;
            break;
        }
    }

    let mut username = String::new();
    let mut password = String::new();
    if let Some((auth, rest)) = s.split_once('@') {
        s = rest;
        if let Some((u, p)) = auth.split_once(':') {
            username = percent_decode(u);
            password = percent_decode(p);
        } else {
            username = percent_decode(auth);
        }
    }

    let s = s.split('/').next().unwrap_or(s);
    let (host, port) = if let Some(rest) = s.strip_prefix('[') {
        // IPv6 `[::1]:8080`
        if let Some((h, after)) = rest.split_once(']') {
            let p = after.strip_prefix(':').unwrap_or("");
            (format!("[{h}]"), p.to_string())
        } else {
            (s.to_string(), String::new())
        }
    } else if let Some((h, p)) = s.rsplit_once(':') {
        (h.to_string(), p.to_string())
    } else {
        (s.to_string(), String::new())
    };

    ParsedProxyUrl {
        protocol: protocol.to_string(),
        host,
        port,
        username,
        password,
    }
}

/// Builds a proxy URL from structured fields; returns empty string when `host` is blank.
pub fn build_proxy_url(parsed: &ParsedProxyUrl) -> String {
    let host = parsed.host.trim();
    if host.is_empty() {
        return String::new();
    }
    let proto = if parsed.protocol.trim().is_empty() {
        "http"
    } else {
        parsed.protocol.trim()
    };
    let user = parsed.username.trim();
    let pass = parsed.password.trim();
    let auth = match (user.is_empty(), pass.is_empty()) {
        (false, false) => format!(
            "{}:{}@",
            percent_encode_userinfo(user),
            percent_encode_userinfo(pass)
        ),
        (false, true) => format!("{}@", percent_encode_userinfo(user)),
        _ => String::new(),
    };
    let port = parsed.port.trim();
    let port_part = if port.is_empty() {
        String::new()
    } else {
        format!(":{port}")
    };
    format!("{proto}://{auth}{host}{port_part}")
}

/// Extracts unique cookie domains from a Netscape cookies block.
pub fn extract_domains_from_netscape(text: &str) -> Vec<String> {
    let mut domains = Vec::new();
    for raw_line in text.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#HttpOnly_") {
            line = rest;
        } else if line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 7 {
            let domain = parts[0].trim().trim_start_matches('.');
            if !domain.is_empty() && !domains.iter().any(|d| d == domain) {
                domains.push(domain.to_string());
            }
        }
    }
    domains
}

/// Detects an active OS or environment proxy (`HTTPS_PROXY`/`HTTP_PROXY`/`ALL_PROXY`, plus Windows WinINET registry).
pub fn detect_system_proxy() -> Option<String> {
    for var in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(val) = env::var(var)
            && let Some(normalized) = normalize_proxy_url(&val)
        {
            return Some(normalized);
        }
    }

    #[cfg(windows)]
    {
        if let Some(p) = detect_windows_registry_proxy() {
            return Some(p);
        }
    }

    None
}

#[cfg(windows)]
fn detect_windows_registry_proxy() -> Option<String> {
    let settings = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    if settings.get_u32("ProxyEnable").ok()? == 0 {
        return None;
    }
    parse_windows_proxy_server(&settings.get_string("ProxyServer").ok()?)
}

#[cfg(any(windows, test))]
fn parse_windows_proxy_server(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.contains('=') {
        return normalize_proxy_url(trimmed);
    }

    let mut https_ep: Option<&str> = None;
    let mut http_ep: Option<&str> = None;
    let mut socks_ep: Option<&str> = None;

    for part in trimmed.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match key.as_str() {
            "https" => https_ep = Some(val),
            "http" => http_ep = Some(val),
            "socks" | "socks5" => socks_ep = Some(val),
            _ => {}
        }
    }

    if let Some(ep) = https_ep.or(http_ep) {
        return normalize_proxy_url(ep);
    }
    if let Some(ep) = socks_ep {
        return if ep.contains("://") {
            Some(ep.to_string())
        } else {
            Some(format!("socks5://{ep}"))
        };
    }
    None
}

#[cfg(test)]
mod tests {

    #[test]
    fn selected_cookie_snapshots_do_not_share_or_reuse_stale_files() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join("cookies.txt");
        std::fs::write(&stale, "old synthetic cookie").unwrap();
        let mut permissions = std::fs::metadata(&stale).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&stale, permissions).unwrap();
        let cfg = AppConfig {
            cookie_source: "netscape".into(),
            netscape_cookies: "first synthetic cookie".into(),
            ..Default::default()
        };
        let inputs = dir.path().join("cookie-inputs");
        let first = cfg.cookie_args_at(&inputs).unwrap();
        let mut second_cfg = cfg.clone();
        second_cfg.netscape_cookies = "second synthetic cookie".into();
        let second = second_cfg.cookie_args_at(&inputs).unwrap();
        let path_a = PathBuf::from(&first[1]);
        let path_b = PathBuf::from(&second[1]);
        assert_ne!(path_a, path_b);
        assert_ne!(path_a, stale);
        assert_eq!(
            std::fs::read_to_string(&path_a).unwrap(),
            cfg.netscape_cookies
        );
        assert_eq!(
            std::fs::read_to_string(&path_b).unwrap(),
            second_cfg.netscape_cookies
        );
        assert_eq!(
            std::fs::read_to_string(&stale).unwrap(),
            "old synthetic cookie"
        );
        #[cfg(windows)]
        {
            let mut permissions = std::fs::metadata(&stale).unwrap().permissions();
            permissions.set_readonly(false);
            std::fs::set_permissions(&stale, permissions).unwrap();
        }
        let retained = first.clone();
        drop(first);
        assert!(path_a.exists(), "worker/queue clone must keep its file");
        drop(retained);
        drop(second);
        assert!(
            !path_a.exists() && !path_b.exists(),
            "both files removed when last owner exits"
        );
    }

    #[test]
    fn cleanup_removes_only_our_abandoned_cookie_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = dir.path().join("cookie-inputs");
        ensure_private_cookie_directory(&inputs).unwrap();
        let abandoned = inputs.join(format!("{COOKIE_INPUT_PREFIX}{}", "a".repeat(COOKIE_INPUT_RANDOM)));
        let unrelated = inputs.join("unrelated.txt");
        std::fs::write(&abandoned, "synthetic").unwrap();
        let embedded = inputs.join(format!("{EMBEDDED_COOKIE_INPUT_PREFIX}{}", "d".repeat(COOKIE_INPUT_RANDOM)));
        std::fs::write(&embedded, "synthetic").unwrap();
        std::fs::write(&unrelated, "unrelated").unwrap();
        let named_dir = inputs.join(format!("{COOKIE_INPUT_PREFIX}{}", "b".repeat(COOKIE_INPUT_RANDOM)));
        std::fs::create_dir(&named_dir).unwrap();
        #[cfg(unix)]
        let symlink = {
            use std::os::unix::fs::symlink;
            let name = inputs.join(format!("{COOKIE_INPUT_PREFIX}{}", "c".repeat(COOKIE_INPUT_RANDOM)));
            symlink(&unrelated, &name).unwrap();
            name
        };
        cleanup_cookie_inputs_at(&inputs).unwrap();
        assert!(!abandoned.exists() && !embedded.exists());
        assert_eq!(std::fs::read_to_string(unrelated).unwrap(), "unrelated");
        assert!(named_dir.is_dir());
        #[cfg(unix)]
        assert!(symlink.symlink_metadata().unwrap().file_type().is_symlink());
    }

    #[test]
    fn cookie_preparation_failure_never_dispatches_a_worker() {
        let dir = tempfile::tempdir().unwrap();
        let obstruction = dir.path().join("not-a-directory");
        std::fs::write(&obstruction, "synthetic obstruction").unwrap();
        let cfg = AppConfig {
            cookie_source: "netscape".into(),
            netscape_cookies: "new synthetic cookie".into(),
            ..Default::default()
        };
        let cookie_path = obstruction.join("cookies.txt");
        let dispatched = std::cell::Cell::new(false);
        let result = cfg
            .cookie_args_at(&cookie_path)
            .map(|_| dispatched.set(true));
        assert!(result.is_err());
        assert!(!dispatched.get());
        assert!(!cookie_path.exists());
        // Other configured sources must not require writing a cookie file.
        let browser = AppConfig {
            cookie_source: "browser".into(),
            browser: "fixture".into(),
            ..Default::default()
        };
        assert_eq!(
            &*browser.cookie_args_at(&cookie_path).unwrap(),
            ["--cookies-from-browser", "fixture"]
        );
        assert!(
            AppConfig::default()
                .cookie_args_at(&cookie_path)
                .unwrap()
                .is_empty()
        );
    }
    use super::*;

    #[test]
    fn saving_replaces_the_profile_without_truncating_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile.json");
        std::fs::write(&path, "{}").unwrap();
        let config = AppConfig::default();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Allow in-place writes but deny replacement while the reader is open.
            let reader = std::fs::File::options().read(true).share_mode(3).open(&path).unwrap();
            assert!(config.save_to(&path).is_err());
            assert_eq!(std::io::read_to_string(reader).unwrap(), "{}");
        }
        #[cfg(unix)]
        let reader = std::fs::File::open(&path).unwrap();
        config.save_to(&path).unwrap();
        #[cfg(unix)]
        assert_eq!(std::io::read_to_string(reader).unwrap(), "{}");
        assert_ne!(std::fs::read_to_string(path).unwrap(), "{}");
    }

    #[test]
    fn recent_searches_accept_electron_strings_and_preserve_other_settings() {
        let config: AppConfig = serde_json::from_value(serde_json::json!({
            "recentYoutubeSearches": r#"["rust", null, " ", "gpui"]"#,
            "preferredVideoQuality": 720,
            "futureFlag": true,
        }))
        .unwrap();
        assert_eq!(config.recent_youtube_searches, ["rust", "gpui"]);
        let saved = serde_json::to_value(&config).unwrap();
        assert_eq!(
            saved["recentYoutubeSearches"],
            serde_json::json!(["rust", "gpui"])
        );
        assert_eq!(saved["preferredVideoQuality"], 720);
        assert_eq!(saved["futureFlag"], true);
    }

    #[test]
    fn initializes_missing_config_without_replacing_existing_file() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("config").join("ytdownloader.json");
        let config = AppConfig {
            preferred_video_quality: 2160,
            ..AppConfig::default()
        };

        config.ensure_file_at(&path).expect("initialize config");
        let initialized = AppConfig::load_from(&path);
        assert_eq!(initialized.preferred_video_quality, 2160);
        assert!(initialized.show_more_formats);

        let existing = r#"{"preferredVideoQuality":720,"showMoreFormats":false,"unknown":true}"#;
        std::fs::write(&path, existing).expect("write existing config");
        config.ensure_file_at(&path).expect("keep existing config");
        assert!(!AppConfig::load_from(&path).show_more_formats);
        assert_eq!(
            std::fs::read_to_string(&path).expect("read existing config"),
            existing
        );
        assert_eq!(
            config.ensure_file_at(dir.path()).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn preserves_unknown_electron_fields_on_roundtrip() {
        let dir = env::temp_dir().join("ytdl_rust_cfg_test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("ytdownloader.json");
        std::fs::write(&path, r#"{"bounds":{"width":900,"height":640,"x":10,"y":20},"isMaximized":true}"#)
            .expect("write fixture");

        let mut cfg = AppConfig::load_from(&path);
        assert!(cfg.show_more_formats);
        assert!(cfg.extra.contains_key("bounds"));
        assert_eq!(cfg.saved_window_bounds(), Some((10.0, 20.0, 900.0, 640.0)));
        assert!(cfg.is_window_maximized());
        cfg.preferred_video_quality = 2160;
        cfg.default_window = "audio".to_string();
        cfg.set_window_bounds(50.0, 60.0, 1100.0, 800.0);
        cfg.set_window_maximized(false);
        cfg.save_to(&path).expect("save config");

        let reloaded = AppConfig::load_from(&path);
        assert_eq!(reloaded.saved_window_bounds(), Some((50.0, 60.0, 1100.0, 800.0)));
        assert!(!reloaded.is_window_maximized());
        assert_eq!(reloaded.preferred_video_quality, 2160);
        assert_eq!(reloaded.default_window, "audio");
        assert_eq!(AppConfig::default().default_window, "video");
        assert!(!AppConfig::default().is_window_maximized());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_single_instance_file_lock() {
        let dir = env::temp_dir().join("ytdl_rust_lock_test");
        let lock_path = dir.join(".ytdownloader.lock");
        let guard = acquire_single_instance_lock_at(&lock_path)
            .expect("open lock file")
            .expect("first lock should succeed");
        assert!(
            acquire_single_instance_lock_at(&lock_path)
                .expect("open lock file")
                .is_none()
        );
        drop(guard);
        assert!(
            acquire_single_instance_lock_at(&lock_path)
                .expect("open lock file")
                .is_some()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_windows_wininet_proxy_server_values() {
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        let per_proto = "http=127.0.0.1:8080;https=127.0.0.1:8443;socks=127.0.0.1:1080";
        assert_eq!(
            parse_windows_proxy_server(per_proto).as_deref(),
            Some("http://127.0.0.1:8443")
        );
        assert_eq!(
            parse_windows_proxy_server("socks=127.0.0.1:1080").as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
        assert_eq!(parse_windows_proxy_server(""), None);
    }

    #[test]
    fn resolves_custom_and_disabled_proxy_modes() {
        let custom_cfg = AppConfig {
            proxy_mode: "custom".into(),
            proxy: "127.0.0.1:7890".into(),
            ..Default::default()
        };
        assert_eq!(
            custom_cfg.effective_proxy().as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            custom_cfg.proxy_policy(),
            ProxyPolicy::Custom("http://127.0.0.1:7890".into())
        );
        let no_proxy_cfg = AppConfig {
            proxy_mode: "none".into(),
            proxy: "127.0.0.1:7890".into(),
            ..Default::default()
        };
        assert_eq!(no_proxy_cfg.effective_proxy(), None);
        assert_eq!(no_proxy_cfg.proxy_policy(), ProxyPolicy::Direct);
    }

    #[test]
    fn only_legacy_configs_migrate_the_cached_yt_dlp_path() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("ytdownloader.json");
        let mut saved = serde_json::json!({
            "ytdlpSource": "bundled",
            "ytdlpPath": "tools/yt-dlp",
        });
        std::fs::write(&path, saved.to_string()).expect("legacy config");
        let legacy = AppConfig::load_from_with_os_locale(&path, None);
        assert_eq!(legacy.ytdlp_source, "custom");
        assert_eq!(legacy.ytdlp_custom_path, "tools/yt-dlp");

        saved["ytdlpCustomPath"] = serde_json::json!("");
        std::fs::write(&path, saved.to_string()).expect("current config");
        let current = AppConfig::load_from_with_os_locale(&path, None);
        assert_eq!(current.ytdlp_source, "bundled");
        assert!(current.ytdlp_custom_path.is_empty());
    }

    #[test]
    fn detects_os_locale_when_missing_and_respects_saved_locale() {
        let dir = env::temp_dir().join("ytdl_rust_locale_test");
        let _ = std::fs::create_dir_all(&dir);
        let missing = dir.join("missing.json");

        let first_run = AppConfig::load_from_with_os_locale(&missing, Some("ar-SA"));
        assert_eq!(first_run.locale, "ar-SA");
        assert!(first_run.is_rtl());

        let legacy_path = dir.join("legacy.json");
        std::fs::write(&legacy_path, r#"{"preferredVideoQuality":720}"#).expect("write legacy");
        let legacy = AppConfig::load_from_with_os_locale(&legacy_path, Some("ru"));
        assert_eq!(legacy.locale, "ru-RU");
        assert!(!legacy.is_rtl());

        let saved_path = dir.join("saved.json");
        std::fs::write(&saved_path, r#"{"locale":"fa-IR"}"#).expect("write saved");
        let saved = AppConfig::load_from_with_os_locale(&saved_path, Some("en-US"));
        assert_eq!(saved.locale, "fa-IR");
        assert!(saved.is_rtl());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn roundtrips_proxy_url_and_extracts_netscape_domains() {
        let parsed = parse_proxy_url("socks5h://alice%40mail:p%3Ass@127.0.0.1:1080");
        assert_eq!(parsed.protocol, "socks5h");
        assert_eq!(parsed.username, "alice@mail");
        assert_eq!(parsed.password, "p:ss");
        assert_eq!(parsed.host, "127.0.0.1");
        assert_eq!(parsed.port, "1080");
        assert_eq!(
            build_proxy_url(&parsed),
            "socks5h://alice%40mail:p%3Ass@127.0.0.1:1080"
        );
        assert_eq!(
            build_proxy_url(&ParsedProxyUrl {
                protocol: "http".into(),
                host: "".into(),
                port: "8080".into(),
                username: "".into(),
                password: "".into(),
            }),
            ""
        );

        let domains = extract_domains_from_netscape(
            "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tabc\n#HttpOnly_.google.com\tTRUE\t/\tTRUE\t0\tNID\txyz\n.youtube.com\tTRUE\t/\tTRUE\t0\tHSID\t123\n",
        );
        assert_eq!(domains, vec!["youtube.com", "google.com"]);

        let def = AppConfig::default();
        assert_eq!(def.cookie_source, "none");
        assert_eq!(def.proxy_mode, "none");
    }
}
