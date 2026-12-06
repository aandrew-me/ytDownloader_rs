//! Cross-platform system tray icon, context menu, and window show/hide helpers
//! (`../ytDownloader/main.js` `createTray()` equivalent).
//!
//! Architecture notes for maintainers:
//! - **Tray backend (`tray-icon` + `tray_icon::menu`)**:
//!   - Windows uses Win32 `Shell_NotifyIconW` and handles `TaskbarCreated` restarts internally.
//!   - macOS uses AppKit `NSStatusBar`/`NSMenu`, which **must** be created and mutated on the
//!     main UI thread (`MainThreadMarker`), not a background thread.
//!   - Linux/BSD uses the `ksni` feature (pure-Rust D-Bus `StatusNotifierItem` + `dbusmenu`) so
//!     no GTK or `libappindicator` runtime `.so` dependencies are required; `ksni` spawns its
//!     own D-Bus worker thread internally.
//! - **Event handlers**: `tray_icon::TrayIconEvent::set_event_handler` stores its callback in a
//!   process-wide `OnceLock`, so we install the global handlers once via `Once` and forward into
//!   a replaceable `Mutex<Option<Sender<TrayAction>>>`.
//! - **Window hide/show vs. Wayland close-and-reopen**:
//!   - Windows (`SW_HIDE`/`SW_RESTORE`), macOS (`NSWindow::orderOut:`/`makeKeyAndOrderFront:`),
//!     and Linux X11 (`unmap_window`/`map_window`) hide the existing window in-place, preserving
//!     active view state.
//!   - Linux Wayland does not let clients arbitrarily unmap/remap or focus an existing
//!     `xdg_toplevel` via `RawWindowHandle`. Instead, `main.rs` sets `QuitMode::Explicit`, lets
//!     `on_window_should_close` close the Wayland window (`CloseBehavior::CloseKeepAlive`), and
//!     reopens `MainShell` on tray activation.

use std::io::Cursor;
use std::sync::{Arc, Mutex, Once};

use async_channel::{Receiver, Sender};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use ytdownloader_core::i18n::Translations;

const TRAY_ICON_PNG: &[u8] = include_bytes!("../assets/images/icon.png");
const TRAY_ID: &str = "ytdownloader-tray";
/// Stable Windows taskbar pinning/overflow identity (see `TrayIconBuilder::with_guid`).
const TRAY_GUID_WINDOWS: u128 = 0x7974_446f_776e_6c6f_6164_6572_5472_6179;
/// Stable macOS menu bar autosave key (see `TrayIconBuilder::with_autosave_name`).
const TRAY_AUTOSAVE_MACOS: &str = "io.github.aandrew-me.ytdownloader.tray";

const MENU_ID_OPEN: &str = "tray.open";
const MENU_ID_PASTE: &str = "tray.paste";
const MENU_ID_PLAYLIST: &str = "tray.playlist";
const MENU_ID_QUIT: &str = "tray.quit";

static EVENT_HANDLERS_INIT: Once = Once::new();
static EVENT_SINK: Mutex<Option<Sender<TrayAction>>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    PasteVideoLink,
    OpenPlaylist,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayLabels {
    pub open_app: String,
    pub paste_video_link: String,
    pub download_playlist: String,
    pub quit: String,
}

impl TrayLabels {
    pub fn from_translations(tr: &Translations) -> Self {
        Self {
            open_app: tr.t_or("openApp", "Open app").to_string(),
            paste_video_link: tr.t_or("pasteVideoLink", "Paste video link").to_string(),
            download_playlist: tr
                .t_or("downloadPlaylistButton", "Download playlist")
                .to_string(),
            quit: tr.t_or("quit", "Quit").to_string(),
        }
    }
}

/// Platform-native handle extracted from a live GPUI `Window`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeWindow {
    Win32(isize),
    /// `gpui_macos::MacWindow::window_handle` yields an `AppKitWindowHandle` pointing to the
    /// root `NSView`, not the owning `NSWindow`.
    MacView(usize),
    X11(u32),
    Wayland,
}

impl NativeWindow {
    /// Extracts a `NativeWindow` from `window`, returning `None` for headless/test windows.
    pub fn from_window(window: &gpui_kit::Window) -> Option<Self> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(h) => Some(Self::Win32(h.hwnd.get())),
            RawWindowHandle::AppKit(h) => Some(Self::MacView(h.ns_view.as_ptr() as usize)),
            RawWindowHandle::Xcb(h) => Some(Self::X11(h.window.get())),
            // `c_ulong` is `u32` on Windows and `u64` on 64-bit Unix, so `try_from` is needed there.
            #[allow(clippy::useless_conversion)]
            RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok().map(Self::X11),
            RawWindowHandle::Wayland(_) => Some(Self::Wayland),
            _ => None,
        }
    }

    /// Returns `true` when the platform supports hiding and restoring the existing window
    /// without destroying it.
    pub fn can_hide_in_place(self) -> bool {
        !matches!(self, Self::Wayland)
    }
}

