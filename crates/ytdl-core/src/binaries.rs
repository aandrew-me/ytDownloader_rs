//! Binary discovery for `yt-dlp`, `ffmpeg`, `ffprobe`, and JS runtimes (`node` / `deno`).

use std::env;
use std::path::{Path, PathBuf};

/// Resolved paths to external binaries used by ytDownloader.
#[derive(Debug, Clone, Default)]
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

/// App release check outcome against GitHub Releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppUpdateStatus {
    UpToDate,
    Available { version: String, url: String },
}

fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let core = clean.split('-').next().unwrap_or(clean);
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Checks GitHub Releases for a newer app version (`"stable"` or `"beta"` channel).
pub fn check_app_update(current_version: &str, channel: &str) -> Result<AppUpdateStatus, String> {
    let api_url = if channel == "beta" {
        "https://api.github.com/repos/aandrew-me/ytDownloader/releases?per_page=10"
    } else {
        "https://api.github.com/repos/aandrew-me/ytDownloader/releases/latest"
    };
    let mut cmd = std::process::Command::new("curl");
    cmd.args([
        "-fsSL",
        "--max-time",
        "15",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        "User-Agent: ytDownloader",
        api_url,
    ])
    .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("curl exited with {}", out.status)
        } else {
            err
        });
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("Invalid GitHub API JSON: {e}"))?;
    let release = if json.is_array() {
        json.as_array()
            .and_then(|arr| arr.iter().find(|r| !r.get("draft").and_then(|d| d.as_bool()).unwrap_or(false)))
            .ok_or_else(|| "No releases found.".to_string())?
    } else {
        &json
    };
    let tag = release
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let html_url = release
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/aandrew-me/ytDownloader/releases")
        .to_string();
    let Some(remote) = parse_semver_tuple(tag) else {
        return Ok(AppUpdateStatus::UpToDate);
    };
    let current = parse_semver_tuple(current_version).unwrap_or((0, 0, 0));
    if remote > current {
        Ok(AppUpdateStatus::Available {
            version: tag.to_string(),
            url: html_url,
        })
    } else {
        Ok(AppUpdateStatus::UpToDate)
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

/// Checks for and installs an update for the app-managed yt-dlp binary on its configured channel.
/// System-installed binaries are left to their package manager.
pub fn auto_update_ytdlp(binaries: &BinaryPaths, channel: &str) -> Result<String, String> {
    let Some(path) = binaries.yt_dlp.as_deref() else {
        return Err("yt-dlp binary not found.".to_string());
    };
    let mut cmd;
    #[cfg(target_os = "macos")]
    {
        let _ = path;
        let brew = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"]
            .into_iter()
            .find(|candidate| Path::new(candidate).exists())
            .unwrap_or("brew");
        cmd = std::process::Command::new(brew);
        cmd.args(["upgrade", "yt-dlp"]);
        let _ = channel;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let Some(managed_dir) = home_dir().map(|home| home.join(".ytDownloader")) else {
            return Ok("Skipped yt-dlp auto-update: home directory is unavailable.".into());
        };
        if !path.starts_with(&managed_dir) {
            return Ok("Skipped yt-dlp auto-update for a system or user-managed binary.".into());
        }
        cmd = std::process::Command::new(path);
        cmd.args(["--update-to", channel]);
    }
    cmd.stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to check yt-dlp updates: {e}"))?;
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

/// Downloads the official `yt-dlp` binary for `channel` into `~/.ytDownloader/` using OS `curl`.
pub fn download_ytdlp_for_channel(channel: &str) -> Result<PathBuf, String> {
    download_ytdlp_for_channel_with_progress(channel, |_| {})
}

/// Downloads the official `yt-dlp` binary into `~/.ytDownloader/` using OS `curl`.
pub fn download_ytdlp_to_appdata() -> Result<PathBuf, String> {
    download_ytdlp_with_progress(|_| {})
}

/// Downloads yt-dlp and reports curl's transfer percentage (0.0 to 1.0).
pub fn download_ytdlp_with_progress(progress: impl FnMut(f32)) -> Result<PathBuf, String> {
    download_ytdlp_for_channel_with_progress("stable", progress)
}

/// Downloads yt-dlp for `channel` (`"nightly"`, `"stable"`, `"master"`) and reports transfer percentage (0.0 to 1.0).
pub fn download_ytdlp_for_channel_with_progress(
    channel: &str,
    mut progress: impl FnMut(f32),
) -> Result<PathBuf, String> {
    let (url, dest) = ytdlp_download_target_for_channel(channel).ok_or_else(|| {
        if cfg!(target_os = "freebsd") {
            "Install yt-dlp with `pkg install yt-dlp` and make sure it is on PATH.".to_string()
        } else {
            "Unable to determine user home directory for ~/.ytDownloader.".to_string()
        }
    })?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
    }
    let mut head = std::process::Command::new("curl");
    head.args(["-fsIL", "--max-time", "20", url]).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; head.creation_flags(0x0800_0000); }
    let total_bytes = head.output().ok().and_then(|out| {
        String::from_utf8_lossy(&out.stdout).lines().filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<u64>().ok()).flatten()
        }).next_back()
    }).filter(|n| *n > 0);
    let tmp = dest.with_extension("download");
    let mut cmd = std::process::Command::new("curl");
    cmd.args(["-fL", "--silent", "--show-error", url, "-o"])
        .arg(&tmp)
        .stderr(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("Failed to run curl to download yt-dlp: {e}"))?;
    let stderr = child.stderr.take();
    let (progress_tx, progress_rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut last = String::new();
        if let Some(mut stderr) = stderr {
            use std::io::Read;
            let mut byte = [0u8; 1];
            let mut line = Vec::new();
            while stderr.read(&mut byte).unwrap_or(0) > 0 {
                if byte[0] == b'\r' || byte[0] == b'\n' {
                    let text = String::from_utf8_lossy(&line).to_string();
                    if let Some(pct) = text.split('%').next().and_then(|s| s.split_whitespace().last()).and_then(|s| s.parse::<f32>().ok()) {
                        let _ = progress_tx.send(pct.clamp(0.0, 100.0) / 100.0);
                    }
                    if !text.trim().is_empty() { last = text; }
                    line.clear();
                } else { line.push(byte[0]); }
            }
        }
        last
    });
    let status = loop {
        while let Ok(value) = progress_rx.try_recv() { progress(value); }
        if let (Some(total), Ok(meta)) = (total_bytes, std::fs::metadata(&tmp)) {
            progress((meta.len() as f32 / total as f32).clamp(0.0, 0.99));
        }
        if let Some(status) = child.try_wait().map_err(|e| format!("Failed waiting for curl: {e}"))? { break status; }
        std::thread::sleep(std::time::Duration::from_millis(40));
    };
    while let Ok(value) = progress_rx.try_recv() { progress(value); }
    let stderr_text = reader.join().unwrap_or_default();
    if !status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(if stderr_text.trim().is_empty() {
            format!("curl exited with {status}")
        } else {
            stderr_text.trim().to_string()
        });
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&tmp) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&tmp, perms);
        }
    }
    std::fs::rename(&tmp, &dest)
        .map_err(|e| format!("Failed to finalize {}: {e}", dest.display()))?;
    if ytdlp_version(&dest).is_none() {
        let _ = std::fs::remove_file(&dest);
        return Err("Downloaded yt-dlp binary failed verification.".to_string());
    }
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
        roots.push(parent.join("lib").join("ytdl-app"));
    }
    roots
}

