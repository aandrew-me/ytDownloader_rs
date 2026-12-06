//! Mirrors media download progress in the desktop's taskbar or Dock.

use gpui_kit::Window;

// cargo-packager names the Linux desktop entry after the main binary.
pub(crate) const DESKTOP_APP_ID: &str = "ytdownloader-rs";

/// Each running download or playlist job contributes equally to the indicator.
pub(crate) fn average_percent(percents: impl Iterator<Item = f32>) -> Option<u8> {
    let (sum, count) = percents.fold((0.0, 0), |(sum, count), percent| {
        let percent = if percent.is_finite() { percent } else { 0.0 };
        (sum + percent.clamp(0.0, 100.0), count + 1)
    });
    (count > 0).then(|| (sum / count as f32).round() as u8)
}

#[derive(Default)]
pub(crate) struct TaskbarProgress {
    percent: Option<u8>,
    backend: platform::Backend,
}

impl TaskbarProgress {
    pub(crate) fn update(&mut self, window: &Window, percent: Option<u8>) {
        if self.percent != percent && self.backend.set(window, percent) {
            self.percent = percent;
        }
    }

    pub(crate) fn reapply(&mut self, window: &Window) {
        if self.percent.is_some() {
            self.backend.set(window, self.percent);
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{ITaskbarList3, TBPF_NOPROGRESS, TaskbarList};

    #[derive(Default)]
    pub(super) struct Backend(Option<ITaskbarList3>);

    impl Backend {
        pub(super) fn set(&mut self, window: &Window, percent: Option<u8>) -> bool {
            let Ok(handle) = HasWindowHandle::window_handle(window) else {
                return false;
            };
            let RawWindowHandle::Win32(handle) = handle.as_raw() else {
                return false;
            };
            let hwnd = HWND(handle.hwnd.get() as *mut _);

            // SAFETY: GPUI initializes OLE on this UI thread, and the borrowed window
            // handle is live for the duration of these calls.
            unsafe {
                if self.0.is_none() {
                    let Ok(taskbar) = CoCreateInstance::<_, ITaskbarList3>(
                        &TaskbarList,
                        None,
                        CLSCTX_INPROC_SERVER,
                    ) else {
                        return false;
                    };
                    if taskbar.HrInit().is_err() {
                        return false;
                    }
                    self.0 = Some(taskbar);
                }
                let Some(taskbar) = &self.0 else {
                    return false;
                };
                let result = match percent {
                    Some(value) => taskbar.SetProgressValue(hwnd, u64::from(value), 100),
                    None => taskbar.SetProgressState(hwnd, TBPF_NOPROGRESS),
                };
                if result.is_err() {
                    self.0 = None;
                }
                result.is_ok()
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::Window;
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::{NSApplication, NSImageView, NSProgressIndicator};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    #[derive(Default)]
    pub(super) struct Backend(Option<Retained<NSProgressIndicator>>);

    impl Backend {
        pub(super) fn set(&mut self, _: &Window, percent: Option<u8>) -> bool {
            let Some(mtm) = MainThreadMarker::new() else {
                return false;
            };
            let app = NSApplication::sharedApplication(mtm);
            let tile = app.dockTile();
            if let Some(percent) = percent {
                let progress = self.0.get_or_insert_with(|| {
                    let size = tile.size();
                    let icon = NSImageView::initWithFrame(
                        mtm.alloc(),
                        NSRect::new(NSPoint::new(0.0, 0.0), size),
                    );
                    let image = app.applicationIconImage();
                    icon.setImage(image.as_deref());
                    let progress = NSProgressIndicator::initWithFrame(
                        mtm.alloc(),
                        NSRect::new(
                            NSPoint::new(size.width * 0.15, size.height * 0.12),
                            NSSize::new(size.width * 0.7, 10.0),
                        ),
                    );
                    progress.setIndeterminate(false);
                    progress.setMaxValue(100.0);
                    icon.addSubview(&progress);
                    tile.setContentView(Some(&icon));
                    progress
                });
                progress.setDoubleValue(f64::from(percent));
            } else {
                tile.setContentView(None);
                self.0 = None;
            }
            tile.display();
            true
        }
    }
}

#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
mod platform {
    use super::{DESKTOP_APP_ID, Window};
    use std::collections::HashMap;
    use zbus::{blocking::Connection, zvariant::Value};

    #[derive(Default)]
    pub(super) struct Backend(Option<async_channel::Sender<Option<u8>>>);

    impl Backend {
        pub(super) fn set(&mut self, _: &Window, percent: Option<u8>) -> bool {
            let sender = self.0.get_or_insert_with(|| {
                let (sender, receiver) = async_channel::unbounded();
                // Opening the session bus and emitting signals can block; keep them off the UI thread.
                std::thread::spawn(move || publish(receiver));
                sender
            });
            // A missing session bus or a launcher without Unity support is normal.
            let _ = sender.try_send(percent);
            true
        }
    }

    fn publish(receiver: async_channel::Receiver<Option<u8>>) {
        let Ok(bus) = Connection::session() else {
            return;
        };
        let app_uri = format!("application://{DESKTOP_APP_ID}.desktop");
        let emit = |percent: Option<u8>| {
            let properties = HashMap::from([
                ("progress-visible", Value::from(percent.is_some())),
                (
                    "progress",
                    Value::from(f64::from(percent.unwrap_or(0)) / 100.0),
                ),
            ]);
            bus.emit_signal(
                None::<&str>,
                "/com/canonical/Unity/LauncherEntry/ytdl_app",
                "com.canonical.Unity.LauncherEntry",
                "Update",
                &(app_uri.as_str(), properties),
            )
        };

        let mut visible = false;
        while let Ok(mut percent) = receiver.recv_blocking() {
            while let Ok(latest) = receiver.try_recv() {
                percent = latest;
            }
            if emit(percent).is_err() {
                return;
            }
            visible = percent.is_some();
        }
        if visible {
            let _ = emit(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::average_percent;

    #[test]
    fn distinguishes_idle_from_a_download_starting_at_zero() {
        assert_eq!(average_percent(std::iter::empty()), None);
        assert_eq!(average_percent([0.0].into_iter()), Some(0));
    }

    #[test]
    fn combines_concurrent_progress_and_bounds_percentages() {
        assert_eq!(average_percent([51.0, 60.0].into_iter()), Some(56));
        assert_eq!(average_percent([-10.0, 110.0].into_iter()), Some(50));
        assert_eq!(average_percent([f32::NAN, 40.0].into_iter()), Some(20));
    }
}
