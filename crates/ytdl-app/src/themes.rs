//! All 9 ytDownloader color themes ported from `assets/css/themes.css`.

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
use gpui_kit::{App, Hsla, px, rgb};

#[derive(Debug, Clone, Copy)]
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
}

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
    },
    ThemePalette {
        id: "dark",
        label: "Dark",
        is_dark: true,
        background: 0x0f1117,
        text: 0xdce0eb,
        box_main: 0x1e2127,
        box_toggle: 0x191c22,
        box_separation: 0x313641,
        box_toggle_on: 0x2d3240,
        item_bg: 0x252830,
        select: 0x22252e,
        green_btn: 0x05aa76,
        green_btn_bottom: 0x047652,
        red_btn: 0xc82b2d,
        red_btn_bottom: 0x803334,
        blue_btn: 0x508ce6,
        blue_btn_bottom: 0x2c4eb4,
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
    },
];

pub fn palette_for(id: &str) -> &'static ThemePalette {
    AVAILABLE_THEMES
        .iter()
        .find(|t| t.id.eq_ignore_ascii_case(id))
        .unwrap_or(&AVAILABLE_THEMES[0])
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

pub fn apply_theme(id: &str, cx: &mut App) {
    let (prev_font_size, prev_mono_font_size) = {
        let t = cx.theme();
        (t.font_size, t.mono_font_size)
    };
    let p = palette_for(id);
    let mode = if p.is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);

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
    let muted_fg = fg.opacity(0.68);

    Theme::update(cx, |theme| {
        theme.font_family = "Inter".into();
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
        theme.colors.primary_hover = blue.opacity(0.9);
        theme.colors.primary_active = blue_active;
        theme.colors.button_primary = blue;
        theme.colors.button_primary_foreground = white;
        theme.colors.button_primary_hover = blue.opacity(0.9);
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
        theme.colors.sidebar_primary = blue;
        theme.colors.sidebar_primary_foreground = white;
        theme.colors.progress_bar = green;
        theme.colors.slider_bar = blue;
        theme.colors.slider_thumb = white;
        theme.colors.switch = box_toggle;
        theme.colors.switch_thumb = white;
        theme.colors.tab_bar = box_toggle;
        theme.colors.tab_bar_segmented = box_toggle;
        theme.colors.tab_active = toggle_on;
        theme.colors.tab_active_foreground = fg;
        theme.colors.tab_foreground = muted_fg;
        theme.colors.ring = blue;
        theme.colors.caret = fg;
    });
}