/// Decision for `Window::on_window_should_close`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseBehavior {
    /// Hide the existing window and keep it alive (`on_window_should_close` returns `false`).
    HideInPlace(NativeWindow),
    /// Destroy the window while keeping the process and tray alive (`QuitMode::Explicit`).
    CloseKeepAlive,
    /// Terminate the application.
    QuitApp,
}

/// Determines how closing the main window should behave given quit state, user preference,
/// and the active platform window backend.
pub fn close_behavior(
    is_quitting: bool,
    close_to_tray: bool,
    native: Option<NativeWindow>,
) -> CloseBehavior {
    if is_quitting || !close_to_tray {
        return CloseBehavior::QuitApp;
    }
    match native {
        Some(w) if w.can_hide_in_place() => CloseBehavior::HideInPlace(w),
        Some(NativeWindow::Wayland) => CloseBehavior::CloseKeepAlive,
        _ => CloseBehavior::QuitApp,
    }
}

fn map_tray_icon_event(event: &TrayIconEvent) -> Option<TrayAction> {
    match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
        | TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => Some(TrayAction::ShowWindow),
        _ => None,
    }
}

fn map_menu_id(id: &MenuId) -> Option<TrayAction> {
    match id.0.as_str() {
        MENU_ID_OPEN => Some(TrayAction::ShowWindow),
        MENU_ID_PASTE => Some(TrayAction::PasteVideoLink),
        MENU_ID_PLAYLIST => Some(TrayAction::OpenPlaylist),
        MENU_ID_QUIT => Some(TrayAction::Quit),
        _ => None,
    }
}

fn emit_action(action: TrayAction) {
    if let Ok(guard) = EVENT_SINK.lock()
        && let Some(tx) = guard.as_ref()
    {
        let _ = tx.send_blocking(action);
    }
}

/// Queues a [`TrayAction::ShowWindow`] event on the active tray channel (e.g. macOS Dock reopen).
pub fn request_show_window() {
    emit_action(TrayAction::ShowWindow);
}

fn install_global_event_handlers(tx: Sender<TrayAction>) {
    if let Ok(mut guard) = EVENT_SINK.lock() {
        *guard = Some(tx);
    }
    EVENT_HANDLERS_INIT.call_once(|| {
        TrayIconEvent::set_event_handler(Some(|event| {
            if let Some(action) = map_tray_icon_event(&event) {
                emit_action(action);
            }
        }));
        MenuEvent::set_event_handler(Some(Arc::new(|event: MenuEvent| {
            if let Some(action) = map_menu_id(&event.id) {
                emit_action(action);
            }
        })));
    });
}

fn decode_png_rgba(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    // Normalize palette, grayscale, low-bit-depth, and 16-bit PNGs into 8-bit RGBA.
    decoder.set_transformations(
        png::Transformations::STRIP_16
            | png::Transformations::EXPAND
            | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().ok()?;
    let buf_len = reader.output_buffer_size()?;
    let mut buf = vec![0; buf_len];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());

    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[0], px[0], px[1]])
            .collect(),
        png::ColorType::Grayscale => buf
            .into_iter()
            .flat_map(|g| [g, g, g, 255])
            .collect(),
        png::ColorType::Indexed => return None,
    };

    Some((rgba, info.width, info.height))
}

fn load_tray_icon() -> Option<Icon> {
    let (rgba, width, height) = decode_png_rgba(TRAY_ICON_PNG)?;
    Icon::from_rgba(rgba, width, height).ok()
}

struct TrayMenuItems {
    open: MenuItem,
    paste: MenuItem,
    playlist: MenuItem,
    quit: MenuItem,
}

impl TrayMenuItems {
    fn set_labels(&self, labels: &TrayLabels) {
        self.open.set_text(&labels.open_app);
        self.paste.set_text(&labels.paste_video_link);
        self.playlist.set_text(&labels.download_playlist);
        self.quit.set_text(&labels.quit);
    }
}

/// Main-thread owner of the OS system tray icon and localized context menu.
///
/// Must be constructed and mutated on the GPUI main UI thread so AppKit (`NSStatusBar`) and
/// Win32 message dispatch work properly.
pub struct TrayController {
    tray: Option<TrayIcon>,
    items: Option<TrayMenuItems>,
    labels: TrayLabels,
}

