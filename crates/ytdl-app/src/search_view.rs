//! YouTube Search view (`html/index.html` `#view-search` & `src/renderer.js` `searchYoutube` equivalent).

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Disableable as _, Icon, IconName, Sizable as _, Size, StyledExt as _, v_flex,
};
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, EventEmitter, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, prelude::FluentBuilder as _, px, rgb,
};
use ytdl_core::i18n::Translations;
use ytdl_core::logs::LogLevel;
use ytdl_core::playlist::{SearchResultItem, search_youtube};

use crate::app_state::{AppState, h_flex_dir};
use crate::assets::thumbnail_img;
use crate::smooth_scroll::SmoothScrollElement as _;
use crate::themes::{ThemePalette, hsla, palette_for};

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
    toast: Option<String>,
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
            tr_or(&st.translations, "searchPlaceholder", "Search on YouTube...").to_string()
        };
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let sub = cx.subscribe_in(&query_input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.run_search(cx);
            }
        });

        Self {
            state,
            query_input,
            results: Vec::new(),
            has_searched: false,
            is_searching: false,
            error_message: None,
            toast: None,
            _subs: vec![sub],
        }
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
        self.toast = None;
        self.results.clear();
        cx.notify();

        let st = self.state.read(cx);
        let binaries = st.binaries.clone();
        let proxy = st.config.effective_proxy();
        let cookie_args = st.config.cookie_args();
        let logs = st.logs.clone();

        let task = cx.background_executor().spawn(async move {
            search_youtube(&binaries, &query, proxy.as_deref(), &cookie_args, Some(&logs))
        });

        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |view, cx| {
                view.is_searching = false;
                match res {
                    Ok(items) => view.results = items,
                    Err(err) => {
                        let msg = err.to_string();
                        view.state.read(cx).logs.push(LogLevel::Error, "search", &msg);
                        view.error_message = Some(msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_result_card(
        &self,
        row_idx: usize,
        item: &SearchResultItem,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let box_main = hsla(palette.box_main);
        let box_toggle = hsla(palette.box_toggle);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let blue = hsla(palette.blue_btn);
        let green = hsla(palette.green_btn);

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
                            .custom(
                                gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                    .color(green)
                                    .foreground(white())
                                    .hover(green.opacity(0.88))
                                    .active(green.opacity(0.76)),
                            )
                            .with_size(Size::Small)
                            .icon(LucideIcon::Download)
                            .label(open_label)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(SearchEvent::OpenVideoUrl(url_open.clone()));
                            })),
                    )
                    .child(
                        Button::new(("search-copy", row_idx))
                            .custom(
                                gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                    .color(blue)
                                    .foreground(white())
                                    .hover(blue.opacity(0.88))
                                    .active(blue.opacity(0.76)),
                            )
                            .with_size(Size::Small)
                            .icon(IconName::Copy)
                            .label(copy_label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(url_copy.clone()));
                                let msg = tr_or(
                                    &this.state.read(cx).translations,
                                    "urlCopiedToClipboard",
                                    "URL copied to clipboard",
                                )
                                .to_string();
                                this.toast = Some(msg);
                                cx.notify();
                            })),
                    ),
            )
    }
}

impl Render for SearchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (palette, title, search_label, searching_label, no_results_label) = {
            let st = self.state.read(cx);
            let tr = &st.translations;
            (
                *palette_for(&st.config.theme),
                tr_or(tr, "youtubeSearch", "YouTube Search").to_string(),
                tr_or(tr, "searchButton", "Search").to_string(),
                tr_or(tr, "searching", "Searching...").to_string(),
                tr_or(tr, "noResultsFound", "No results found").to_string(),
            )
        };

        let bg = hsla(palette.background);
        let box_main = hsla(palette.box_main);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let blue = hsla(palette.blue_btn);
        let green = hsla(palette.green_btn);
        let red = hsla(palette.red_btn);

        let mut cards = Vec::with_capacity(self.results.len());
        for (idx, item) in self.results.iter().enumerate() {
            cards.push(self.render_result_card(idx, item, palette, cx));
        }

        v_flex()
            .size_full()
            .p_5()
            .gap_4()
            .bg(bg)
            .text_color(fg)
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(980.))
                    .mx_auto()
                    .flex_1()
                    .gap_4()
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(div().text_lg().font_semibold().child(title))
                            .when(!self.results.is_empty(), |row| {
                                row.child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(px(6.))
                                        .bg(box_main)
                                        .border_1()
                                        .border_color(border)
                                        .text_xs()
                                        .text_color(muted)
                                        .child(format!("{} results", self.results.len())),
                                )
                            }),
                    )
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex_1()
                                    .child(
                                        Input::new(&self.query_input)
                                            .cleanable(true)
                                            .prefix(IconName::Search),
                                    ),
                            )
                            .child(
                                Button::new("yt-search-submit")
                                    .custom(
                                        gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                            .color(blue)
                                            .foreground(white())
                                            .hover(blue.opacity(0.88))
                                            .active(blue.opacity(0.76)),
                                    )
                                    .with_size(Size::Medium)
                                    .icon(IconName::Search)
                                    .label(search_label)
                                    .disabled(self.is_searching)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.run_search(cx);
                                    })),
                            ),
                    )
                    .when_some(self.toast.as_ref(), |col, msg| {
                        col.child(
                            h_flex_dir(cx)
                                .w_full()
                                .px_3()
                                .py_2()
                                .items_center()
                                .justify_between()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(green)
                                .text_xs()
                                .text_color(green)
                                .child(msg.clone())
                                .child(
                                    Button::new("search-toast-close")
                                        .ghost()
                                        .with_size(Size::XSmall)
                                        .icon(IconName::Close)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toast = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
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
                            .min_h(px(240.))
                            .gap_2p5()
                            .smooth_y_scrollbar()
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
                            .when(!self.is_searching && self.results.is_empty(), |list| {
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
                                                .child(if self.has_searched {
                                                    no_results_label
                                                } else {
                                                    "Search YouTube".to_string()
                                                }),
                                        )
                                        .when(!self.has_searched, |col| {
                                            col.child(
                                                div()
                                                    .text_xs()
                                                    .child("Type keywords and press Enter or click Search."),
                                            )
                                        }),
                                )
                            })
                            .children(cards),
                    ),
            )
    }
}
