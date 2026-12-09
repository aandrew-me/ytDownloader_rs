use std::time::Duration;

use gpui_kit::base::{Easing, LayoutDirection, Transition, transition};
use gpui_kit::{
    App, Div, Hsla, InteractiveElement as _, ParentElement as _, Stateful, Styled as _,
    TestSupportExt as _, Window, div, px, relative,
};

pub struct ModeToggle {
    highlight_id: &'static str,
    pub progress: f32,
    rtl: bool,
    material: bool,
}

impl ModeToggle {
    pub fn new(
        highlight_id: &'static str,
        second_selected: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        Self {
            highlight_id,
            progress: transition(
                highlight_id,
                if second_selected { 1. } else { 0. },
                Transition::new(Duration::from_millis(220)).easing(Easing::Ease),
                window,
                cx,
            ),
            rtl: LayoutDirection::global(cx).is_rtl(),
            material: crate::themes::material_style(cx),
        }
    }

    pub fn render(
        self,
        mut buttons: [Stateful<Div>; 2],
        background: Hsla,
        border: Hsla,
        highlight: Hsla,
    ) -> Div {
        let progress = if self.rtl {
            buttons.swap(0, 1);
            1. - self.progress
        } else {
            self.progress
        };
        div()
            .px_0p5()
            .py_1()
            .rounded(px(if self.material { 6. } else { 10. }))
            .border_1()
            .border_color(border)
            .bg(background)
            .child(
                div()
                    .relative()
                    .child(
                        div()
                            .id(self.highlight_id)
                            .test_support()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(relative(0.5 * progress))
                            .right(relative(0.5 * (1. - progress)))
                            .mx_0p5()
                            .rounded(px(if self.material { 4. } else { 8. }))
                            .bg(highlight),
                    )
                    .child(div().grid().grid_cols(2).children(
                        buttons.map(|button| button.test_support().mx_0p5().text_center()),
                    )),
            )
    }
}