impl TrayController {
    /// Creates the tray controller and returns `(controller, actions_rx)`.
    ///
    /// When `initial_enabled` is `false`, no OS tray icon or D-Bus registration is created
    /// until [`Self::set_enabled`] is called with `true`.
    pub fn new(initial_enabled: bool, initial_labels: TrayLabels) -> (Self, Receiver<TrayAction>) {
        let (tx, rx) = async_channel::unbounded();
        install_global_event_handlers(tx);

        let mut controller = Self {
            tray: None,
            items: None,
            labels: initial_labels.clone(),
        };
        if initial_enabled {
            controller.set_enabled(true, initial_labels);
        }
        (controller, rx)
    }

    /// Shows or hides the tray icon and updates its menu labels when enabled.
    pub fn set_enabled(&mut self, enabled: bool, labels: TrayLabels) {
        if !enabled {
            self.tray = None;
            self.items = None;
            self.labels = labels;
            return;
        }

        if self.tray.is_some() {
            if self.labels != labels {
                if let Some(items) = &self.items {
                    items.set_labels(&labels);
                }
                self.labels = labels;
            }
            return;
        }

        let open = MenuItem::with_id(MENU_ID_OPEN, &labels.open_app, true, None);
        let paste = MenuItem::with_id(MENU_ID_PASTE, &labels.paste_video_link, true, None);
        let playlist = MenuItem::with_id(MENU_ID_PLAYLIST, &labels.download_playlist, true, None);
        let sep = PredefinedMenuItem::separator();
        let quit = MenuItem::with_id(MENU_ID_QUIT, &labels.quit, true, None);

        let Ok(menu) = Menu::with_items(&[&open, &paste, &playlist, &sep, &quit]) else {
            return;
        };

        let mut builder = TrayIconBuilder::new()
            .with_id(TRAY_ID)
            .with_menu(Box::new(menu))
            .with_tooltip(crate::APP_DISPLAY_NAME)
            // Left click activates/restores the app window; right click opens the context menu.
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .with_guid(TRAY_GUID_WINDOWS)
            .with_autosave_name(TRAY_AUTOSAVE_MACOS);
        if let Some(icon) = load_tray_icon() {
            builder = builder.with_icon(icon);
        }

        if let Ok(tray) = builder.build() {
            self.tray = Some(tray);
            self.items = Some(TrayMenuItems {
                open,
                paste,
                playlist,
                quit,
            });
            self.labels = labels;
        }
    }

    /// Removes the OS tray icon immediately.
    pub fn shutdown(&mut self) {
        self.tray = None;
        self.items = None;
        if let Ok(mut guard) = EVENT_SINK.lock() {
            *guard = None;
        }
    }
}

