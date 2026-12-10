//! Shared animated "paste from clipboard" button used by the Home and Playlist views.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{Button as BaseButton, Easing, MotionTransform, Transition, transition};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::{
    App, BoxShadow, ClickEvent, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseUpEvent, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, div, linear_color_stop, linear_gradient, point,
    prelude::FluentBuilder as _, px,
};

use crate::themes::{glass_style, hsla};

/// View-owned interaction state for a paste button.
pub(crate) struct PasteButtonStyle {
    /// Material-layout themes draw a flat face; classic themes animate a green gradient.
    pub material: bool,
    pub disabled: bool,
    pub hovered: bool,
    pub pressed: bool,
}

/// Renders a paste button that matches Home across every theme.
///
/// Callers keep the hover/press state in their view and pass interaction callbacks
/// so the button behaves exactly like its owner expects.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_paste_button<H, D, U, C>(
    hero_id: &'static str,
    face_id: &'static str,
    motion_id: &'static str,
    label: String,
    style: PasteButtonStyle,
    window: &mut Window,
    cx: &mut App,
    on_hover: H,
    on_mouse_down: D,
    on_mouse_up: U,
    on_click: C,
) -> BaseButton
where
    H: Fn(&bool, &mut Window, &mut App) + 'static,
    D: Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    U: Fn(&MouseUpEvent, &mut Window, &mut App) + 'static,
    C: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    let PasteButtonStyle {
        material,
        disabled,
        hovered,
        pressed,
    } = style;
    let lift = if !material && hovered && !pressed {
        -2.
    } else {
        0.
    };
    let motion = transition(
        motion_id,
        MotionTransform {
            translation: point(px(0.), px(lift)),
            opacity: if disabled { 0.6 } else { 1. },
            ..MotionTransform::default()
        },
        Transition::new(Duration::from_millis(250)).easing(Easing::Ease),
        window,
        cx,
    );
    let green_top = if pressed {
        0x047857
    } else if hovered {
        0x10b981
    } else {
        0x34d399
    };
    let shadow_strength = ((motion.opacity - 0.6) / 0.4).clamp(0., 1.);
    let shadow = if pressed {
        BoxShadow::new(
            px(0.),
            px(2.),
            gpui_kit::black().opacity(0.3 * shadow_strength),
        )
        .blur_radius(px(8.))
        .inset()
    } else {
        BoxShadow::new(
            px(0.),
            px(4.),
            gpui_kit::black().opacity(0.25 * shadow_strength),
        )
        .blur_radius(px(12.))
    };

    let theme = cx.theme();
    let glass = glass_style(cx);
    let keycap_edge = if glass {
        theme.button_primary_active
    } else {
        hsla(0x047652)
    };
    let focus = theme.ring;
    let accent = if pressed {
        theme.button_primary_active
    } else if hovered {
        theme.button_primary_hover
    } else {
        theme.button_primary
    };
    // Move the face inside the hit area so the lift cannot toggle its own hover.
    let face = h_flex()
        .id(face_id)
        .test_support()
        .relative()
        .top(motion.translation.y)
        .opacity(motion.opacity)
        .px_6()
        .py_2()
        .rounded(if material { theme.radius } else { px(16.) })
        .when(material, |face| face.bg(accent))
        .when(!material, |face| {
            face.when(shadow_strength > 0., |face| face.shadow(vec![shadow]))
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(hsla(green_top), 0.),
                    linear_color_stop(hsla(0x059669), 1.),
                ))
                .font_family("Ubuntu")
        })
        .when(glass, |face| face.bg(accent))
        .justify_center()
        .gap_3()
        .text_base()
        .font_semibold()
        .text_color(hsla(0xffffff))
        .child(label.clone())
        .child(
            h_flex()
                .gap_1()
                .child(keycap("Ctrl", material, keycap_edge))
                .child(keycap("V", material, keycap_edge)),
        );

    let release = Rc::new(on_mouse_up);
    let release_out = release.clone();

    BaseButton::new(hero_id)
        .accessibility_label(label)
        .when(material, |button| {
            button
                .rounded(theme.radius)
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .focus_visible(move |style| style.border_color(focus))
        })
        .line_height(window.text_style().line_height)
        .disabled(disabled)
        .when(!disabled, |button| button.cursor_pointer())
        .when(disabled, |button| button.cursor_not_allowed())
        .on_hover(on_hover)
        .when(!disabled, |button| {
            button.on_mouse_down(MouseButton::Left, on_mouse_down)
        })
        .on_mouse_up(MouseButton::Left, move |event, window, cx| {
            release(event, window, cx)
        })
        .on_mouse_up_out(MouseButton::Left, move |event, window, cx| {
            release_out(event, window, cx)
        })
        .on_click(on_click)
        .child(face)
}

fn keycap(label: &str, material: bool, edge: Hsla) -> impl IntoElement {
    div()
        .px_2()
        .py_0p5()
        .when(material, |key| {
            key.rounded(px(4.))
                .bg(hsla(0xffffff).opacity(0.16))
                .text_xs()
        })
        .when(!material, |key| {
            key.rounded(px(12.))
                .bg(hsla(0xffffff).opacity(0.22))
                .border_b_4()
                .border_color(edge)
                .text_base()
        })
        .font_semibold()
        .child(label.to_string())
}
