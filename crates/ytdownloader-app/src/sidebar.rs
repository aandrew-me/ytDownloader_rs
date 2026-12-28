use gpui_kit::base::LayoutDirection;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SpringAnimation, SpringConfig, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window, div, prelude::FluentBuilder as _, px,
};

const COLLAPSED_WIDTH: f32 = 64.0;
const MATERIAL_EXPANDED_WIDTH: f32 = 232.0;
const SECTION_PADDING: f32 = 10.0;
const BORDER_WIDTH: f32 = 1.0;
pub const COLLAPSED_INNER_WIDTH: f32 = COLLAPSED_WIDTH - 2.0 * SECTION_PADDING - BORDER_WIDTH;

pub fn app_sidebar(
    collapsed: bool,
    material: bool,
    background: Hsla,
    border: Hsla,
    header: impl IntoElement,
    menus: (impl IntoElement, impl IntoElement),
    theme_controls: (impl IntoElement, impl IntoElement),
) -> impl IntoElement {
    let expanded = if collapsed { 0.0 } else { 1.0 };
    Sidebar {
        expanded,
        material,
        background,
        border,
        header: header.into_any_element(),
        primary_menu: menus.0.into_any_element(),
        utility_menu: menus.1.into_any_element(),
        theme_picker: theme_controls.0.into_any_element(),
        theme_button: theme_controls.1.into_any_element(),
    }
    .with_spring(
        "app-sidebar-width",
        SpringAnimation::new(SpringConfig::new(900.0, 60.0, 1.0))
            .to(expanded)
            .with_epsilon(0.002),
        |mut sidebar, expanded| {
            sidebar.expanded = expanded.clamp(0.0, 1.0);
            sidebar
        },
    )
}

#[derive(IntoElement)]
struct Sidebar {
    expanded: f32,
    material: bool,
    background: Hsla,
    border: Hsla,
    header: AnyElement,
    primary_menu: AnyElement,
    utility_menu: AnyElement,
    theme_picker: AnyElement,
    theme_button: AnyElement,
}

impl RenderOnce for Sidebar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let expanded_width = if self.material {
            MATERIAL_EXPANDED_WIDTH
        } else {
            (172.0 + f32::from(window.viewport_size().width) * 0.05).clamp(232.0, 268.0)
        };
        let width = COLLAPSED_WIDTH + (expanded_width - COLLAPSED_WIDTH) * self.expanded;
        let footer_width = expanded_width - 2.0 * SECTION_PADDING - BORDER_WIDTH;
        let rtl = LayoutDirection::global(cx).is_rtl();
        let theme_control = if self.expanded == 0.0 {
            div()
                .flex()
                .w(px(COLLAPSED_INNER_WIDTH))
                .justify_center()
                .child(self.theme_button)
                .into_any_element()
        } else {
            div()
                .w(px(footer_width * self.expanded))
                .overflow_hidden()
                .child(div().w(px(footer_width)).child(self.theme_picker))
                .into_any_element()
        };

        let header = div()
            .flex_none()
            .px(px(SECTION_PADDING))
            .pt_4()
            .pb_5()
            .child(self.header);
        let footer = v_flex()
            .gap_2()
            .border_t_1()
            .border_color(self.border)
            .pt_2()
            .child(self.utility_menu)
            .child(v_flex().min_h(px(48.)).justify_end().child(theme_control));
        let navigation = div()
            .id("sidebar-navigation")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .min_h_full()
                    .justify_between()
                    .gap_2()
                    .px(px(SECTION_PADDING))
                    .pb_3()
                    .child(self.primary_menu)
                    .child(footer),
            );

        v_flex()
            .id("app-sidebar")
            .test_support()
            .h_full()
            .w(px(width))
            .flex_none()
            .overflow_hidden()
            .bg(self.background)
            .when(rtl, |panel| panel.border_l(px(BORDER_WIDTH)))
            .when(!rtl, |panel| panel.border_r(px(BORDER_WIDTH)))
            .border_color(self.border)
            .child(header)
            .child(navigation)
    }
}
