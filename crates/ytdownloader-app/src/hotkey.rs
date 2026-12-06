//! Cross-platform OS global hotkey registration and event forwarding
//! (`../ytDownloader/main.js` `useGlobalHotkey` equivalent).
//!
//! - Windows uses Win32 `RegisterHotKey` on the main UI thread's message loop.
//! - macOS uses Carbon `RegisterEventHotKey` on the main UI thread.
//! - Linux/BSD uses X11 `GrabKey` via `x11rb`.

use std::str::FromStr;
use std::sync::{Mutex, Once};

use async_channel::{Receiver, Sender};
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use ytdownloader_core::config::default_hotkey_accelerator;

static EVENT_HANDLER_INIT: Once = Once::new();
static EVENT_SINK: Mutex<Option<Sender<u32>>> = Mutex::new(None);

fn emit_pressed_id(id: u32) {
    if let Ok(guard) = EVENT_SINK.lock()
        && let Some(tx) = guard.as_ref()
    {
        let _ = tx.send_blocking(id);
    }
}

fn should_emit_event(event: GlobalHotKeyEvent) -> Option<u32> {
    (event.state == HotKeyState::Pressed).then_some(event.id)
}

fn install_global_event_handler(tx: Sender<u32>) {
    if let Ok(mut guard) = EVENT_SINK.lock() {
        *guard = Some(tx);
    }
    EVENT_HANDLER_INIT.call_once(|| {
        GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
            if let Some(id) = should_emit_event(event) {
                emit_pressed_id(id);
            }
        }));
    });
}

/// Parses an accelerator string (`Ctrl+Shift+D`, `Cmd+Shift+D`, Electron aliases like `Return` / `Plus`).
pub fn parse_accelerator(raw: &str) -> Result<HotKey, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Hotkey accelerator cannot be empty".into());
    }

    // Handle literal `+` key saved either as `"+"` / `"Ctrl++"` or Electron's `"Plus"`.
    let replaced_trailing_plus;
    let base = if trimmed == "+" {
        "Equal"
    } else if let Some(prefix) = trimmed.strip_suffix("++") {
        replaced_trailing_plus = format!("{prefix}+Equal");
        &replaced_trailing_plus
    } else {
        trimmed
    };

    let normalized = base
        .split('+')
        .map(|part| {
            let token = part.trim();
            if token.eq_ignore_ascii_case("return") {
                "Enter"
            } else if token.eq_ignore_ascii_case("plus") {
                "Equal"
            } else {
                token
            }
        })
        .collect::<Vec<_>>()
        .join("+");

    HotKey::from_str(&normalized).map_err(|err| format!("Invalid hotkey '{raw}': {err}"))
}

fn effective_accelerator(accelerator: &str) -> String {
    let trimmed = accelerator.trim();
    if trimmed.is_empty() {
        default_hotkey_accelerator()
    } else {
        trimmed.to_string()
    }
}

/// Main-thread owner of the OS global shortcut registration.
///
/// Must be constructed and mutated on the GPUI main UI thread so Win32 `WM_HOTKEY` and macOS
/// Carbon event handlers attach to the active UI event loop.
pub struct HotkeyController {
    manager: Option<GlobalHotKeyManager>,
    registered: Option<(String, HotKey)>,
    paused: bool,
}

impl HotkeyController {
    /// Creates the hotkey controller and returns `(controller, pressed_id_rx)`.
    ///
    /// No OS hotkey manager is allocated until [`Self::sync`] registers an enabled shortcut.
    pub fn new() -> (Self, Receiver<u32>) {
        let (tx, rx) = async_channel::unbounded();
        install_global_event_handler(tx);
        (
            Self {
                manager: None,
                registered: None,
                paused: false,
            },
            rx,
        )
    }

    /// Synchronizes OS registration with `(enabled, accelerator)`.
    ///
    /// Returns `Ok(Some(accel))` when a shortcut was newly registered, `Ok(None)` when
    /// unchanged or unregistered, or `Err(msg)` if parsing or OS registration failed.
    pub fn sync(&mut self, enabled: bool, accelerator: &str) -> Result<Option<String>, String> {
        if !enabled || self.paused {
            self.unregister_current();
            return Ok(None);
        }

        let resolved = effective_accelerator(accelerator);
        let hotkey = parse_accelerator(&resolved)?;

        if self
            .registered
            .as_ref()
            .is_some_and(|(_, existing)| *existing == hotkey)
        {
            return Ok(None);
        }

        self.unregister_current();

        // shortcut: global-hotkey uses X11 XGrabKey on Linux/BSD; pure Wayland without X11/XWayland
        // cannot grab global keys without XDG GlobalShortcuts portal.
        #[cfg(any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        if std::env::var("DISPLAY").map(|d| d.is_empty()).unwrap_or(true) {
            return Err(
                "Global hotkey on Linux/BSD requires an X11 display (DISPLAY is not set)".into(),
            );
        }

        if self.manager.is_none() {
            let mgr = GlobalHotKeyManager::new()
                .map_err(|err| format!("Failed to initialize global hotkey manager: {err}"))?;
            self.manager = Some(mgr);
        }

