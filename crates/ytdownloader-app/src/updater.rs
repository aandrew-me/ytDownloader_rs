use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use cargo_packager_updater::{Update, UpdateFormat};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};
use gpui_kit::{
    App, Entity, InteractiveElement as _, ParentElement as _, Styled as _, TestSupportExt as _,
    Window, div, prelude::FluentBuilder as _, px,
};
use tempfile::TempDir;
use ytdownloader_core::config::acquire_single_instance_lock;
use ytdownloader_core::updater::{self, Offer};

use crate::app_state::{AppState, AppStateEvent, h_flex_dir};
use crate::assets::is_http_url;
use crate::progress_bar::ProgressBar;
use crate::smooth_scroll::SmoothScrollElement as _;

const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APPLY_ARG: &str = "--apply-app-update";
pub const ERROR_ARG: &str = "--app-update-error";

#[derive(Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Offer),
    Downloading(Offer, u8),
    Ready(Offer, TempDir),
    Error(String),
}

impl Status {
    pub fn offer(&self) -> Option<&Offer> {
        match self {
            Self::Available(offer) | Self::Downloading(offer, _) | Self::Ready(offer, _) => {
                Some(offer)
            }
            _ => None,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading(..))
    }
}

pub fn check(state: &Entity<AppState>, cx: &mut App) {
    let Some((epoch, beta, proxy)) = state.update(cx, |state, cx| {
        if state.app_update.busy() {
            return None;
        }
        state.app_update = Status::Checking;
        cx.notify();
        Some((
            state.app_update_epoch,
            state.config.update_channel == "beta",
            state.proxy_policy.clone(),
        ))
    }) else {
        return;
    };
    let task = cx.background_executor().spawn(async move {
        let package = installed_package();
        let target = package
            .as_ref()
            .and_then(|_| cargo_packager_updater::target());
        updater::check(VERSION, beta, target.as_deref(), &proxy)
    });
    let state = state.clone();
    cx.spawn(async move |cx| {
        let result = task.await;
        state.update(cx, |state, cx| {
            if state.app_update_epoch == epoch {
                state.app_update = match result {
                    Ok(Some(offer)) => Status::Available(offer),
                    Ok(None) => Status::UpToDate,
                    Err(error) => Status::Error(error),
                };
                if matches!(state.app_update, Status::Available(_)) {
                    cx.emit(AppStateEvent::ShowAppUpdate);
                }
                cx.notify();
            }
        });
    })
    .detach();
}

pub(crate) fn release_notes_markdown(id: &'static str, notes: &str) -> TextView {
    TextView::markdown(id, notes.to_owned())
        .min_w_0()
        .link(|link, _| is_http_url(&link.url).then(|| link.clone()))
}

