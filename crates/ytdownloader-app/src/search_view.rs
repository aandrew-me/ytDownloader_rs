//! YouTube Search view (`html/index.html` `#view-search` & `src/renderer.js` `searchYoutube` equivalent).

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::Button as BaseButton;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Icon, IconName, Sizable as _, Size, StyledExt as _, WindowExt as _, v_flex,
};
use gpui_kit::{
    Anchor, App, AppContext as _, BoxShadow, ClipboardItem, Context, Entity, EventEmitter, Focusable as _,
    Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px, relative, rems, rgb, svg,
};
use ytdownloader_core::i18n::Translations;
use ytdownloader_core::logs::LogLevel;
use ytdownloader_core::playlist::{SearchResultItem, search_youtube};

use crate::app_state::{AppState, h_flex_dir, wait_for_ytdlp_update};
use crate::assets::thumbnail_img;
use crate::smooth_scroll::SmoothScrollElement as _;
use crate::themes::{ThemePalette, active_palette_or, hsla};

#[derive(Debug, Clone)]
pub enum SearchEvent {
    OpenVideoUrl(String),
}

impl EventEmitter<SearchEvent> for SearchView {}

pub struct SearchView {
    state: Entity<AppState>,
    query_input: Entity<InputState>,
    results: Vec<SearchResultItem>,
    has_searched: bool,
    is_searching: bool,
    error_message: Option<String>,
    _subs: Vec<Subscription>,
}

fn tr_or<'a>(tr: &'a Translations, key: &'a str, fallback: &'a str) -> &'a str {
    let val = tr.t(key);
    if val == key { fallback } else { val }
}

fn white() -> Hsla {
    rgb(0xffffff).into()
}

