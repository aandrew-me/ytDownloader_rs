use gpui_kit::{
    AnimationExt as _, AnyElement, App, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SpringAnimation, SpringConfig, Styled as _,
    TestSupportExt as _, Window, div, px,
};

const COLLAPSED_WIDTH: f32 = 68.0;
const EXPANDED_WIDTH: f32 = 280.0;
const MATERIAL_EXPANDED_WIDTH: f32 = 240.0;
const SECTION_PADDING: f32 = 12.0;
const BORDER_WIDTH: f32 = 1.0;
pub const COLLAPSED_INNER_WIDTH: f32 = COLLAPSED_WIDTH - 2.0 * SECTION_PADDING - BORDER_WIDTH;

pub fn app_sidebar(
    collapsed: bool,
    material: bool,
    background: Hsla,
    border: Hsla,
    header: impl IntoElement,
    menu: impl IntoElement,
    footer: (impl IntoElement, impl IntoElement),
) -> impl IntoElement {
    let expanded = if collapsed { 0.0 } else { 1.0 };
    Sidebar {
        expanded,
        material,
        background,
        border,
        header: header.into_any_element(),
        menu: menu.into_any_element(),
        theme_picker: footer.0.into_any_element(),
        theme_button: footer.1.into_any_element(),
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
    menu: AnyElement,
    theme_picker: AnyElement,
    theme_button: AnyElement,
}

impl RenderOnce for Sidebar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let expanded_width = if self.material {
            MATERIAL_EXPANDED_WIDTH
        } else {
            EXPANDED_WIDTH
        };
        let width = COLLAPSED_WIDTH + (expanded_width - COLLAPSED_WIDTH) * self.expanded;
        let footer_width = expanded_width - 2.0 * SECTION_PADDING - BORDER_WIDTH;
        let footer = if self.expanded == 0.0 {
            self.theme_button
        } else {
            div()
                .w(px(footer_width * self.expanded))
                .overflow_hidden()
                .child(div().w(px(footer_width)).child(self.theme_picker))
                .into_any_element()
        };

        div()
            .id("app-sidebar")
            .test_support()
            .flex()
            .flex_col()
            .h_full()
            .w(px(width))
            .flex_none()
            .overflow_hidden()
            .bg(self.background)
            .border_r(px(BORDER_WIDTH))
            .border_color(self.border)
            .child(
                div()
                    .w_full()
                    .px(px(SECTION_PADDING))
                    .pt(px(12.0))
                    .pb(px(if self.material { 14.0 } else { 30.0 }))
                    .child(self.header),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(px(SECTION_PADDING))
                    .child(self.menu),
            )
            .child(
                div().w_full().px(px(SECTION_PADDING)).pb(px(16.0)).child(
                    div()
                        .border_t_1()
                        .border_color(self.border)
                        .pt(px(15.0))
                        .child(footer),
                ),
            )
    }
}