pub fn show_dialog(state: &Entity<AppState>, window: &mut Window, cx: &mut App) {
    let state = state.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        let st = state.read(cx);
        let tr = &st.translations;
        let status = &st.app_update;
        let offer = status.offer();
        let mut title = tr.t("updateAvailable").to_owned();
        if let Some(offer) = offer {
            title.push_str(&format!(" · v{}", offer.release.version));
        }
        let notes = offer
            .and_then(|offer| offer.release.notes.as_deref())
            .filter(|notes| !notes.trim().is_empty())
            .unwrap_or_else(|| tr.t("noDetailsAvailable"));
        let theme = cx.theme();
        let mut body = v_flex().gap_3().text_sm().whitespace_normal();
        if offer.is_some() {
            body = body.child(
                v_flex()
                    .gap_2()
                    .child(tr.t("releaseNotes").to_owned())
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .max_h(window.viewport_size().height / 2.5)
                            .rounded_md()
                            .bg(theme.muted)
                            .p_3()
                            .smooth_y_scrollbar()
                            .child(release_notes_markdown("app-update-notes", notes)),
                    ),
            );
        }

        let action = match status {
            Status::Available(offer) if offer.can_install() => {
                let state = state.clone();
                Some(
                    Button::new("app-update-download")
                        .label(tr.t("appDownloadUpdate").to_owned())
                        .on_click(move |_, _, cx| download(&state, cx)),
                )
            }
            Status::Available(offer) => {
                let url = offer.release.url();
                Some(
                    Button::new("app-update-github")
                        .label(tr.t("downloadInBrowser").to_owned())
                        .on_click(move |_, window, cx| {
                            cx.open_url(&url);
                            window.close_dialog(cx);
                        }),
                )
            }
            Status::Downloading(_, percent) => {
                let label = tr.t("downloadingUpdate");
                body = body.child(format!("{label} · {percent}%")).child(
                    ProgressBar::new("app-update-progress", f32::from(*percent))
                        .accessibility_label(label.to_owned()),
                );
                None
            }
            Status::Ready(..) => {
                body = body.child(tr.t("updateDownloadedReady").to_owned());
                let state = state.clone();
                Some(
                    Button::new("app-update-install")
                        .label(tr.t("restartAndInstall").to_owned())
                        .on_click(move |_, _, cx| {
                            state.update(cx, |_, cx| cx.emit(AppStateEvent::InstallAppUpdate));
                        }),
                )
            }
            Status::Error(error) => {
                body = body.child(
                    div()
                        .id("app-update-error")
                        .test_support()
                        .text_color(theme.danger)
                        .child(format!("{} ({error})", tr.t("appUpdateFailed"))),
                );
                None
            }
            _ => None,
        };
        dialog
            .title(title)
            .centered()
            .w(px(560.))
            .child(body)
            .footer(
                h_flex_dir(cx)
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div().id("app-update-later").test_support().child(
                            Button::new("app-update-later-button")
                                .outline()
                                .cursor_pointer()
                                .label(tr.t("later").to_owned())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                    )
                    .when_some(action, |footer, action| {
                        footer.child(action.primary().cursor_pointer())
                    }),
            )
    });
}

pub fn download(state: &Entity<AppState>, cx: &mut App) {
    let Some((epoch, offer, proxy)) = state.update(cx, |state, cx| {
        let Status::Available(offer) = &state.app_update else {
            return None;
        };
        if !offer.can_install() {
            return None;
        }
        let offer = offer.clone();
        state.app_update = Status::Downloading(offer.clone(), 0);
        cx.notify();
        Some((state.app_update_epoch, offer, state.proxy_policy.clone()))
    }) else {
        return;
    };
    let (progress_tx, progress_rx) = async_channel::unbounded();
    let download_offer = offer.clone();
    let task = cx.background_executor().spawn(async move {
        let local = installed_package().and_then(|package| package.differential_source());
        updater::download(
            &download_offer,
            &proxy,
            local.as_deref(),
            |percent| {
                let _ = progress_tx.try_send(percent);
            },
        )
    });
    let state = state.clone();
    cx.spawn(async move |cx| {
        while let Ok(percent) = progress_rx.recv().await {
            state.update(cx, |state, cx| {
                if state.app_update_epoch == epoch
                    && let Status::Downloading(_, progress) = &mut state.app_update
                {
                    *progress = percent;
                    cx.notify();
                }
            });
        }
        let result = task.await;
        state.update(cx, |state, cx| {
            if state.app_update_epoch == epoch {
                state.app_update = match result {
                    Ok(dir) => Status::Ready(offer, dir),
                    Err(error) => Status::Error(error),
                };
                cx.notify();
            }
        });
    })
    .detach();
}

pub fn start_installer(dir: TempDir) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = Command::new(exe);
    command.arg(APPLY_ARG).arg(dir.path()).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.spawn().map_err(|e| e.to_string())?;
    let _ = dir.keep();
    Ok(())
}

struct InstalledPackage {
    format: UpdateFormat,
    path: PathBuf,
}

impl InstalledPackage {
    fn differential_source(&self) -> Option<PathBuf> {
        match self.format {
            UpdateFormat::Nsis => Some(self.path.parent()?.join("update-base.bin")),
            UpdateFormat::AppImage => Some(self.path.clone()),
            _ => None,
        }
    }
}

