use gpui_kit::base::{LayoutDirection, LogicalStyledExt as _, Progress, Transition, transition};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, ElementId, IntoElement, ParentElement as _, Pixels, RenderOnce, SharedString, Styled as _,
    Window, div, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, relative,
    rgb,
};

#[derive(IntoElement)]
pub(crate) struct ProgressBar {
    id: ElementId,
    percent: f32,
    height: Pixels,
    label: Option<SharedString>,
}

impl ProgressBar {
    pub(crate) fn new(id: impl Into<ElementId>, percent: f32) -> Self {
        Self {
            id: id.into(),
            percent: percent.clamp(0., 100.),
            height: px(8.),
            label: None,
        }
    }

    pub(crate) fn compact(mut self) -> Self {
        self.height = px(6.);
        self
    }

    pub(crate) fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let material = crate::themes::material_style(cx);
        let theme = cx.theme();
        let track = theme.border;
        let blue = theme.progress_bar;
        let motion = theme.motion_tokens();
        let value = transition(
            (self.id.clone(), "indicator"),
            self.percent,
            Transition::new(motion.duration_normal).easing(motion.easing_move.clone()),
            window,
            cx,
        );
        let angle = if LayoutDirection::global(cx).is_rtl() {
            270.
        } else {
            90.
        };
        let height = if material {
            self.height.min(px(4.))
        } else {
            self.height
        };
        let radius = height / 2.;

        Progress::new(self.id)
            .value(self.percent)
            .when_some(self.label, |bar, label| bar.accessibility_label(label))
            .w_full()
            .h(height)
            .relative()
            .rounded(radius)
            .overflow_hidden()
            .bg(track)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .inset_s(px(0.), cx)
                    .h_full()
                    .w(relative((value / 100.).clamp(0., 1.)))
                    .rounded(radius)
                    .when(material, |fill| fill.bg(blue))
                    .when(!material, |fill| {
                        fill.bg(linear_gradient(
                            angle,
                            linear_color_stop(blue, 0.),
                            linear_color_stop(rgb(0x38bdf8), 1.),
                        ))
                    }),
            )
    }
}
