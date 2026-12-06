//! Desktop completion notifications and their file-manager actions.

use std::path::{Path, PathBuf};

use ytdownloader_core::ytdlp::reveal_in_file_manager;

use crate::APP_DISPLAY_NAME;
use crate::http_img::fetch_notification_thumbnail;

pub fn download_completed(title: String, path: PathBuf, thumbnail: String) {
    let body = format!("{title}\n{}", path.display());
    show(body, path, Some(thumbnail), "Show in folder");
}

pub fn playlist_completed(message: String, path: PathBuf) {
    show(message, path, None, "Open folder");
}

fn show(body: String, path: PathBuf, thumbnail: Option<String>, action_label: &'static str) {
    std::thread::spawn(move || {
        // Keep the local image alive while the notification is visible/clickable.
        let icon = thumbnail
            .as_deref()
            .and_then(fetch_notification_thumbnail)
            .and_then(thumbnail_icon);
        let icon_path = icon.as_ref().map(|file| file.path());
        if let Err(err) = show_native(&body, icon_path, action_label, &path) {
            eprintln!("Could not show completion notification: {err}");
        }
    });
}

fn thumbnail_icon(bytes: Vec<u8>) -> Option<tempfile::NamedTempFile> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.thumbnail(256, 256);
    let mut file = tempfile::Builder::new()
        .prefix("ytdl-notification-")
        .suffix(".png")
        .tempfile()
        .ok()?;
    image
        .write_to(file.as_file_mut(), image::ImageFormat::Png)
        .ok()?;
    Some(file)
}

#[cfg(windows)]
fn show_native(
    body: &str,
    icon: Option<&Path>,
    action_label: &str,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::os::windows::process::CommandExt;
    use std::sync::OnceLock;
    use tauri_winrt_notification::{IconCrop, Toast, ToastDismissalReason};

    const APP_ID: &str = "io.github.aandrew-me.ytdn"; // Matches Packager.toml.

    static REGISTRATION: OnceLock<std::io::Result<()>> = OnceLock::new();
    // Register per user so unpackaged builds also have a name in Notification Center.
    REGISTRATION
        .get_or_init(|| {
            let output = std::process::Command::new("reg.exe")
                .args([
                    "add",
                    &format!(r"HKCU\Software\Classes\AppUserModelId\{APP_ID}"),
                    "/v",
                    "DisplayName",
                    "/t",
                    "REG_SZ",
                    "/d",
                    APP_DISPLAY_NAME,
                    "/f",
                ])
                .creation_flags(0x0800_0000)
                .output()?;
            if !output.status.success() {
                return Err(std::io::Error::other(format!(
                    "Could not register the Windows notification sender: {}",
                    String::from_utf8_lossy(&output.stderr).trim(),
                )));
            }
            Ok(())
        })
        .as_ref()?;

    let mut toast = Toast::new(APP_ID).title(APP_DISPLAY_NAME).text1(body);
    if let Some(icon) = icon {
        toast = toast.icon(icon, IconCrop::Square, "Video thumbnail");
    }

    let (events, response) = std::sync::mpsc::channel();
    let activation = events.clone();
    toast
        .add_button(action_label, "reveal")
        .on_activated(move |_| {
            let _ = activation.send(true);
            Ok(())
        })
        .on_dismissed(move |reason| {
            // A banner that times out can still be clicked in Notification Center.
            if reason != Some(ToastDismissalReason::TimedOut) {
                let _ = events.send(false);
            }
            Ok(())
        })
        .show()?;
    if response.recv_timeout(std::time::Duration::from_secs(3600)) == Ok(true) {
        reveal(path);
    }
    Ok(())
}

#[cfg(unix)]
fn show_native(
    body: &str,
    icon: Option<&Path>,
    action_label: &str,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use notify_rust::{Notification, NotificationResponse};

    let mut notification = Notification::new();
    notification
        .appname(APP_DISPLAY_NAME)
        .summary(APP_DISPLAY_NAME)
        .body(body);
    #[cfg(not(target_os = "macos"))]
    notification.action("default", action_label);
    notification.action("reveal", action_label);

    if let Some(icon) = icon.and_then(Path::to_str) {
        // macOS keeps the native app icon and shows the thumbnail as a content image.
        #[cfg(target_os = "macos")]
        notification.image_path(icon);
        #[cfg(not(target_os = "macos"))]
        notification.icon(icon);
    }

    notification
        .show()?
        .wait_for_response(|response: &NotificationResponse| {
            if response.is_default_action()
                || matches!(response, NotificationResponse::Action(action) if action == "reveal")
            {
                reveal(path);
            }
        })?;
    Ok(())
}

fn reveal(path: &Path) {
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    if path.is_file() && select_file_on_desktop(path).is_ok() {
        return;
    }

    // If the user moved or deleted the file since downloading, try its containing folder.
    let target = if !path.exists() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    if let Err(err) = reveal_in_file_manager(target) {
        eprintln!("Could not reveal {}: {err}", target.display());
    }
}

#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
fn select_file_on_desktop(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use gpui_kit::http_client::Url;
    use zbus::blocking::{Connection, Proxy};

    let uri = Url::from_file_path(std::path::absolute(path)?)
        .map_err(|_| std::io::Error::other("Could not create a file URI"))?;
    let bus = Connection::session()?;
    let manager = Proxy::new(
        &bus,
        "org.freedesktop.FileManager1",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
    )?;
    let items = [uri.as_str()];
    manager.call::<_, _, ()>("ShowItems", &(items.as_slice(), ""))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::thumbnail_icon;

    #[test]
    fn converts_thumbnail_to_a_small_png() {
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(640, 360)
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();

        let icon = thumbnail_icon(jpeg.into_inner()).unwrap();
        assert_eq!(image::image_dimensions(icon.path()).unwrap(), (256, 144));
    }

    #[test]
    fn ignores_non_image_responses() {
        assert!(thumbnail_icon(b"<html>Not found</html>".to_vec()).is_none());
    }
}