fn installed_package() -> Option<InstalledPackage> {
    #[cfg(any(windows, target_os = "linux"))]
    let exe = std::env::current_exe().ok()?;
    #[cfg(windows)]
    {
        // cargo-packager places the NSIS uninstaller beside the application.
        if !exe.parent()?.join("uninstall.exe").is_file() {
            return None;
        }
        Some(InstalledPackage {
            format: UpdateFormat::Nsis,
            path: exe,
        })
    }
    #[cfg(target_os = "linux")]
    {
        let path = PathBuf::from(std::env::var_os("APPIMAGE")?);
        let mount = PathBuf::from(std::env::var_os("APPDIR")?);
        if !path.is_absolute()
            || !path.is_file()
            || !mount.is_absolute()
            || !exe.starts_with(&mount)
        {
            return None;
        }
        let path = path.canonicalize().ok()?;
        tempfile::tempdir_in(path.parent()?).ok()?;
        Some(InstalledPackage {
            format: UpdateFormat::AppImage,
            path,
        })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

/// Runs in a fresh process, so the crate's NSIS exit cannot bypass GPUI shutdown.
pub fn apply_staged(dir: &Path) -> Result<(), String> {
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    let temp = std::env::temp_dir()
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if dir.parent() != Some(&temp)
        || !dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("ytdl-update-"))
    {
        return Err("Invalid update staging directory".into());
    }
    let package = installed_package().ok_or("This installation cannot update itself")?;
    let target = cargo_packager_updater::target().ok_or("Unsupported update target")?;
    let bytes = updater::load_staged(&dir, VERSION, &target);
    // The paths are supplied on the command line. Remove only the updater's known files.
    for name in ["payload", "updater.json"] {
        let _ = std::fs::remove_file(dir.join(name));
    }
    let _ = std::fs::remove_dir(dir);

    let deadline = Instant::now() + Duration::from_secs(30);
    let guard = loop {
        if let Ok(Some(guard)) = acquire_single_instance_lock() {
            break guard;
        }
        if Instant::now() >= deadline {
            return Err("The app did not exit in time to apply the update".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let result = bytes.and_then(|(bytes, name)| install(&package, bytes, target, &name));
    drop(guard);
    // On Windows a successful NSIS handoff exits and the installer relaunches the app (/R).
    let relaunch_path = match &result {
        Ok(path) => path.clone(),
        Err(_) => package.path.clone(),
    };
    relaunch(&relaunch_path, result.as_ref().err().map(String::as_str))?;
    result.map(|_| ())
}

fn install(
    package: &InstalledPackage,
    bytes: Vec<u8>,
    target: String,
    asset_name: &str,
) -> Result<PathBuf, String> {
    // The downloader and installer helper have already checked the package checksum.
    #[cfg(not(target_os = "linux"))]
    let _ = asset_name;
    #[allow(unused_mut)]
    let mut update = Update {
        config: cargo_packager_updater::Config::default(),
        current_version: VERSION.into(),
        version: String::new(),
        date: None,
        target,
        extract_path: package.path.clone(),
        download_url: updater::RELEASES
            .parse()
            .map_err(|_| "Invalid update URL")?,
        body: None,
        signature: String::new(),
        timeout: None,
        headers: Default::default(),
        format: package.format,
    };
    #[cfg(windows)]
    {
        // The installer launches via PowerShell. Its temp path must survive double-quoted
        // PowerShell arguments unchanged.
        if std::env::temp_dir()
            .to_string_lossy()
            .contains(['$', '`', '"'])
        {
            return Err("The temporary directory is incompatible with the NSIS updater".into());
        }
        update.config.windows = Some(cargo_packager_updater::WindowsConfig {
            install_mode: Some(cargo_packager_updater::WindowsUpdateInstallMode::Quiet),
            ..Default::default()
        });
        update
            .install(bytes)
            .map(|()| package.path.clone())
            .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "linux")]
    {
        let parent = package
            .path
            .parent()
            .ok_or("AppImage has no parent directory")?;
        let staging = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
        update.extract_path = staging.path().join("updated.AppImage");
        std::fs::File::create(&update.extract_path).map_err(|e| e.to_string())?;
        let permissions = package
            .path
            .metadata()
            .map_err(|e| e.to_string())?
            .permissions();
        std::fs::set_permissions(&update.extract_path, permissions).map_err(|e| e.to_string())?;
        update.install(bytes).map_err(|e| e.to_string())?;
        let destination = updated_appimage_path(&package.path, asset_name);
        std::fs::rename(&update.extract_path, &destination).map_err(|e| e.to_string())?;
        if destination != package.path {
            let _ = std::fs::remove_file(&package.path);
            rewrite_desktop_entries(&package.path, &destination);
        }
        Ok(destination)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (update, bytes, asset_name);
        Err("Unsupported update platform".into())
    }
}

// Only a previous release asset name (…-{current version}.AppImage) is renamed to the
// new release name; custom/stable names chosen by the user or an integrator stay put.
// shortcut: entries referencing the file via symlink/non-canonical paths are not repaired.
#[cfg(any(target_os = "linux", test))]
fn updated_appimage_path(package_path: &Path, asset_name: &str) -> PathBuf {
    let is_release_name = package_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(&format!("-{VERSION}.AppImage")));
    match (is_release_name, package_path.parent()) {
        (true, Some(parent)) => parent.join(asset_name),
        _ => package_path.to_path_buf(),
    }
}

#[cfg(any(target_os = "linux", test))]
fn rewrite_desktop_file(path: &Path, old: &str, new: &str) {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return;
    };
    if contents.contains(old) {
        let _ = std::fs::write(path, contents.replace(old, new));
    }
}

#[cfg(target_os = "linux")]
fn rewrite_desktop_entries(old: &Path, new: &Path) {
    let (Some(old), Some(new)) = (old.to_str(), new.to_str()) else {
        return;
    };
    let mut dirs = Vec::new();
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(xdg).join("applications"));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        let home = PathBuf::from(home);
        dirs.push(home.join(".local/share/applications"));
        dirs.push(home.join("Desktop"));
    }
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "desktop") {
                rewrite_desktop_file(&path, old, new);
            }
        }
    }
}