impl Drop for TrayController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Hides the native window in-place on platforms that support it (`Win32`, `MacView`, `X11`).
pub fn hide_window(native: NativeWindow) {
    #[cfg(windows)]
    if let NativeWindow::Win32(hwnd) = native {
        use std::ffi::c_void;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};

        unsafe {
            let _ = ShowWindow(HWND(hwnd as *mut c_void), SW_HIDE);
        }
    }

    #[cfg(target_os = "macos")]
    if let NativeWindow::MacView(ns_view) = native {
        use std::ffi::c_void;
        use std::ptr::NonNull;
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSView;

        if MainThreadMarker::new().is_some()
            && let Some(ptr) = NonNull::new(ns_view as *mut c_void)
        {
            // `ns_view` is borrowed from the live GPUI `MacWindow` on the main thread.
            let view: &NSView = unsafe { ptr.cast::<NSView>().as_ref() };
            if let Some(win) = view.window() {
                win.orderOut(None);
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
    if let NativeWindow::X11(win_id) = native {
        use x11rb::connection::Connection as _;
        use x11rb::protocol::xproto::ConnectionExt as _;

        // gpui-pre-linux's `X11Client` handles `UnmapNotify` by updating `is_mapped = false`
        // without closing or destroying the window.
        if let Ok((conn, _)) = x11rb::connect(None) {
            let _ = conn.unmap_window(win_id);
            let _ = conn.flush();
        }
    }

    #[cfg(not(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    )))]
    let _ = native;
}

/// Restores and focuses a hidden/minimized native window (`Win32`, `MacView`, `X11`).
/// Call `window.activate_window()` alongside this so GPUI also updates focus state.
pub fn show_and_focus_window(native: NativeWindow) {
    #[cfg(windows)]
    if let NativeWindow::Win32(hwnd) = native {
        use std::ffi::c_void;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
        };

        unsafe {
            let h = HWND(hwnd as *mut c_void);
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            } else {
                let _ = ShowWindow(h, SW_SHOW);
            }
            let _ = SetForegroundWindow(h);
        }
    }

    #[cfg(target_os = "macos")]
    if let NativeWindow::MacView(ns_view) = native {
        use std::ffi::c_void;
        use std::ptr::NonNull;
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSApplication, NSView};

        if let Some(mtm) = MainThreadMarker::new()
            && let Some(ptr) = NonNull::new(ns_view as *mut c_void)
        {
            let view: &NSView = unsafe { ptr.cast::<NSView>().as_ref() };
            if let Some(win) = view.window() {
                if win.isMiniaturized() {
                    win.deminiaturize(None);
                }
                win.makeKeyAndOrderFront(None);
                NSApplication::sharedApplication(mtm).activate();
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
    if let NativeWindow::X11(win_id) = native {
        use x11rb::connection::Connection as _;
        use x11rb::protocol::xproto::ConnectionExt as _;

        if let Ok((conn, _)) = x11rb::connect(None) {
            let _ = conn.map_window(win_id);
            let _ = conn.flush();
        }
    }

    #[cfg(not(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    )))]
    let _ = native;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tray_icon::TrayIconId;
    use tray_icon::dpi::PhysicalPosition;

    #[test]
    fn close_behavior_respects_platform_capabilities_and_quit_flag() {
        assert_eq!(
            close_behavior(false, true, Some(NativeWindow::Win32(42))),
            CloseBehavior::HideInPlace(NativeWindow::Win32(42))
        );
        assert_eq!(
            close_behavior(false, true, Some(NativeWindow::MacView(99))),
            CloseBehavior::HideInPlace(NativeWindow::MacView(99))
        );
        assert_eq!(
            close_behavior(false, true, Some(NativeWindow::X11(7))),
            CloseBehavior::HideInPlace(NativeWindow::X11(7))
        );
        assert_eq!(
            close_behavior(false, true, Some(NativeWindow::Wayland)),
            CloseBehavior::CloseKeepAlive
        );
        assert_eq!(
            close_behavior(true, true, Some(NativeWindow::Win32(42))),
            CloseBehavior::QuitApp
        );
        assert_eq!(
            close_behavior(false, false, Some(NativeWindow::Wayland)),
            CloseBehavior::QuitApp
        );
        assert_eq!(close_behavior(false, true, None), CloseBehavior::QuitApp);
    }

    #[test]
    fn builds_tray_labels_from_translations() {
        let tr = Translations::load("en");
        let labels = TrayLabels::from_translations(&tr);
        assert_eq!(labels.open_app, "Open app");
        assert_eq!(labels.paste_video_link, "Paste video link");
        assert_eq!(labels.download_playlist, "Download playlist");
        assert_eq!(labels.quit, "Quit");
    }

    #[test]
    fn decodes_embedded_png_tray_icon() {
        let (rgba, width, height) = decode_png_rgba(TRAY_ICON_PNG).expect("valid PNG icon");
        assert!(width > 0 && height > 0);
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        assert!(Icon::from_rgba(rgba, width, height).is_ok());
    }

    #[test]
    fn maps_menu_ids_and_left_click_events() {
        assert_eq!(
            map_menu_id(&MenuId::new(MENU_ID_OPEN)),
            Some(TrayAction::ShowWindow)
        );
        assert_eq!(
            map_menu_id(&MenuId::new(MENU_ID_PASTE)),
            Some(TrayAction::PasteVideoLink)
        );
        assert_eq!(
            map_menu_id(&MenuId::new(MENU_ID_PLAYLIST)),
            Some(TrayAction::OpenPlaylist)
        );
        assert_eq!(
            map_menu_id(&MenuId::new(MENU_ID_QUIT)),
            Some(TrayAction::Quit)
        );
        assert_eq!(map_menu_id(&MenuId::new("unknown")), None);

        let left_up = TrayIconEvent::Click {
            id: TrayIconId::new(TRAY_ID),
            position: PhysicalPosition::default(),
            rect: Default::default(),
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
        };
        let left_down = TrayIconEvent::Click {
            id: TrayIconId::new(TRAY_ID),
            position: PhysicalPosition::default(),
            rect: Default::default(),
            button: MouseButton::Left,
            button_state: MouseButtonState::Down,
        };
        let right_up = TrayIconEvent::Click {
            id: TrayIconId::new(TRAY_ID),
            position: PhysicalPosition::default(),
            rect: Default::default(),
            button: MouseButton::Right,
            button_state: MouseButtonState::Up,
        };
        assert_eq!(map_tray_icon_event(&left_up), Some(TrayAction::ShowWindow));
        assert_eq!(map_tray_icon_event(&left_down), None);
        assert_eq!(map_tray_icon_event(&right_up), None);
    }
}
