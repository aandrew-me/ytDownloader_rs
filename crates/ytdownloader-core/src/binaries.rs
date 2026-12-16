//! Binary discovery for `yt-dlp`, `ffmpeg`, `ffprobe`, and JS runtimes (`node` / `deno`).

use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::header::USER_AGENT;

use crate::config::ProxyPolicy;
use crate::http::{self, Redirects};
use crate::subprocess::CancelHandle;

const MAX_YTDLP_DOWNLOAD_BYTES: u64 = 128 * 1024 * 1024;

/// Resolved paths to external binaries used by ytDownloader.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BinaryPaths {
    pub yt_dlp: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    /// Formatted as `"node:<path>"` or `"deno:<path>"` for `yt-dlp --js-runtime`.
    pub js_runtime: Option<String>,
}

impl BinaryPaths {
    /// Resolves available external binaries with default (`bundled`) priority.
    pub fn resolve() -> Self {
        Self::resolve_for_config("bundled", "", "bundled")
    }

    /// Resolves binaries respecting user preferences (`"bundled"` vs `"system"`).
    pub fn resolve_for_config(
        ytdlp_source: &str,
        custom_ytdlp_path: &str,
        ffmpeg_source: &str,
    ) -> Self {
        let home = home_dir();
        let app_dir = home.as_ref().map(|h| h.join(".ytDownloader"));
        let exe_dir = env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));

        let yt_dlp = resolve_yt_dlp(
            ytdlp_source,
            custom_ytdlp_path,
            app_dir.as_deref(),
            exe_dir.as_deref(),
        );
        let (ffmpeg, ffprobe) =
            resolve_ffmpeg_pair(ffmpeg_source, app_dir.as_deref(), exe_dir.as_deref());
        let js_runtime = resolve_js_runtime(home.as_deref(), app_dir.as_deref(), exe_dir.as_deref());

        Self {
            yt_dlp,
            ffmpeg,
            ffprobe,
            js_runtime,
        }
    }

    /// Directory containing `ffmpeg` (passed to `yt-dlp --ffmpeg-location`).
    pub fn ffmpeg_dir(&self) -> Option<&Path> {
        self.ffmpeg.as_deref().and_then(Path::parent)
    }
}