        if let Some(mgr) = &self.manager {
            mgr.register(hotkey)
                .map_err(|err| format!("Failed to register global hotkey '{resolved}': {err}"))?;
            self.registered = Some((resolved.clone(), hotkey));
        }
        Ok(Some(resolved))
    }

    /// Temporarily unregisters while the Preferences shortcut recorder is capturing keys, then
    /// restores registration when unpaused.
    pub fn set_paused(
        &mut self,
        paused: bool,
        enabled: bool,
        accelerator: &str,
    ) -> Result<Option<String>, String> {
        self.paused = paused;
        self.sync(enabled, accelerator)
    }

    /// Returns `true` if `id` matches the currently active, unpaused shortcut.
    pub fn is_active_id(&self, id: u32) -> bool {
        !self.paused && self.registered.as_ref().is_some_and(|(_, hk)| hk.id() == id)
    }

    fn unregister_current(&mut self) {
        if let Some((_, hk)) = self.registered.take()
            && let Some(mgr) = &self.manager
        {
            let _ = mgr.unregister(hk);
        }
    }

    /// Unregisters any active shortcut and tears down the OS manager immediately.
    pub fn shutdown(&mut self) {
        self.unregister_current();
        self.manager = None;
        if let Ok(mut guard) = EVENT_SINK.lock() {
            *guard = None;
        }
    }
}

impl Drop for HotkeyController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use global_hotkey::hotkey::{Code, Modifiers};

    #[test]
    fn parses_standard_and_electron_alias_accelerators() {
        let ctrl_shift_d = parse_accelerator("Ctrl+Shift+D").unwrap();
        assert_eq!(ctrl_shift_d.mods, Modifiers::CONTROL | Modifiers::SHIFT);
        assert_eq!(ctrl_shift_d.key, Code::KeyD);

        let cmd_shift_d = parse_accelerator("Cmd+Shift+D").unwrap();
        assert_eq!(cmd_shift_d.mods, Modifiers::META | Modifiers::SHIFT);
        assert_eq!(cmd_shift_d.key, Code::KeyD);

        let super_alt_k = parse_accelerator("Super+Alt+K").unwrap();
        assert_eq!(super_alt_k.mods, Modifiers::META | Modifiers::ALT);
        assert_eq!(super_alt_k.key, Code::KeyK);

        let ctrl_return = parse_accelerator("Ctrl+Return").unwrap();
        assert_eq!(ctrl_return.mods, Modifiers::CONTROL);
        assert_eq!(ctrl_return.key, Code::Enter);

        let ctrl_plus = parse_accelerator("Ctrl+Plus").unwrap();
        assert_eq!(ctrl_plus.mods, Modifiers::CONTROL);
        assert_eq!(ctrl_plus.key, Code::Equal);

        let ctrl_shift_raw_plus = parse_accelerator("Ctrl+Shift++").unwrap();
        assert_eq!(ctrl_shift_raw_plus.mods, Modifiers::CONTROL | Modifiers::SHIFT);
        assert_eq!(ctrl_shift_raw_plus.key, Code::Equal);

        let f9 = parse_accelerator("F9").unwrap();
        assert_eq!(f9.mods, Modifiers::empty());
        assert_eq!(f9.key, Code::F9);

        let cmd_or_ctrl = parse_accelerator("CommandOrControl+Space").unwrap();
        assert_eq!(cmd_or_ctrl.key, Code::Space);
    }

    #[test]
    fn rejects_empty_or_incomplete_accelerators() {
        assert!(parse_accelerator("").is_err());
        assert!(parse_accelerator("   ").is_err());
        assert!(parse_accelerator("Ctrl+Shift").is_err());
        assert!(parse_accelerator("Ctrl+NotARealKeyName").is_err());
    }

    #[test]
    fn emits_only_pressed_hotkey_events() {
        let pressed = GlobalHotKeyEvent {
            id: 42,
            state: HotKeyState::Pressed,
        };
        let released = GlobalHotKeyEvent {
            id: 42,
            state: HotKeyState::Released,
        };
        assert_eq!(should_emit_event(pressed), Some(42));
        assert_eq!(should_emit_event(released), None);
    }

    #[test]
    fn effective_accelerator_falls_back_to_platform_default() {
        assert_eq!(effective_accelerator(""), default_hotkey_accelerator());
        assert_eq!(effective_accelerator("   "), default_hotkey_accelerator());
        assert_eq!(effective_accelerator(" Ctrl+Alt+Y "), "Ctrl+Alt+Y");
    }

    #[test]
    fn active_id_respects_registered_hotkey_and_paused_flag() {
        let hk = parse_accelerator("Ctrl+Shift+D").unwrap();
        let mut ctrl = HotkeyController {
            manager: None,
            registered: Some(("Ctrl+Shift+D".into(), hk)),
            paused: false,
        };
        assert!(ctrl.is_active_id(hk.id()));
        assert!(!ctrl.is_active_id(hk.id().wrapping_add(1)));

        ctrl.paused = true;
        assert!(!ctrl.is_active_id(hk.id()));
    }
}