fn relaunch(path: &Path, error: Option<&str>) -> Result<(), String> {
    let mut command = Command::new(path);
    #[cfg(target_os = "linux")]
    command
        .env_remove("APPIMAGE")
        .env_remove("APPDIR")
        .env_remove("ARGV0");
    if let Some(error) = error {
        command.arg(ERROR_ARG).arg(error);
    }
    command.spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versioned_release_name_is_bumped_custom_name_is_kept() {
        let old =
            Path::new("/home/u/Apps").join(format!("ytdownloader-rs-linux-x64-{VERSION}.AppImage"));
        assert_eq!(
            updated_appimage_path(&old, "ytdownloader-rs-linux-x64-9.9.9.AppImage"),
            Path::new("/home/u/Apps/ytdownloader-rs-linux-x64-9.9.9.AppImage")
        );
        let custom = Path::new("/home/u/Apps/YTDownloader.AppImage");
        assert_eq!(
            updated_appimage_path(custom, "ytdownloader-rs-linux-x64-9.9.9.AppImage"),
            custom
        );
    }

    #[test]
    fn desktop_entry_rewrite_replaces_only_the_old_path() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("ytdownloader.desktop");
        std::fs::write(
            &entry,
            "Exec=/home/u/Apps/ytdownloader-rs-linux-x64-0.7.0.AppImage %U\nIcon=/home/u/Apps/other.png\n",
        )
        .unwrap();
        rewrite_desktop_file(
            &entry,
            "/home/u/Apps/ytdownloader-rs-linux-x64-0.7.0.AppImage",
            "/home/u/Apps/ytdownloader-rs-linux-x64-9.9.9.AppImage",
        );
        let contents = std::fs::read_to_string(&entry).unwrap();
        assert!(contents.contains("9.9.9.AppImage %U"));
        assert!(contents.contains("Icon=/home/u/Apps/other.png"));
    }
}