/// Queries `yt-dlp --version`.
pub fn ytdlp_version(path: &Path) -> Option<String> {
    let mut cmd = std::process::Command::new(path);
    cmd.arg("--version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// Whether `text` has a yt-dlp date version: four digits, dash, two digits, dash, two digits.
pub fn is_valid_ytdlp_version(text: &str) -> bool {
    let bytes = text.trim().as_bytes();
    bytes.len() >= 10
        && bytes[0..4].iter().all(|b| b.is_ascii_digit())
        && matches!(bytes[4], b'-' | b'.')
        && bytes[5..7].iter().all(|b| b.is_ascii_digit())
        && matches!(bytes[7], b'-' | b'.')
        && bytes[8..10].iter().all(|b| b.is_ascii_digit())
}

/// Queries `yt-dlp --version` and only accepts a date-shaped version (used for custom binaries).
pub fn validated_ytdlp_version(path: &Path) -> Option<String> {
    let version = ytdlp_version(path)?;
    is_valid_ytdlp_version(&version).then_some(version.trim().to_string())
}

fn run_version_first_line(path: &Path, arg: &str) -> Option<String> {
    let mut cmd = std::process::Command::new(path);
    cmd.arg(arg)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
}

/// Queries `ffmpeg -version` and returns the parsed version token.
pub fn ffmpeg_version(path: &Path) -> Option<String> {
    let line = run_version_first_line(path, "-version")?;
    line.strip_prefix("ffmpeg version ")
        .and_then(|rest| rest.split_whitespace().next())
        .map(str::to_string)
        .or(Some(line))
}

/// Queries `ffprobe -version` and returns the parsed version token.
pub fn ffprobe_version(path: &Path) -> Option<String> {
    let line = run_version_first_line(path, "-version")?;
    line.strip_prefix("ffprobe version ")
        .and_then(|rest| rest.split_whitespace().next())
        .map(str::to_string)
        .or(Some(line))
}

/// Queries `<node|deno>` version from `BinaryPaths.js_runtime` (`"node:<path>"` or `"deno:<path>"`).
pub fn js_runtime_version(spec: &str) -> Option<String> {
    let (kind, raw_path) = spec.split_once(':')?;
    let path = Path::new(raw_path);
    if kind.eq_ignore_ascii_case("deno") {
        let line = run_version_first_line(path, "--version")?;
        Some(line.strip_prefix("deno ").unwrap_or(&line).to_string())
    } else {
        run_version_first_line(path, "-v")
    }
}

/// Runs `yt-dlp -U` to self-update the configured `yt-dlp` binary.
pub fn update_ytdlp(binaries: &BinaryPaths) -> Result<String, String> {
    let Some(path) = binaries.yt_dlp.as_deref() else {
        return Err("yt-dlp binary not found.".to_string());
    };
    let mut cmd = std::process::Command::new(path);
    cmd.arg("-U").stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run yt-dlp -U: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let combined = match (stdout.is_empty(), stderr.is_empty()) {
        (false, false) => format!("{stdout}\n{stderr}"),
        (false, true) => stdout,
        (true, false) => stderr,
        (true, true) => format!("yt-dlp exited with {}", out.status),
    };
    if out.status.success() {
        Ok(combined)
    } else {
        Err(combined)
    }
}

/// Whether `path` is the app-managed binary under `~/.ytDownloader`.
pub fn is_managed_ytdlp_path(path: &Path) -> bool {
    let Some(home) = home_dir() else { return false };
    let managed_dir = home.join(".ytDownloader");
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    path.starts_with(&managed_dir) && matches!(name, "ytdlp" | "ytdlp.exe" | "yt-dlp" | "yt-dlp.exe")
}

/// Whether `path` resolved from the bundled source should self-update on the configured channel.
pub fn ytdlp_is_managed(path: &Path, source: &str, env_override: bool) -> bool {
    !env_override
        && !matches!(source.trim().to_ascii_lowercase().as_str(), "system" | "custom")
        && is_managed_ytdlp_path(path)
}

/// Finds the Homebrew `brew` executable owning a yt-dlp installed from the Cellar, if any.
pub fn brew_executable_for(path: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let resolved = path.canonicalize().ok()?;
    let text = resolved.to_string_lossy().replace('\\', "/");
    let brew = brew_path_for_cellar_launcher(&text)?;
    brew.is_file().then_some(brew)
}

fn brew_path_for_cellar_launcher(path: &str) -> Option<PathBuf> {
    let marker = "/Cellar/yt-dlp/";
    let (prefix, installed) = path.split_once(marker)?;
    let (_, executable) = installed.split_once('/')?;
    matches!(executable, "bin/yt-dlp" | "libexec/bin/yt-dlp")
        .then(|| Path::new(prefix).join("bin").join("brew"))
}

fn path_writable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        !metadata.permissions().readonly() && metadata.permissions().mode() & 0o222 != 0
    }
    #[cfg(not(unix))]
    {
        !metadata.permissions().readonly()
    }
}
/// Whether `yt-dlp --update` could replace the executable (file and its directory must be writable).
pub fn can_write_ytdlp_update(path: &Path) -> bool {
    let Ok(resolved) = path.canonicalize() else {
        return false;
    };
    path_writable(&resolved) && resolved.parent().is_some_and(path_writable)
}

/// A planned yt-dlp self-update command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YtDlpUpdateCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub is_brew: bool,
}

/// Plans the update command for a resolved binary: brew for Homebrew installs, `--update-to <channel>`
/// for the managed binary, plain `--update` otherwise (skipped when not writable).
pub fn ytdlp_update_command(
    path: &Path,
    channel: &str,
    is_managed: bool,
) -> Option<YtDlpUpdateCommand> {
    if is_managed {
        return Some(YtDlpUpdateCommand {
            program: path.to_path_buf(),
            args: vec!["--update-to".to_string(), channel.to_string()],
            is_brew: false,
        });
    }
    if let Some(brew) = brew_executable_for(path) {
        return Some(YtDlpUpdateCommand {
            program: brew,
            args: vec!["upgrade".to_string(), "yt-dlp".to_string()],
            is_brew: true,
        });
    }
    if !can_write_ytdlp_update(path) {
        return None;
    }
    Some(YtDlpUpdateCommand {
        program: path.to_path_buf(),
        args: vec!["--update".to_string()],
        is_brew: false,
    })
}

/// Progress signals emitted while a yt-dlp update runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum YtDlpUpdateEvent {
    /// The updater started downloading (before this, the check has not changed anything).
    Started,
    /// Download progress, 0.0 to 100.0.
    Percent(f32),
}