impl SearchView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = {
            let st = state.read(cx);
            tr_or(
                &st.translations,
                "searchPlaceholder",
                "Search on YouTube...",
            )
            .to_string()
        };
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let sub = cx.subscribe_in(
            &query_input,
            window,
            |this, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::PressEnter { .. } => this.run_search(cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );

        Self {
            state,
            query_input,
            results: Vec::new(),
            has_searched: false,
            is_searching: false,
            error_message: None,
            _subs: vec![sub],
        }
    }

    pub(crate) fn is_searching_now(&self) -> bool {
        self.is_searching
    }

    fn run_search(&mut self, cx: &mut Context<Self>) {
        if self.is_searching {
            return;
        }
        let query = self.query_input.read(cx).value().trim().to_string();
        if query.is_empty() {
            return;
        }

        self.is_searching = true;
        self.has_searched = true;
        self.error_message = None;
        self.results.clear();
        cx.notify();

        let st = self.state.read(cx);
        let binaries = st.binaries.clone();
        let proxy = st.proxy_url();
        let cookie_args = st.config.cookie_args();
        let logs = st.logs.clone();

        let state_entity = self.state.clone();
        cx.spawn(async move |this, cx| {
            wait_for_ytdlp_update(&state_entity, cx).await;
            let task = cx.background_executor().spawn(async move {
                search_youtube(
                    &binaries,
                    &query,
                    proxy.as_deref(),
                    &cookie_args,
                    Some(&logs),
                )
            });
            let res = task.await;
            let _ = this.update(cx, |view, cx| {
                view.is_searching = false;
                match res {
                    Ok(items) => view.results = items,
                    Err(err) => {
                        let msg = err.to_string();
                        view.state
                            .read(cx)
                            .logs
                            .push(LogLevel::Error, "search", &msg);
                        view.error_message = Some(msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_empty_search(&self, palette: &ThemePalette, cx: &App) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let title = tr_or(tr, "youtubeSearch", "YouTube Search").to_string();
        let hint = tr_or(
            tr,
            "searchHint",
            "Type a query above and press Enter to find videos.",
        )
        .to_string();
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let material = palette.uses_material_layout();

        v_flex()
            .id("search-empty-state")
            .test_support()
            .items_center()
            .gap_3()
            .text_center()
            .opacity(0.45)
            .child(
                div()
                    .text_color(muted)
                    .child(Icon::new(LucideIcon::Search).size(rems(if material { 2. } else { 3. }))),
            )
            .child(div().text_lg().font_semibold().text_color(fg).child(title))
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .max_w(rems(26.))
                    .child(hint),
            )
    }

    fn render_result_card(
        &self,
        row_idx: usize,
        item: &SearchResultItem,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let box_main = palette.surface_color(palette.box_main);
        let box_toggle = palette.surface_color(palette.box_toggle);
        let border = palette.surface_border();
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let blue = hsla(palette.blue_btn);
        let green = hsla(palette.green_btn);
        let material = palette.uses_material_layout();

        let (open_label, copy_label) = {
            let tr = &self.state.read(cx).translations;
            (
                tr_or(tr, "open", "Open").to_string(),
                tr_or(tr, "copyUrl", "Copy URL").to_string(),
            )
        };

        let url_open = item.url.clone();
        let url_copy = item.url.clone();
        let url_card = item.url.clone();

        h_flex_dir(cx)
            .id(("search-res", row_idx))
            .cursor_pointer()
            .w_full()
            .px_4()
            .py_3p5()
            .gap_4()
            .items_center()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(box_main)
            .hover(|s| s.border_color(blue))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(SearchEvent::OpenVideoUrl(url_card.clone()));
            }))
            .child(
                div()
                    .w(px(120.))
                    .h(px(68.))
                    .flex_shrink_0()
                    .relative()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .bg(box_toggle)
                    .child(thumbnail_img(&item.thumbnail))
                    .when(!item.duration_string.is_empty(), |tile| {
                        tile.child(
                            div()
                                .absolute()
                                .bottom(px(4.))
                                .right(px(4.))
                                .px_1p5()
                                .py_0p5()
                                .rounded(px(4.))
                                .bg(gpui_kit::black().opacity(0.78))
                                .text_size(px(10.))
                                .font_semibold()
                                .text_color(gpui_kit::white())
                                .child(item.duration_string.clone()),
                        )
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(fg)
                            .truncate()
                            .child(item.title.clone()),
                    )
                    .when(!item.channel.is_empty(), |col| {
                        col.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .truncate()
                                .child(item.channel.clone()),
                        )
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted.opacity(0.8))
                            .truncate()
                            .child(item.url.clone()),
                    ),
            )
            .child(
                h_flex_dir(cx)
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new(("search-open", row_idx))
                            .cursor_pointer()
                            .when(material, |button| button.primary())
                            .when(!material, |button| {
                                button
                                    .custom(
                                        gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                            .color(green)
                                            .foreground(white())
                                            .hover(green.opacity(0.88))
                                            .active(green.opacity(0.76)),
                                    )
                                    .bg(green)
                            })
                            .with_size(Size::Small)
                            .icon(LucideIcon::Download)
                            .label(open_label)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(SearchEvent::OpenVideoUrl(url_open.clone()));
                            })),
                    )
                    .child(
                        Button::new(("search-copy", row_idx))
                            .cursor_pointer()
                            .custom(
                                gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                    .color(blue)
                                    .foreground(white())
                                    .hover(blue.opacity(0.88))
                                    .active(blue.opacity(0.76)),
                            )
                            .bg(blue)
                            .with_size(Size::Small)
                            .icon(IconName::Copy)
                            .label(copy_label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                cx.write_to_clipboard(ClipboardItem::new_string(url_copy.clone()));
                                let msg = tr_or(
                                    &this.state.read(cx).translations,
                                    "urlCopiedToClipboard",
                                    "URL copied to clipboard",
                                )
                                .to_string();
                                window.push_notification(
                                    Notification::success(msg).placement(Anchor::BottomLeft),
                                    cx,
                                );
                            })),
                    ),
            )
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (palette, search_label, searching_label, no_results_label) = {
            let st = self.state.read(cx);
            let tr = &st.translations;
            (
                active_palette_or(&st.config.theme, cx),
                tr_or(tr, "youtubeSearch", "YouTube Search").to_string(),
                if st.ytdlp_update.is_running() {
                    tr_or(tr, "waitingForYtdlpUpdate", "Waiting for yt-dlp update…")
                        .to_string()
                } else {
                    tr_or(tr, "searching", "Searching...").to_string()
                },
                tr_or(tr, "noResultsFound", "No results found").to_string(),
            )
        };

        let box_main = palette.surface_color(palette.box_main);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let red = hsla(palette.red_btn);
        let blue = hsla(palette.blue_btn);
        let blue_bottom = hsla(palette.blue_btn_bottom);
        let border: Hsla = rgb(palette.box_separation)
            .blend(rgb(palette.blue_btn).opacity(0.20))
            .into();
        let query = self.query_input.read(cx);
        let focused = query.focus_handle(cx).is_focused(window);
        let empty = query.value().is_empty();
        let material = palette.uses_material_layout();

        let mut cards = Vec::with_capacity(self.results.len());
        for (idx, item) in self.results.iter().enumerate() {
            cards.push(self.render_result_card(idx, item, palette, cx));
        }

        v_flex()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .px_5()
            .pt(px(if material { 24. } else { 64. }))
            .pb_5()
            .gap(px(if material { 20. } else { 40. }))
            .text_color(fg)
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(1224.))
                    .px_3()
                    .mx_auto()
                    .flex_shrink_0()
                    .when(material, |toolbar| {
                        toolbar.child(
                            h_flex_dir(cx)
                                .w_full()
                                .max_w(px(580.))
                                .mx_auto()
                                .items_center()
                                .gap_2()
                                .child(
                                    div().flex_1().min_w_0().child(Input::new(&self.query_input)),
                                )
                                .child(
                                    Button::new("yt-search-submit")
                                        .primary()
                                        .icon(IconName::Search)
                                        .accessibility_label(search_label.clone())
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| this.run_search(cx))),
                                ),
                        )
                    })
                    .when(!material, |toolbar| toolbar.child(
                        v_flex().w(relative(0.8)).max_w(px(650.)).mx_auto().child(
                            h_flex_dir(cx)
                                // The original's 80% width excludes its 2 px border.
                                .mx(px(-2.))
                                .h(px(64.))
                                .px(px(2.))
                                .items_center()
                                .rounded(px(999.))
                                .border_2()
                                .border_color(if focused { blue } else { border })
                                .bg(box_main)
                                .shadow(vec![
                                    BoxShadow::new(
                                        px(0.),
                                        px(0.),
                                        blue.opacity(if focused { 0.18 } else { 0.08 }),
                                    )
                                    .blur_radius(px(if focused { 30. } else { 20. })),
                                    BoxShadow::new(
                                        px(0.),
                                        px(0.),
                                        blue.opacity(if focused { 0.08 } else { 0.05 }),
                                    )
                                    .blur_radius(px(if focused { 20. } else { 15. }))
                                    .inset(),
                                ])
                                .child(
                                    BaseButton::new("yt-search-submit")
                                        .accessibility_label(search_label)
                                        .size(px(56.))
                                        .flex_shrink_0()
                                        .relative()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .bg(blue_bottom)
                                        .shadow(vec![
                                            BoxShadow::new(px(0.), px(0.), blue.opacity(0.40))
                                                .blur_radius(px(20.)),
                                            BoxShadow::new(px(-18.), px(8.), blue.opacity(0.18))
                                                .blur_radius(px(65.))
                                                .spread_radius(px(16.)),
                                            BoxShadow::new(px(0.), px(0.), white().opacity(0.15))
                                                .blur_radius(px(12.))
                                                .inset(),
                                        ])
                                        .cursor_pointer()
                                        .hover(|style| {
                                            style.bg(blue_bottom.blend(white().opacity(0.1)))
                                        })
                                        .active(|style| style.opacity(0.95))
                                        .on_click(cx.listener(|this, _, _, cx| this.run_search(cx)))
                                        .child(
                                            svg()
                                                .absolute()
                                                .inset_0()
                                                .size_full()
                                                .path("svg/search-button-highlight.svg")
                                                .text_color(blue),
                                        )
                                        .child(
                                            svg()
                                                .size(px(24.))
                                                .path("svg/search-submit.svg")
                                                .text_color(white()),
                                        ),
                                )
                                .child(
                                    div().h_full().flex_1().min_w_0().child(
                                        Input::new(&self.query_input)
                                            .appearance(false)
                                            .bordered(false)
                                            .focus_bordered(false)
                                            .size_full()
                                            .px(px(20.))
                                            .py_0()
                                            .font_family("Inter")
                                            .font_normal()
                                            .text_size(rems(1.3))
                                            // The component uses the theme's 68% muted text.
                                            .when(empty, |input| input.opacity(0.45 / 0.68)),
                                    ),
                                ),
                        ),
                    )),
            )
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(980.))
                    .mx_auto()
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .when_some(self.error_message.as_ref(), |col, err| {
                        col.child(
                            div()
                                .w_full()
                                .px_4()
                                .py_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(red)
                                .bg(red.opacity(0.1))
                                .text_xs()
                                .text_color(red)
                                .child(err.clone()),
                        )
                    })
                    .child(
                        v_flex()
                            .w_full()
                            .flex_1()
                            .min_h_0()
                            .gap_2p5()
                            .smooth_y_scrollbar()
                            .when(!self.has_searched && !self.is_searching, |list| {
                                list.items_center()
                                    .justify_center()
                                    .child(self.render_empty_search(&palette, cx))
                            })
                            .when(self.is_searching, |list| {
                                list.items_center().justify_center().child(
                                    v_flex()
                                        .items_center()
                                        .gap_2()
                                        .py_10()
                                        .child(Spinner::new())
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(muted)
                                                .child(searching_label),
                                        ),
                                )
                            })
                            .when(
                                self.has_searched && !self.is_searching && self.results.is_empty(),
                                |list| {
                                    list.items_center().justify_center().child(
                                        v_flex()
                                            .items_center()
                                            .gap_2()
                                            .py_10()
                                            .text_color(muted)
                                            .child(Icon::new(LucideIcon::Search).size(px(44.)))
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_semibold()
                                                    .text_color(fg)
                                                    .child(no_results_label),
                                            ),
                                    )
                                },
                            )
                            .children(cards),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, px, test::TestWindowExt as _};

    fn result() -> SearchResultItem {
        SearchResultItem {
            id: "abc".to_string(),
            title: "Video".to_string(),
            channel: "Channel".to_string(),
            url: "https://www.youtube.com/watch?v=abc".to_string(),
            thumbnail: String::new(),
            duration: 60.,
            duration_string: "1:00".to_string(),
        }
    }

    #[gpui_kit::test]
    fn empty_search_shows_centered_hint_until_a_search_runs(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            SearchView::new(state, window, cx)
        });
        cx.simulate_resize(gpui_kit::size(px(800.), px(700.)));
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let empty = window.find("search-empty-state").bounds();
            assert!((empty.center().x - px(400.)).abs() <= px(2.));
            assert!(
                (px(300.)..px(500.)).contains(&empty.center().y),
                "{empty:?}"
            );

            view.update(cx, |view, cx| {
                view.has_searched = true;
                view.results = vec![result()];
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("search-empty-state").is_none());
        });
    }
}
