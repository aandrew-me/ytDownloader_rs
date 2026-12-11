//! ytDownloader color themes and cross-platform window materials.

use std::time::Duration;

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, WindowBackgroundAppearance, px, rgb};

/// The window material painted behind a theme's translucent surfaces.
///
/// Windows 11 renders native Mica/Mica Alt materials. Other platforms use
/// blur where available and a stronger tint when only transparency is supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backdrop {
    #[default]
    None,
    Mica,
    MicaAlt,
    Acrylic,
}

impl Backdrop {
    pub fn is_enabled(self) -> bool {
        !matches!(self, Backdrop::None)
    }

    /// Resolves this material to the window background appearance understood
    /// by GPUI.
    pub fn appearance(self) -> WindowBackgroundAppearance {
        match self {
            Backdrop::None => WindowBackgroundAppearance::Opaque,
            Backdrop::Acrylic => {
                #[cfg(target_os = "windows")]
                if windows_build_number().unwrap_or(0) < 17763 {
                    return WindowBackgroundAppearance::Opaque;
                }
                WindowBackgroundAppearance::Blurred
            }
            Backdrop::Mica | Backdrop::MicaAlt => {
                #[cfg(target_os = "windows")]
                {
                    // DWMWA_SYSTEMBACKDROP_TYPE (Mica) needs Windows 11 22H2.
                    // Older builds fall back to Win10's Acrylic blur, and
                    // anything below 1809 stays opaque.
                    let build = windows_build_number().unwrap_or(0);
                    if build >= 22621 {
                        if matches!(self, Backdrop::MicaAlt) {
                            WindowBackgroundAppearance::MicaAltBackdrop
                        } else {
                            WindowBackgroundAppearance::MicaBackdrop
                        }
                    } else if build >= 17763 {
                        WindowBackgroundAppearance::Blurred
                    } else {
                        WindowBackgroundAppearance::Opaque
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    // macOS vibrancy and Wayland background effects provide
                    // the closest equivalent to Mica.
                    WindowBackgroundAppearance::Blurred
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn windows_build_number() -> Option<u32> {
    use std::sync::OnceLock;

    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;

    static BUILD: OnceLock<Option<u32>> = OnceLock::new();
    *BUILD.get_or_init(|| unsafe {
        let mut info = std::mem::zeroed::<OSVERSIONINFOW>();
        info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
        RtlGetVersion(&mut info)
            .is_ok()
            .then_some(info.dwBuildNumber)
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemePalette {
    pub id: &'static str,
    pub label: &'static str,
    pub is_dark: bool,
    pub background: u32,
    pub text: u32,
    pub box_main: u32,
    pub box_toggle: u32,
    pub box_separation: u32,
    pub box_toggle_on: u32,
    pub item_bg: u32,
    pub select: u32,
    pub green_btn: u32,
    pub green_btn_bottom: u32,
    pub red_btn: u32,
    pub red_btn_bottom: u32,
    pub blue_btn: u32,
    pub blue_btn_bottom: u32,
    /// Window material behind translucent surfaces; `None` paints opaque.
    pub backdrop: Backdrop,
    /// Alpha of the window root color over the backdrop (`1.0` = opaque).
    pub window_tint: f32,
    /// Alpha of the sidebar surface over the backdrop (`1.0` = opaque).
    pub sidebar_tint: f32,
}

/// Canonical id of the glass palette.
pub(crate) const GLASS_THEME_ID: &str = "glass";

pub const AVAILABLE_THEMES: &[ThemePalette] = &[
    ThemePalette {
        id: "frappe",
        label: "Catppuccin Frappé",
        is_dark: true,
        background: 0x232634,
        text: 0xe2e8ff,
        box_main: 0x303446,
        box_toggle: 0x414559,
        box_separation: 0x414559,
        box_toggle_on: 0x607dc1,
        item_bg: 0x414559,
        select: 0x3b3e4a,
        green_btn: 0x78c346,
        green_btn_bottom: 0x597844,
        red_btn: 0xd64d4f,
        red_btn_bottom: 0x854243,
        blue_btn: 0x5080e6,
        blue_btn_bottom: 0x2c4eb4,
        backdrop: Backdrop::None,
        window_tint: 1.0,
        sidebar_tint: 1.0,
    },
    ThemePalette {
        id: "dark",
        label: "Dark",
        is_dark: true,
        background: 0x1b1e24,
        text: 0xdce0eb,
        box_main: 0x252930,
        box_toggle: 0x21252c,
        box_separation: 0x393f4a,
        box_toggle_on: 0x363d4b,
        item_bg: 0x2e333d,
        select: 0x292e38,
        green_btn: 0x05aa76,
        green_btn_bottom: 0x047652,
        red_btn: 0xc82b2d,
        red_btn_bottom: 0x803334,
        blue_btn: 0x508ce6,
        blue_btn_bottom: 0x2c4eb4,
        backdrop: Backdrop::None,
        window_tint: 1.0,
        sidebar_tint: 1.0,
    },
    ThemePalette {
        id: "light",
        label: "Light",
        is_dark: false,
        background: 0xf0f2f7,
        text: 0x1a2035,
        box_main: 0xffffff,
        box_toggle: 0xe8ecf4,
        box_separation: 0xdde1ea,
        box_toggle_on: 0xdbeafe,
        item_bg: 0xf0f2f7,
        select: 0xe8eaf0,
        green_btn: 0x22c55e,
        green_btn_bottom: 0x16a34a,
        red_btn: 0xd64d4f,
        red_btn_bottom: 0x854243,
        blue_btn: 0x3b82f6,
        blue_btn_bottom: 0x2c4eb4,
        backdrop: Backdrop::None,
        window_tint: 1.0,
        sidebar_tint: 1.0,
    },
    ThemePalette {
        id: "onedark",
        label: "One Dark",
        is_dark: true,
        background: 0x282c34,
        text: 0xd2d6df,
        box_main: 0x3a3d46,
        box_toggle: 0x2f333d,
        box_separation: 0x2f333d,
        box_toggle_on: 0x13a3b7,
        item_bg: 0x4d515d,
        select: 0x262c33,
        green_btn: 0x85cf50,
        green_btn_bottom: 0x406923,
        red_btn: 0xbe2d39,
        red_btn_bottom: 0x791a22,
        blue_btn: 0x5080e6,
        blue_btn_bottom: 0x2c4eb4,
        backdrop: Backdrop::None,
        window_tint: 1.0,
        sidebar_tint: 1.0,
    },
    ThemePalette {
        id: "matrix",
        label: "Matrix",
        is_dark: true,
        background: 0x0d0208,
        text: 0x00ff41,
        box_main: 0x0c2216,
        box_toggle: 0x214338,
        box_separation: 0x214338,
        box_toggle_on: 0x24782e,
        item_bg: 0x214338,
        select: 0x08180f,
        green_btn: 0x19b42b,
        green_btn_bottom: 0x10701c,
        red_btn: 0x19b42b,
        red_btn_bottom: 0x10701c,
        blue_btn: 0x19b42b,
        blue_btn_bottom: 0x10701c,
        backdrop: Backdrop::None,
        window_tint: 1.0,
        sidebar_tint: 1.0,
    },
    ThemePalette {
        id: "github",
        label: "GitHub",
        is_dark: false,
        background: 0xf6f8fa,
        text: 0x292d31,
        box_main: 0xffffff,
        box_toggle: 0xf3f3f3,
        box_separation: 0xe8eaed,
        box_toggle_on: 0xcce5ff,
        item_bg: 0xf0f4fb,
        select: 0xcce5ff,
        green_btn: 0x0a9431,
        green_btn_bottom: 0x0c6826,
        red_btn: 0xd73a49,
        red_btn_bottom: 0x9b2733,
        blue_btn: 0x005cc5,
        blue_btn_bottom: 0x00428e,
        backdrop: Backdrop::None,
        window_tint: 1.0,
        sidebar_tint: 1.0,
    },
    ThemePalette {
        id: "latte",
        label: "Catppuccin Latte",
        is_dark: false,
        background: 0xdce0e8,
        text: 0x4c4f69,
        box_main: 0xeff1f5,
        box_toggle: 0xe6e9ef,
        box_separation: 0xd9dce8,
        box_toggle_on: 0xcce5ff,
        item_bg: 0xe3e5ed,
        select: 0xd2d7df,
        green_btn: 0x40a02b,
        green_btn_bottom: 0x2e711f,
        red_btn: 0xd20f39,
        red_btn_bottom: 0x9c0c2b,
        blue_btn: 0x1e66f5,
        blue_btn_bottom: 0x033165,
        backdrop: Backdrop::None,
        window_tint: 1.0,
        sidebar_tint: 1.0,
    },
    ThemePalette {
        id: "solarized-dark",
        label: "Solarized Dark",
        is_dark: true,
        background: 0x002b36,
        text: 0xa4b1b3,
        box_main: 0x003745,
        box_toggle: 0x2e4c52,
        box_separation: 0x2e4c52,
        box_toggle_on: 0x005a6f,
        item_bg: 0x003745,
        select: 0x093935,
        green_btn: 0x859900,
        green_btn_bottom: 0x495401,
        red_btn: 0xdc322f,
        red_btn_bottom: 0xaf2523,
        blue_btn: 0x268bd2,
        blue_btn_bottom: 0x2074b1,
        backdrop: Backdrop::None,
        window_tint: 1.0,
        sidebar_tint: 1.0,
    },
    ThemePalette {
        id: "gruvbox",
        label: "Gruvbox",
        is_dark: true,
        background: 0x242424,
        text: 0xfffefd,
        box_main: 0x32302f,
        box_toggle: 0x282828,
        box_separation: 0x504945,
        box_toggle_on: 0x458588,
        item_bg: 0x4d515d,
        select: 0x98971a,
        green_btn: 0x8ec07c,
        green_btn_bottom: 0x689d6a,
        red_btn: 0xfb4934,
        red_btn_bottom: 0xcc241d,
        blue_btn: 0x7fa2ac,
        blue_btn_bottom: 0x458588,
        backdrop: Backdrop::None,
        window_tint: 1.0,
        sidebar_tint: 1.0,
    },
    ThemePalette {
        id: "mica",
        label: "Mica",
        is_dark: true,
        background: 0x1b1b1b,
        text: 0xeaeaea,
        box_main: 0x272727,
        box_toggle: 0x202020,
        box_separation: 0x424242,
        box_toggle_on: 0x373737,
        item_bg: 0x333333,
        select: 0x262626,
        green_btn: 0x247538,
        green_btn_bottom: 0x1e7030,
        red_btn: 0xd13438,
        red_btn_bottom: 0x8e2226,
        blue_btn: 0x1265a0,
        blue_btn_bottom: 0x104f7e,
        backdrop: Backdrop::Mica,
        window_tint: 0.55,
        sidebar_tint: 0.16,
    },
    ThemePalette {
        id: "mica-alt",
        label: "Mica Alt",
        is_dark: true,
        background: 0x161616,
        text: 0xf0f0f0,
        box_main: 0x202020,
        box_toggle: 0x1a1a1a,
        box_separation: 0x3d3d3d,
        box_toggle_on: 0x303030,
        item_bg: 0x2c2c2c,
        select: 0x1f1f1f,
        green_btn: 0x247538,
        green_btn_bottom: 0x1e7030,
        red_btn: 0xd13438,
        red_btn_bottom: 0x8e2226,
        blue_btn: 0x1265a0,
        blue_btn_bottom: 0x104f7e,
        backdrop: Backdrop::MicaAlt,
        window_tint: 0.60,
        sidebar_tint: 0.20,
    },
    ThemePalette {
        id: "acrylic",
        label: "Acrylic",
        is_dark: true,
        background: 0x1d1d1d,
        text: 0xebebeb,
        box_main: 0x2a2a2a,
        box_toggle: 0x222222,
        box_separation: 0x464646,
        box_toggle_on: 0x3a3a3a,
        item_bg: 0x353535,
        select: 0x282828,
        green_btn: 0x247538,
        green_btn_bottom: 0x1f7434,
        red_btn: 0xd93a3d,
        red_btn_bottom: 0x93272a,
        blue_btn: 0x1265a0,
        blue_btn_bottom: 0x104f7e,
        backdrop: Backdrop::Acrylic,
        window_tint: 0.62,
        sidebar_tint: 0.16,
    },
    ThemePalette {
        id: GLASS_THEME_ID,
        label: "Glass",
        is_dark: true,
        background: 0x171c24,
        text: 0xf1f3f7,
        box_main: 0x272e39,
        box_toggle: 0x202630,
        box_separation: 0x586578,
        box_toggle_on: 0x354662,
        item_bg: 0x313a48,
        select: 0x222934,
        green_btn: 0x217548,
        green_btn_bottom: 0x185b36,
        red_btn: 0xc1323a,
        red_btn_bottom: 0x9a242c,
        blue_btn: 0x315bb1,
        blue_btn_bottom: 0x26498f,
        backdrop: Backdrop::Acrylic,
        window_tint: 0.63,
        sidebar_tint: 0.22,
    },
];

const THEME_TRANSITION_DURATION: Duration = Duration::from_millis(220);
const THEME_TRANSITION_FRAME: Duration = Duration::from_millis(16);

#[derive(Clone, Copy)]
struct ThemeTransitionState {
    active: ThemePalette,
    generation: u64,
}

impl Global for ThemeTransitionState {}

fn lerp_rgb(from: u32, to: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |shift: u32| -> u32 {
        let a = ((from >> shift) & 0xff) as f32;
        let b = ((to >> shift) & 0xff) as f32;
        (a + (b - a) * t).round().clamp(0.0, 255.0) as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

impl ThemePalette {
    pub fn has_frosted_surfaces(&self) -> bool {
        matches!(self.id, GLASS_THEME_ID | "acrylic" | "mica" | "mica-alt")
    }

    pub fn surface_color(&self, color: u32) -> Hsla {
        hsla(color).alpha(if self.has_frosted_surfaces() { 0.44 } else { 1.0 })
    }

    pub fn surface_border(&self) -> Hsla {
        hsla(self.box_separation).alpha(if self.has_frosted_surfaces() { 0.34 } else { 1.0 })
    }

    /// Glass uses the regular app layout over a native backdrop.
    pub fn uses_material_layout(&self) -> bool {
        self.backdrop.is_enabled() && self.id != GLASS_THEME_ID
    }

    /// Linearly interpolates all color channels between two palettes.
    pub fn lerp(from: &Self, to: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let pick_to = t >= 0.5;
        Self {
            id: if pick_to { to.id } else { from.id },
            label: if pick_to { to.label } else { from.label },
            is_dark: if pick_to { to.is_dark } else { from.is_dark },
            background: lerp_rgb(from.background, to.background, t),
            text: lerp_rgb(from.text, to.text, t),
            box_main: lerp_rgb(from.box_main, to.box_main, t),
            box_toggle: lerp_rgb(from.box_toggle, to.box_toggle, t),
            box_separation: lerp_rgb(from.box_separation, to.box_separation, t),
            box_toggle_on: lerp_rgb(from.box_toggle_on, to.box_toggle_on, t),
            item_bg: lerp_rgb(from.item_bg, to.item_bg, t),
            select: lerp_rgb(from.select, to.select, t),
            green_btn: lerp_rgb(from.green_btn, to.green_btn, t),
            green_btn_bottom: lerp_rgb(from.green_btn_bottom, to.green_btn_bottom, t),
            red_btn: lerp_rgb(from.red_btn, to.red_btn, t),
            red_btn_bottom: lerp_rgb(from.red_btn_bottom, to.red_btn_bottom, t),
            blue_btn: lerp_rgb(from.blue_btn, to.blue_btn, t),
            blue_btn_bottom: lerp_rgb(from.blue_btn_bottom, to.blue_btn_bottom, t),
            // Keep a backdrop material for the whole transition so the window
            // material does not pop halfway; tint alpha interpolates smoothly.
            backdrop: if to.backdrop.is_enabled() {
                to.backdrop
            } else {
                from.backdrop
            },
            window_tint: from.window_tint + (to.window_tint - from.window_tint) * t,
            sidebar_tint: from.sidebar_tint + (to.sidebar_tint - from.sidebar_tint) * t,
        }
    }
}

pub fn palette_for(id: &str) -> &'static ThemePalette {
    AVAILABLE_THEMES
        .iter()
        .find(|t| t.id.eq_ignore_ascii_case(id))
        .unwrap_or(&AVAILABLE_THEMES[0])
}

/// Returns the active (possibly mid-transition) palette, falling back to `palette_for(id)`.
pub fn active_palette_or(id: &str, cx: &App) -> ThemePalette {
    cx.try_global::<ThemeTransitionState>()
        .map(|s| s.active)
        .unwrap_or_else(|| *palette_for(id))
}

pub(crate) fn material_style(cx: &App) -> bool {
    cx.try_global::<ThemeTransitionState>()
        .is_some_and(|state| state.active.uses_material_layout())
}

pub(crate) fn glass_style(cx: &App) -> bool {
    cx.try_global::<ThemeTransitionState>()
        .is_some_and(|state| state.active.id == GLASS_THEME_ID)
}

pub(crate) fn frosted_surface_style(cx: &App) -> bool {
    cx.try_global::<ThemeTransitionState>()
        .is_some_and(|state| state.active.has_frosted_surfaces())
}

fn window_appearance(backdrop: Backdrop) -> WindowBackgroundAppearance {
    let appearance = backdrop.appearance();
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if appearance == WindowBackgroundAppearance::Blurred
        && !crate::wayland::supports_backdrop_blur()
    {
        return WindowBackgroundAppearance::Transparent;
    }
    appearance
}

/// Root color painted over the resolved window backdrop.
pub fn window_background(p: &ThemePalette) -> Hsla {
    window_background_for_appearance(p, window_appearance(p.backdrop))
}

fn window_background_for_appearance(
    p: &ThemePalette,
    appearance: WindowBackgroundAppearance,
) -> Hsla {
    let tint = match appearance {
        WindowBackgroundAppearance::Opaque => 1.0,
        // Keep text and controls legible over unblurred windows and wallpaper.
        WindowBackgroundAppearance::Transparent => p.window_tint.max(0.92),
        _ => p.window_tint,
    };
    hsla(p.background).alpha(tint)
}

/// Sidebar surface for a palette, translucent over active backdrops.
pub fn sidebar_background(p: &ThemePalette) -> Hsla {
    let tint = if p.backdrop.appearance() == WindowBackgroundAppearance::Opaque {
        1.0
    } else {
        p.sidebar_tint
    };
    hsla(p.box_main).alpha(tint)
}

pub fn hsla(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// Applies the UI zoom factor by updating `Theme::font_size` (which `RootPlugin::prepare` syncs to `window.set_rem_size`).
pub fn apply_zoom(factor: f32, cx: &mut App) {
    let clamped = factor.clamp(0.5, 2.5);
    Theme::update(cx, |theme| {
        theme.font_size = px(16.0 * clamped);
        theme.mono_font_size = px(13.0 * clamped);
    });
    cx.refresh_windows();
}

fn apply_palette_to_theme(p: &ThemePalette, cx: &mut App) {
    let (prev_font_size, prev_mono_font_size) = {
        let t = cx.theme();
        (t.font_size, t.mono_font_size)
    };
    let bg = hsla(p.background);
    let fg = hsla(p.text);
    let box_main = hsla(p.box_main);
    let box_toggle = hsla(p.box_toggle);
    let border = hsla(p.box_separation);
    let toggle_on = hsla(p.box_toggle_on);
    let item_bg = hsla(p.item_bg);
    let select_bg = hsla(p.select);
    let green = hsla(p.green_btn);
    let green_active = hsla(p.green_btn_bottom);
    let red = hsla(p.red_btn);
    let red_active = hsla(p.red_btn_bottom);
    let blue = hsla(p.blue_btn);
    let blue_active = hsla(p.blue_btn_bottom);
    let white: Hsla = rgb(0xffffff).into();
    let material = p.backdrop.is_enabled();
    let glass = p.id == GLASS_THEME_ID;
    let muted_fg = fg.opacity(if glass { 0.82 } else { 0.68 });
    let focus_color = if glass {
        hsla(0xc4dcff)
    } else if material && p.is_dark {
        hsla(0x75bafb)
    } else {
        blue
    };
    let primary_hover = if material {
        blue.blend(white.opacity(0.07))
    } else {
        blue.opacity(0.9)
    };

    Theme::update(cx, |theme| {
        theme.font_family = if p.uses_material_layout() && cfg!(target_os = "windows") {
            "Segoe UI"
        } else {
            "Inter"
        }
        .into();
        theme.mono_font_family = "JetBrains Mono".into();
        theme.font_size = prev_font_size;
        theme.mono_font_size = prev_mono_font_size;
        theme.colors.background = bg;
        theme.colors.foreground = fg;
        theme.colors.muted = box_toggle;
        theme.colors.muted_foreground = muted_fg;
        theme.colors.secondary = box_main;
        theme.colors.secondary_foreground = fg;
        theme.colors.secondary_hover = item_bg;
        theme.colors.secondary_active = box_toggle;
        theme.colors.border = border;
        theme.colors.input = border;
        theme.colors.accent = toggle_on;
        theme.colors.accent_foreground = fg;
        theme.colors.primary = blue;
        theme.colors.primary_foreground = white;
        theme.colors.primary_hover = primary_hover;
        theme.colors.primary_active = blue_active;
        theme.colors.button_primary = blue;
        theme.colors.button_primary_foreground = white;
        theme.colors.button_primary_hover = primary_hover;
        theme.colors.button_primary_active = blue_active;
        theme.colors.success = green;
        theme.colors.success_foreground = white;
        theme.colors.success_hover = green.opacity(0.9);
        theme.colors.success_active = green_active;
        theme.colors.danger = red;
        theme.colors.danger_foreground = white;
        theme.colors.danger_hover = red.opacity(0.9);
        theme.colors.danger_active = red_active;
        theme.colors.popover = box_main;
        theme.colors.popover_foreground = fg;
        theme.colors.list = select_bg;
        theme.colors.list_hover = box_toggle;
        theme.colors.list_active = toggle_on;
        theme.colors.list_active_border = blue;
        theme.colors.sidebar = box_main;
        theme.colors.sidebar_foreground = fg;
        theme.colors.sidebar_border = border;
        theme.colors.sidebar_accent = toggle_on;
        theme.colors.sidebar_accent_foreground = fg;
        theme.colors.sidebar_primary = focus_color;
        theme.colors.sidebar_primary_foreground = white;
        theme.colors.progress_bar = focus_color;
        theme.colors.slider_bar = blue;
        theme.colors.slider_thumb = white;
        theme.colors.switch = box_toggle;
        theme.colors.switch_thumb = white;
        theme.colors.tab_bar = box_toggle;
        theme.colors.tab_bar_segmented = box_toggle;
        theme.colors.tab_active = toggle_on;
        theme.colors.tab_active_foreground = fg;
        theme.colors.tab_foreground = muted_fg;
        theme.colors.ring = focus_color;
        theme.colors.caret = fg;
        if p.has_frosted_surfaces() {
            // Keep text-bearing popups opaque; glass belongs to the chrome.
            theme.colors.secondary = p.surface_color(p.box_main);
            theme.colors.secondary_hover = item_bg.alpha(0.72);
            theme.colors.secondary_active = box_toggle.alpha(0.76);
            theme.colors.sidebar_accent = box_toggle.alpha(0.74);
            theme.colors.border = p.surface_border();
            theme.colors.input = border.alpha(0.58);
        }
    });
}

fn next_generation(cx: &App) -> u64 {
    cx.try_global::<ThemeTransitionState>()
        .map_or(1, |s| s.generation.wrapping_add(1))
}

fn apply_window_theme(palette: ThemePalette, cx: &mut App) {
    // Theme controls can call this while GPUI has their window checked out.
    cx.defer(move |cx| {
        for handle in cx.windows() {
            _ = handle.update(cx, |_, window, _| set_window_theme(window, &palette));
        }
    });
}

pub(crate) fn set_window_theme(window: &gpui_kit::Window, palette: &ThemePalette) {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if palette.backdrop.is_enabled() {
        crate::wayland::detect_backdrop_blur(window);
    }
    let appearance = window_appearance(palette.backdrop);
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Dwm::{
            DWMSBT_AUTO, DWMSBT_TRANSIENTWINDOW, DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT,
            DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
        };

        if let Some(build) = windows_build_number().filter(|build| *build >= 22000)
            && let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(raw) = handle.as_raw()
        {
            let hwnd = HWND(raw.hwnd.get() as *mut _);
            set_dwm_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(palette.is_dark));
            let (caption, text) = if appearance == WindowBackgroundAppearance::Opaque {
                (caption_color(palette.box_main), caption_color(palette.text))
            } else {
                (DWMWA_COLOR_DEFAULT, DWMWA_COLOR_DEFAULT)
            };
            set_dwm_attribute(hwnd, DWMWA_CAPTION_COLOR, caption);
            set_dwm_attribute(hwnd, DWMWA_TEXT_COLOR, text);

            if build >= 22621 {
                match appearance {
                    WindowBackgroundAppearance::MicaBackdrop
                    | WindowBackgroundAppearance::MicaAltBackdrop => {
                        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
                    }
                    WindowBackgroundAppearance::Blurred => {
                        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
                        // GPUI's Mica path enables alpha rendering without a legacy accent policy.
                        // Replace its DWM backdrop with Desktop Acrylic for the whole window.
                        window.set_background_appearance(WindowBackgroundAppearance::MicaBackdrop);
                        if set_dwm_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW) {
                            return;
                        }
                        set_dwm_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_AUTO);
                    }
                    _ => {
                        set_dwm_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_AUTO);
                    }
                }
            }
        }
    }
    window.set_background_appearance(appearance);
}

#[cfg(target_os = "windows")]
fn caption_color(rgb: u32) -> u32 {
    // Win32 COLORREF stores red in the low byte.
    rgb.swap_bytes() >> 8
}

#[cfg(target_os = "windows")]
fn set_dwm_attribute<T>(
    hwnd: windows::Win32::Foundation::HWND,
    attribute: windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE,
    value: T,
) -> bool {
    use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;

    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            std::ptr::from_ref(&value).cast(),
            std::mem::size_of_val(&value) as u32,
        )
        .is_ok()
    }
}

pub fn apply_theme(id: &str, cx: &mut App) {
    let p = *palette_for(id);
    let generation = next_generation(cx);
    cx.set_global(ThemeTransitionState {
        active: p,
        generation,
    });
    let mode = if p.is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
    apply_palette_to_theme(&p, cx);
    apply_window_theme(p, cx);
    cx.refresh_windows();
}

/// Smoothly interpolates from the active theme palette to `id`, respecting `reduce_motion`.
pub fn transition_theme(id: &str, cx: &mut App) {
    let target = *palette_for(id);
    let from = active_palette_or(id, cx);
    if cx.reduce_motion() || from == target {
        apply_theme(id, cx);
        return;
    }

    let generation = next_generation(cx);
    cx.set_global(ThemeTransitionState {
        active: from,
        generation,
    });
    // Enable a new material before the fade. Keep the existing frame until
    // the fade finishes when the destination uses solid caption colors.
    if target.backdrop.is_enabled() {
        apply_window_theme(target, cx);
    }
    if from.is_dark != target.is_dark {
        let mode = if target.is_dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, None, cx);
        apply_palette_to_theme(&from, cx);
    }

    let start = cx.background_executor().now();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(THEME_TRANSITION_FRAME).await;
            let elapsed = cx.background_executor().now().duration_since(start);
            let raw_t = (elapsed.as_secs_f32() / THEME_TRANSITION_DURATION.as_secs_f32())
                .clamp(0.0, 1.0);
            let eased = 1.0 - (1.0 - raw_t).powi(3);
            let palette = if raw_t >= 1.0 {
                target
            } else {
                ThemePalette::lerp(&from, &target, eased)
            };
            let still_current = cx.update(|cx| {
                let cur_gen = cx
                    .try_global::<ThemeTransitionState>()
                    .map_or(0, |s| s.generation);
                if cur_gen != generation {
                    return false;
                }
                cx.set_global(ThemeTransitionState {
                    active: palette,
                    generation,
                });
                apply_palette_to_theme(&palette, cx);
                if raw_t >= 1.0 && !target.backdrop.is_enabled() {
                    apply_window_theme(target, cx);
                }
                cx.refresh_windows();
                true
            });
            if !still_current || raw_t >= 1.0 {
                break;
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lerp_palette_endpoints_and_midpoint() {
        let dark = palette_for("dark");
        let light = palette_for("light");
        assert_eq!(ThemePalette::lerp(dark, light, 0.0), *dark);
        assert_eq!(ThemePalette::lerp(dark, light, 1.0), *light);

        let mid = ThemePalette::lerp(dark, light, 0.5);
        assert_ne!(mid.background, dark.background);
        assert_ne!(mid.background, light.background);
        assert_eq!(lerp_rgb(0x000000, 0xffffff, 0.5), 0x808080);
    }

    #[test]
    fn backdrop_themes_are_translucent() {
        let dark = palette_for("dark");
        assert!(!dark.backdrop.is_enabled());
        assert_eq!(window_background(dark).a, 1.0);
        assert_eq!(sidebar_background(dark).a, 1.0);

        for id in ["mica", "mica-alt", "acrylic", GLASS_THEME_ID] {
            let palette = palette_for(id);
            assert_eq!(palette.id, id);
            assert!(palette.backdrop.is_enabled(), "{id} needs a backdrop");
            assert!(
                palette.window_tint < 1.0,
                "{id} window tint must be translucent"
            );
            assert!(
                (0.0..1.0).contains(&palette.sidebar_tint),
                "{id} sidebar tint should let the window material through"
            );
        }
    }

    #[test]
    fn material_themes_keep_a_readable_translucent_tint_without_blur() {
        for id in ["mica", "mica-alt", "acrylic", GLASS_THEME_ID] {
            let palette = palette_for(id);
            let tint =
                window_background_for_appearance(palette, WindowBackgroundAppearance::Transparent)
                    .a;
            assert!((0.9..1.0).contains(&tint), "{id} has fallback tint {tint}");
            let blurred =
                window_background_for_appearance(palette, WindowBackgroundAppearance::Blurred);
            assert_eq!(blurred.a, palette.window_tint, "{id} with native blur");
        }
    }

    #[test]
    fn lerp_keeps_backdrop_material_while_fading() {
        let dark = palette_for("dark");
        let mica = palette_for("mica");

        // Entering a backdrop theme: the material is active for the whole fade.
        let early = ThemePalette::lerp(dark, mica, 0.1);
        assert_eq!(early.backdrop, Backdrop::Mica);
        assert!(early.window_tint > mica.window_tint && early.window_tint < 1.0);

        // Leaving one: the old material stays until the background is opaque.
        let late = ThemePalette::lerp(mica, dark, 0.9);
        assert_eq!(late.backdrop, Backdrop::Mica);
        assert!(late.window_tint > mica.window_tint);
    }

    #[gpui_kit::test]
    fn glass_styles_and_resets_on_theme_change(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            apply_zoom(1.25, cx);
            apply_theme(GLASS_THEME_ID, cx);
            assert!(glass_style(cx));
            assert_eq!(palette_for(GLASS_THEME_ID).label, "Glass");
            assert!(cx.theme().mode.is_dark());
            assert_eq!(cx.theme().font_size, px(20.0));
            assert!(cx.theme().secondary.a < 1.0);
            assert_eq!(cx.theme().popover.a, 1.0);
            assert_ne!(cx.theme().ring, cx.theme().primary);

            apply_theme("dark", cx);
            assert!(!glass_style(cx));
            assert_eq!(cx.theme().radius, px(6.0));
            assert_eq!(cx.theme().radius_lg, px(8.0));
            assert_eq!(cx.theme().secondary.a, 1.0);
            assert_eq!(cx.theme().font_size, px(20.0));
        });
    }

    #[gpui_kit::test]
    fn transition_theme_interpolates_and_finishes(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);                                                                        
            apply_theme("dark", cx);
            assert_eq!(active_palette_or("dark", cx).id, "dark");

            transition_theme("light", cx);
            // Immediately after starting, active palette is still the source palette.
            assert_eq!(
                active_palette_or("light", cx).background,
                palette_for("dark").background
            );
        });

        // Advance past half the transition duration and verify intermediate interpolation.
        cx.background_executor
            .advance_clock(Duration::from_millis(120));
        cx.run_until_parked();
        cx.update(|cx| {
            let mid = active_palette_or("light", cx);
            assert_ne!(mid.background, palette_for("dark").background);
            assert_ne!(mid.background, palette_for("light").background);
            assert_eq!(cx.theme().colors.background, hsla(mid.background));
        });

        // Advance past completion and verify exact target palette.
        cx.background_executor
            .advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        cx.update(|cx| {
            let done = active_palette_or("light", cx);
            assert_eq!(done, *palette_for("light"));
            assert_eq!(
                cx.theme().colors.background,
                hsla(palette_for("light").background)
            );
        });
    }
}