/// Outcome of a yt-dlp auto-update run.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoUpdateOutcome {
    pub message: String,
    pub version: Option<String>,
    pub started: bool,
    pub succeeded: bool,
    pub skipped: bool,
}

fn last_percent(text: &str) -> Option<f32> {
    let bytes = text.as_bytes();
    let mut found = None;
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'%' || i == 0 {
            continue;
        }
        let mut start = i;
        while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
            start -= 1;
        }
        if start < i
            && let Ok(value) = text[start..i].parse::<f32>()
            && (0.0..=100.0).contains(&value)
        {
            found = Some(value);
        }
    }
    found
}

fn append_update_output_tail(tail: &mut String, chunk: &str) {
    tail.push_str(chunk);
    if tail.len() > 8192 {
        let cut = tail.floor_char_boundary(tail.len() - 4096);
        tail.drain(..cut);
    }
}

/// Checks for and installs an update for the resolved yt-dlp binary, streaming progress via `on_event`.
/// Managed binaries update to `channel`; Homebrew installs use `brew upgrade`; other binaries use
/// `--update` when writable.
pub fn auto_update_ytdlp(
    binaries: &BinaryPaths,
    channel: &str,
    is_managed: bool,
    mut on_event: impl FnMut(YtDlpUpdateEvent),
) -> Result<AutoUpdateOutcome, String> {
    let Some(path) = binaries.yt_dlp.as_deref() else {
        return Err("yt-dlp binary not found.".to_string());
    };
    let Some(command) = ytdlp_update_command(path, channel, is_managed) else {
        return Ok(AutoUpdateOutcome {
            message: format!(
                "Skipped yt-dlp auto-update because the executable or its directory is not writable: {}",
                path.display()
            ),
            version: None,
            started: false,
            succeeded: false,
            skipped: true,
        });
    };

    let mut cmd = std::process::Command::new(&command.program);
    cmd.args(&command.args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = CancelHandle::new()
        .spawn(&mut cmd)
        .map_err(|e| format!("Failed to check yt-dlp updates: {e}"))?;

    let (tx, rx) = std::sync::mpsc::sync_channel::<String>(16);
    let mut readers = Vec::new();
    let streams: Vec<Box<dyn std::io::Read + Send>> = [
        child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        child.stderr.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    .collect();
    for stream in streams {
        let tx = tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(stream);
            let mut buffer = [0u8; 8192];
            loop {
                use std::io::Read as _;
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        if tx.send(String::from_utf8_lossy(&buffer[..count]).into_owned()).is_err() {
                            break;
                        }
                    }
                }
            }
        }));
    }
    drop(tx);

    let mut combined = String::new();
    let mut tail = String::new();
    let mut started = false;
    let mut did_update = false;
    let mut last_percent_value: Option<f32> = None;
    while let Ok(chunk) = rx.recv() {
        append_update_output_tail(&mut combined, &chunk);
        append_update_output_tail(&mut tail, &chunk);
        let lower = tail.to_ascii_lowercase();
        let newly_started = if command.is_brew {
            lower.contains("==> downloading") || lower.contains("==> upgrading")
        } else {
            lower.contains("updating to")
        };
        if newly_started && !started {
            started = true;
            on_event(YtDlpUpdateEvent::Started);
        }
        if lower.contains("updated yt-dlp to") {
            did_update = true;
        }
        if started && let Some(percent) = last_percent(&tail) {
            if last_percent_value != Some(percent) {
                last_percent_value = Some(percent);
                on_event(YtDlpUpdateEvent::Percent(percent));
            }
            if let Some(pos) = tail.rfind('%') {
                tail.drain(..=pos);
            }
        }
    }
    for reader in readers {
        let _ = reader.join();
    }
    let status = child.wait().map_err(|e| format!("yt-dlp update failed: {e}"))?;
    let trimmed = combined.trim().to_string();
    let message = if trimmed.is_empty() {
        format!("yt-dlp exited with {status}")
    } else {
        trimmed
    };
    let succeeded = if command.is_brew {
        status.success()
    } else {
        status.success() || did_update
    };
    Ok(AutoUpdateOutcome {
        version: if succeeded { ytdlp_version(path) } else { None },
        message,
        started,
        succeeded,
        skipped: false,
    })
}
/// Returns the official release URL and target `~/.ytDownloader` binary path for `yt-dlp` on the given channel (`"nightly"`, `"stable"`, `"master"`).
pub fn ytdlp_download_target_for_channel(channel: &str) -> Option<(&'static str, PathBuf)> {
    if cfg!(target_os = "freebsd") {
        return None;
    }
    let dir = home_dir()?.join(".ytDownloader");
    #[cfg(windows)]
    let (url, bin) = match channel {
        "stable" => (
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
            "ytdlp.exe",
        ),
        "master" => (
            "https://github.com/yt-dlp/yt-dlp-master-builds/releases/latest/download/yt-dlp.exe",
            "ytdlp.exe",
        ),
        _ => (
            "https://github.com/yt-dlp/yt-dlp-nightly-builds/releases/latest/download/yt-dlp.exe",
            "ytdlp.exe",
        ),
    };
    #[cfg(target_os = "macos")]
    let (url, bin) = match channel {
        "stable" => (
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos",
            "ytdlp",
        ),
        "master" => (
            "https://github.com/yt-dlp/yt-dlp-master-builds/releases/latest/download/yt-dlp_macos",
            "ytdlp",
        ),
        _ => (
            "https://github.com/yt-dlp/yt-dlp-nightly-builds/releases/latest/download/yt-dlp_macos",
            "ytdlp",
        ),
    };
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let (url, bin) = match (
        channel,
        cfg!(all(target_os = "linux", target_arch = "aarch64")),
    ) {
        ("stable", true) => (
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux_aarch64",
            "ytdlp",
        ),
        ("master", true) => (
            "https://github.com/yt-dlp/yt-dlp-master-builds/releases/latest/download/yt-dlp_linux_aarch64",
            "ytdlp",
        ),
        (_, true) => (
            "https://github.com/yt-dlp/yt-dlp-nightly-builds/releases/latest/download/yt-dlp_linux_aarch64",
            "ytdlp",
        ),
        ("stable", false) => (
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux",
            "ytdlp",
        ),
        ("master", false) => (
            "https://github.com/yt-dlp/yt-dlp-master-builds/releases/latest/download/yt-dlp_linux",
            "ytdlp",
        ),
        (_, false) => (
            "https://github.com/yt-dlp/yt-dlp-nightly-builds/releases/latest/download/yt-dlp_linux",
            "ytdlp",
        ),
    };
    Some((url, dir.join(bin)))
}

