//! All 9 ytDownloader color themes ported from `assets/css/themes.css`.

use std::time::Duration;

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, px, rgb};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        theme.colors.progress_bar = blue;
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

fn next_generation(cx: &App) -> u64 {
    cx.try_global::<ThemeTransitionState>()
        .map_or(1, |s| s.generation.wrapping_add(1))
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