#[cfg(debug_assertions)]
fn development_resource_bin_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ytdl-app/resources/bin")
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
    if let Some(p) = env::var_os("YTDOWNLOADER_YTDLP_PATH").map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }

    if source == "system"
        && let Some(p) = find_yt_dlp_in_path()
    {
        return Some(p);
    }

    if !custom_path.trim().is_empty() {
        let p = PathBuf::from(custom_path.trim());
        if p.is_file() {
            return Some(p);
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
    if source == "system" || cfg!(target_os = "freebsd") {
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
        // resources directory. CARGO_MANIFEST_DIR here is crates/ytdl-core.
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

    // In development, prefer the ignored tools in crates/ytdl-app/resources.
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
        assert_eq!(parse_semver_tuple("v1.2.3-beta.1"), Some((1, 2, 3)));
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
    fn packaged_resource_roots_cover_windows_macos_and_linux_layouts() {
        let exe_dir = Path::new("/opt/bundle/Contents/MacOS");
        let roots = packaged_resource_roots(exe_dir);
        assert_eq!(
            roots,
            vec![
                PathBuf::from("/opt/bundle/Contents/MacOS"),
                PathBuf::from("/opt/bundle/Contents/Resources"),
                PathBuf::from("/opt/bundle/Contents/lib/ytdl-app"),
            ]
        );
    }
}