/// Returns the official release URL and target `~/.ytDownloader` binary path for `yt-dlp`.
pub fn ytdlp_download_target() -> Option<(&'static str, PathBuf)> {
    ytdlp_download_target_for_channel("stable")
}

/// Downloads the official `yt-dlp` binary for `channel` into `~/.ytDownloader/` over HTTPS.
pub fn download_ytdlp_for_channel(channel: &str) -> Result<PathBuf, String> {
    download_ytdlp_for_channel_with_progress(channel, |_| {})
}

/// Downloads the official `yt-dlp` binary into `~/.ytDownloader/` over HTTPS.
pub fn download_ytdlp_to_appdata() -> Result<PathBuf, String> {
    download_ytdlp_with_progress(|_| {})
}

/// Downloads yt-dlp and reports transfer progress (0.0 to 1.0).
pub fn download_ytdlp_with_progress(progress: impl FnMut(f32)) -> Result<PathBuf, String> {
    download_ytdlp_for_channel_with_progress("stable", progress)
}

/// Downloads yt-dlp for `channel` (`"nightly"`, `"stable"`, `"master"`) and reports transfer percentage (0.0 to 1.0).
pub fn download_ytdlp_for_channel_with_progress(
    channel: &str,
    progress: impl FnMut(f32),
) -> Result<PathBuf, String> {
    download_ytdlp_for_channel_with_proxy(channel, &ProxyPolicy::System(None), progress)
}

