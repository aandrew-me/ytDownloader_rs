use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, div, px,
};
use gpui_kit::base::animation::ease_in_out_cubic;

pub const COLLAPSED_WIDTH: f32 = 68.0;
pub const EXPANDED_WIDTH: f32 = 280.0;
pub const COLLAPSE_ANIMATION_MS: u64 = 300;

pub fn app_sidebar(
    collapsed: bool,
    animation_epoch: u64,
    background: Hsla,
    border: Hsla,
    header: impl IntoElement,
    menu: impl IntoElement,
    footer: impl IntoElement,
) -> impl IntoElement {
    let from = if collapsed { EXPANDED_WIDTH } else { COLLAPSED_WIDTH };
    let to = if collapsed { COLLAPSED_WIDTH } else { EXPANDED_WIDTH };
    let sidebar = div()
        .id("app-sidebar")
        .flex()
        .flex_col()
        .h_full()
        .w(px(to))
        .flex_none()
        .overflow_hidden()
        .bg(background)
        .border_r_1()
        .border_color(border)
        .child(
            div()
                .w_full()
                .px_3()
                .pt(px(if collapsed { 8.0 } else { 12.0 }))
                .pb(px(if collapsed { 28.0 } else { 30.0 }))
                .child(header),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .px(px(if collapsed { 0.0 } else { 14.0 }))
                .child(menu),
        )
        .child(div().w_full().px_3().pb(px(16.0)).child(footer));

    if animation_epoch == 0 {
        return sidebar.into_any_element();
    }

    sidebar
        .with_animation(
            ElementId::NamedInteger("app-sidebar-width".into(), animation_epoch),
            Animation::new(Duration::from_millis(COLLAPSE_ANIMATION_MS))
                .with_easing(ease_in_out_cubic),
            move |element, progress| element.w(px(from + (to - from) * progress)),
        )
        .into_any_element()
}