/// Downloads yt-dlp using the supplied proxy policy and reports transfer progress.
pub fn download_ytdlp_for_channel_with_proxy(
    channel: &str,
    proxy: &ProxyPolicy,
    mut progress: impl FnMut(f32),
) -> Result<PathBuf, String> {
    let (url, dest) = ytdlp_download_target_for_channel(channel).ok_or_else(|| {
        if cfg!(target_os = "freebsd") {
            "Install yt-dlp with `pkg install yt-dlp` and make sure it is on PATH.".to_string()
        } else {
            "Unable to determine user home directory for ~/.ytDownloader.".to_string()
        }
    })?;
    let parent = dest.parent().ok_or("Missing yt-dlp download directory")?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
    let mut response = http::get(
        url,
        proxy,
        Redirects::HttpsOnly,
        Duration::from_secs(600),
    )
    .and_then(|request| request.header(USER_AGENT, http::GITHUB_USER_AGENT).send())
    .and_then(|response| response.error_for_status())
    .map_err(|e| format!("Failed to download yt-dlp: {}", e.without_url()))?;
    let total = response.content_length().filter(|size| *size > 0);
    let size_error = "yt-dlp download exceeds the 128 MiB size limit";
    if total.is_some_and(|size| size > MAX_YTDLP_DOWNLOAD_BYTES) {
        return Err(size_error.into());
    }
    let mut temp = tempfile::Builder::new()
        .prefix(".ytdlp-")
        .suffix(std::env::consts::EXE_SUFFIX)
        .tempfile_in(parent)
        .map_err(|e| format!("Failed to create yt-dlp download file: {e}"))?;
    let mut buffer = [0; 64 * 1024];
    let mut downloaded = 0;
    let mut last_percent = 0;
    loop {
        let count = response
            .read(&mut buffer)
            .map_err(|e| format!("Failed to read yt-dlp download: {e}"))?;
        if count == 0 {
            break;
        }
        downloaded += count as u64;
        if downloaded > MAX_YTDLP_DOWNLOAD_BYTES {
            return Err(size_error.into());
        }
        temp.write_all(&buffer[..count])
            .map_err(|e| format!("Failed to write yt-dlp download: {e}"))?;
        if let Some(total) = total {
            let percent = (downloaded.saturating_mul(100) / total).min(99);
            if percent > last_percent {
                progress(percent as f32 / 100.0);
                last_percent = percent;
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("Failed to set yt-dlp executable permissions: {e}"))?;
    }
    let temp = temp.into_temp_path();
    if ytdlp_version(&temp).is_none() {
        return Err("Downloaded yt-dlp binary failed verification.".to_string());
    }
    temp.persist(&dest)
        .map_err(|e| format!("Failed to finalize {}: {e}", dest.display()))?;
    progress(1.0);
    Ok(dest)
}

/// Finds and validates a system-installed `yt-dlp` binary on `PATH`.
pub fn find_system_yt_dlp() -> Option<PathBuf> {
    find_yt_dlp_in_path().filter(|p| ytdlp_version(p).is_some())
}

/// Returns the user's home directory from environment variables.
pub fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        env::var_os("USERPROFILE")
            .or_else(|| env::var_os("HOME"))
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        env::var_os("HOME").map(PathBuf::from)
    }
}

/// Returns the default download directory (`~/Downloads` or current dir fallback).
pub fn default_download_dir() -> PathBuf {
    if let Some(home) = home_dir() {
        let downloads = home.join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
        return home;
    }
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Returns a safe writable working directory (`~/.ytDownloader` or temp dir).
pub fn safe_cwd() -> PathBuf {
    if let Some(home) = home_dir() {
        let dir = home.join(".ytDownloader");
        if std::fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
    }
    env::temp_dir()
}

fn exe_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_string()
    }
}

fn find_in_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn packaged_resource_roots(exe_dir: &Path) -> Vec<PathBuf> {
    let mut roots = vec![exe_dir.to_path_buf()];
    if let Some(parent) = exe_dir.parent() {
        // macOS .app puts resources in Contents/Resources; Linux .deb/AppImage uses usr/lib/<bin>.
        roots.push(parent.join("Resources"));
        roots.push(parent.join("lib").join("ytdownloader-rs"));
    }
    roots
}

#[cfg(debug_assertions)]
fn development_resource_bin_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ytdownloader-app/resources/bin")
}

fn find_yt_dlp_in_path() -> Option<PathBuf> {
    find_in_path(&exe_name("yt-dlp")).or_else(|| find_in_path(&exe_name("ytdlp")))
}

fn resolve_yt_dlp(
    source: &str,
    custom_path: &str,
    app_dir: Option<&Path>,
    exe_dir: Option<&Path>,
) -> Option<PathBuf> {
    let env_path = env::var_os("YTDOWNLOADER_YTDLP_PATH").map(PathBuf::from);
    resolve_yt_dlp_with_env(source, custom_path, app_dir, exe_dir, env_path.as_deref())
}

fn resolve_yt_dlp_with_env(
    source: &str,
    custom_path: &str,
    app_dir: Option<&Path>,
    exe_dir: Option<&Path>,
    env_path: Option<&Path>,
) -> Option<PathBuf> {
    // An explicit environment override wins; a missing file there resolves nothing.
    if let Some(p) = env_path {
        return p.is_file().then(|| p.to_path_buf());
    }

    let kind = match source.trim().to_ascii_lowercase().as_str() {
        "system" => "system",
        "custom" => "custom",
        _ => "bundled",
    };

    if kind == "custom" {
        let p = PathBuf::from(custom_path.trim());
        return p.is_file().then_some(p);
    }

    if kind == "system" {
        if let Some(p) = find_yt_dlp_in_path() {
            return Some(p);
        }
        // Homebrew is a fallback for the system source on macOS.
        if cfg!(target_os = "macos") {
            for candidate in ["/opt/homebrew/bin/yt-dlp", "/usr/local/bin/yt-dlp"] {
                let p = PathBuf::from(candidate);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }

    if let Some(dir) = app_dir {
        for name in [exe_name("ytdlp"), exe_name("yt-dlp")] {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    if let Some(dir) = exe_dir {
        for name in [exe_name("yt-dlp"), exe_name("ytdlp")] {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    // FreeBSD also falls back to PATH for settings saved with the bundled source.
    if kind == "system" || cfg!(target_os = "freebsd") {
        find_yt_dlp_in_path()
    } else {
        None
    }
}
fn resolve_ffmpeg_pair(
    source: &str,
    app_dir: Option<&Path>,
    exe_dir: Option<&Path>,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let ffmpeg_bin = exe_name("ffmpeg");
    let ffprobe_bin = exe_name("ffprobe");

    if let Some(p) = env::var_os("YTDOWNLOADER_FFMPEG_PATH").map(PathBuf::from) {
        if p.is_file() {
            let probe = p.parent().map(|d| d.join(&ffprobe_bin)).filter(|q| q.is_file());
            return (Some(p), probe);
        }
        if p.is_dir() {
            let ff = p.join(&ffmpeg_bin);
            if ff.is_file() {
                let probe = p.join(&ffprobe_bin);
                return (Some(ff), probe.is_file().then_some(probe));
            }
        }
    }

    if source == "system" {
        let sys_ff = find_in_path(&ffmpeg_bin);
        if sys_ff.is_some() {
            return (sys_ff, find_in_path(&ffprobe_bin));
        }
    }

    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    #[cfg(debug_assertions)]
    {
        // During development, keep tool binaries in the app crate's ignored
        // resources directory. CARGO_MANIFEST_DIR here is crates/ytdownloader-core.
        candidate_dirs.push(development_resource_bin_dir().join("ffmpeg/bin"));
        let _ = (app_dir, exe_dir);
    }
    #[cfg(not(debug_assertions))]
    if let Some(dir) = exe_dir {
        for root in packaged_resource_roots(dir) {
            candidate_dirs.push(root.join("ffmpeg").join("bin"));
        }
    }

    #[cfg(not(debug_assertions))]
    if let Some(dir) = app_dir {
        candidate_dirs.push(dir.join("ffmpeg").join("bin"));
    }

    for dir in candidate_dirs {
        let ff = dir.join(&ffmpeg_bin);
        if ff.is_file() {
            let probe = dir.join(&ffprobe_bin);
            return (Some(ff), probe.is_file().then_some(probe));
        }
    }

    // In development, prefer the ignored tools in crates/ytdownloader-app/resources.
    // If they are absent, use PATH. Packaged builds also use PATH as a fallback.
    (find_in_path(&ffmpeg_bin), find_in_path(&ffprobe_bin))
}

fn resolve_js_runtime(
    home: Option<&Path>,
    app_dir: Option<&Path>,
    exe_dir: Option<&Path>,
) -> Option<String> {
    if let Some(p) = env::var_os("YTDOWNLOADER_NODE_PATH").map(PathBuf::from)
        && p.is_file()
    {
        return Some(format!("node:{}", p.display()));
    }
    if let Some(p) = env::var_os("YTDOWNLOADER_DENO_PATH").map(PathBuf::from)
        && p.is_file()
    {
        return Some(format!("deno:{}", p.display()));
    }

    if let Some(h) = home {
        let deno = h.join(".deno").join("bin").join(exe_name("deno"));
        if deno.is_file() {
            return Some(format!("deno:{}", deno.display()));
        }
    }

    let node_bin = exe_name("node");
    #[cfg(debug_assertions)]
    {
        let p = development_resource_bin_dir().join(&node_bin);
        if p.is_file() {
            return Some(format!("node:{}", p.display()));
        }
    }
    if let Some(dir) = exe_dir {
        for root in packaged_resource_roots(dir) {
            let p = root.join(&node_bin);
            if p.is_file() {
                return Some(format!("node:{}", p.display()));
            }
        }
    }
    if let Some(dir) = app_dir {
        let p = dir.join(&node_bin);
        if p.is_file() {
            return Some(format!("node:{}", p.display()));
        }
    }
    if let Some(p) = find_in_path(&exe_name("deno")) {
        return Some(format!("deno:{}", p.display()));
    }
    if let Some(p) = find_in_path(&node_bin) {
        return Some(format!("node:{}", p.display()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_ytdlp_download_target_and_rejects_missing_updater() {
        let err = update_ytdlp(&BinaryPaths::default()).expect_err("should fail without binary");
        assert!(err.contains("not found"));

        if let Some((url, dest)) = ytdlp_download_target() {
            assert!(url.starts_with("https://github.com/yt-dlp/yt-dlp/releases/latest/download/"));
            assert!(dest.to_string_lossy().contains(".ytDownloader"));
        }
        if let Some((url, _)) = ytdlp_download_target_for_channel("nightly") {
            assert!(url.contains("yt-dlp-nightly-builds"));
        }
        if let Some((url, _)) = ytdlp_download_target_for_channel("master") {
            assert!(url.contains("yt-dlp-master-builds"));
        }
    }

    #[cfg(target_os = "freebsd")]
    #[test]
    fn freebsd_uses_the_packaged_downloader() {
        assert_eq!(crate::config::AppConfig::default().ytdlp_source, "system");
        assert!(ytdlp_download_target().is_none());
        let error = download_ytdlp_to_appdata().expect_err("FreeBSD uses the system package");
        assert!(error.contains("pkg install yt-dlp"));
    }

    #[test]
    fn ytdlp_version_rejects_missing_or_empty_file() {
        let missing = std::env::temp_dir().join("ytdl_nonexistent_binary_check.exe");
        assert!(ytdlp_version(&missing).is_none());

        let dummy = std::env::temp_dir().join("ytdl_invalid_binary_check.txt");
        std::fs::write(&dummy, b"not an executable").expect("write temp dummy");
        assert!(ytdlp_version(&dummy).is_none());
        let _ = std::fs::remove_file(&dummy);
    }

    #[test]
    fn custom_source_never_falls_back_and_env_override_is_strict() {
        let dir = tempfile::tempdir().expect("tempdir");
        let managed = dir.path().join(exe_name("ytdlp"));
        std::fs::write(&managed, b"x").expect("managed");
        let custom = dir.path().join("my-yt-dlp");
        std::fs::write(&custom, b"x").expect("custom");

        // Missing custom file resolves nothing, even with a managed binary present.
        let missing = dir.path().join("gone");
        assert_eq!(
            resolve_yt_dlp_with_env("custom", missing.to_str().unwrap(), Some(dir.path()), None, None),
            None
        );
        assert_eq!(
            resolve_yt_dlp_with_env("custom", custom.to_str().unwrap(), Some(dir.path()), None, None),
            Some(custom.clone())
        );
        // Bundled (and legacy channel-as-source) use the managed binary.
        for source in ["bundled", "nightly", "stable", ""] {
            assert_eq!(
                resolve_yt_dlp_with_env(source, "", Some(dir.path()), None, None),
                Some(managed.clone()),
                "source {source}"
            );
        }
        // Env override wins over custom, and a missing env file resolves nothing.
        assert_eq!(
            resolve_yt_dlp_with_env("custom", missing.to_str().unwrap(), None, None, Some(&custom)),
            Some(custom.clone())
        );
        assert_eq!(
            resolve_yt_dlp_with_env("bundled", "", Some(dir.path()), None, Some(&missing)),
            None
        );
    }

    #[test]
    fn version_validation_requires_date_shape() {
        assert!(is_valid_ytdlp_version("2026.01.02"));
        assert!(is_valid_ytdlp_version("2026-01-02"));
        assert!(!is_valid_ytdlp_version("2026.1.2"));
        assert!(!is_valid_ytdlp_version("not-a-version"));
        assert!(!is_valid_ytdlp_version(""));
    }

    #[test]
    fn update_command_plans_by_install_kind() {
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("yt-dlp");
        std::fs::write(&bin, b"x").expect("bin");

        let managed = ytdlp_update_command(&bin, "stable", true).expect("managed");
        assert_eq!(managed.args, ["--update-to", "stable"]);
        assert!(!managed.is_brew);

        let plain = ytdlp_update_command(&bin, "stable", false).expect("plain");
        assert_eq!(plain.args, ["--update"]);

        // A read-only binary (and/or directory) cannot be self-updated in place.
        let mut perms = std::fs::metadata(&bin).expect("meta").permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&bin, perms).expect("chmod");
        assert!(!can_write_ytdlp_update(&bin));
        assert!(ytdlp_update_command(&bin, "stable", false).is_none());
        let _ = std::fs::metadata(&bin)
            .map(|m| m.permissions())
            .map(|mut p| {
                p.set_readonly(false);
                let _ = std::fs::set_permissions(&bin, p);
            });
    }

    #[test]
    fn brew_path_recognizes_the_formula_virtualenv_launcher() {
        assert_eq!(
            brew_path_for_cellar_launcher("/opt/homebrew/Cellar/yt-dlp/2026.01.01/libexec/bin/yt-dlp"),
            Some(Path::new("/opt/homebrew").join("bin").join("brew"))
        );
        assert_eq!(
            brew_path_for_cellar_launcher("/opt/homebrew/Cellar/yt-dlp/2026.01.01/libexec/bin/python"),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn brew_executable_resolved_from_cellar_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let brew = dir.path().join("bin").join("brew");
        let cellar_bin = dir
            .path()
            .join("Cellar")
            .join("yt-dlp")
            .join("2026.01.01")
            .join("libexec")
            .join("bin")
            .join("yt-dlp");
        std::fs::create_dir_all(brew.parent().unwrap()).expect("brew dir");
        std::fs::create_dir_all(cellar_bin.parent().unwrap()).expect("cellar dir");
        std::fs::write(&brew, b"x").expect("brew");
        std::fs::write(&cellar_bin, b"x").expect("cellar");
        let keg_link = dir.path().join("Cellar/yt-dlp/2026.01.01/bin/yt-dlp");
        std::fs::create_dir_all(keg_link.parent().unwrap()).expect("keg bin");
        std::os::unix::fs::symlink(&cellar_bin, &keg_link).expect("keg symlink");
        let link = dir.path().join("bin/yt-dlp");
        std::os::unix::fs::symlink(&keg_link, &link).expect("prefix symlink");

        assert_eq!(brew_executable_for(&link), Some(brew.canonicalize().unwrap()));
        let command = ytdlp_update_command(&link, "nightly", false).expect("brew plan");
        assert!(command.is_brew);
        assert_eq!(command.args, ["upgrade", "yt-dlp"]);
    }

    #[test]
    fn updater_handles_utf8_at_the_output_window_boundary() {
        let mut tail = "é".repeat(4095);
        append_update_output_tail(&mut tail, "37.5%");
        assert!(tail.len() <= 4099);
        assert!(tail.starts_with('é'));
        assert_eq!(last_percent(&tail), Some(37.5));
    }

    #[test]
    fn percent_parsing_takes_last_value() {
        assert_eq!(last_percent("[download] 37.5% of 10MiB"), Some(37.5));
        assert_eq!(last_percent("10% then 99%"), Some(99.0));
        assert_eq!(last_percent("no progress"), None);
        assert_eq!(last_percent("101%"), None);
    }
    #[test]
    fn packaged_resource_roots_cover_windows_macos_and_linux_layouts() {
        let exe_dir = Path::new("/opt/bundle/Contents/MacOS");
        let roots = packaged_resource_roots(exe_dir);
        assert_eq!(
            roots,
            vec![
                PathBuf::from("/opt/bundle/Contents/MacOS"),
                PathBuf::from("/opt/bundle/Contents/Resources"),
                PathBuf::from("/opt/bundle/Contents/lib/ytdownloader-rs"),
            ]
        );
    }
}
