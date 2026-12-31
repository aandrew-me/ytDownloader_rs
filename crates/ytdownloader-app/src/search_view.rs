//! YouTube Search view (`html/index.html` `#view-search` & `src/search.js` `searchYoutube` equivalent).

use crate::select_choice::filter_menu;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, IconName, Sizable as _, Size, StyledExt as _, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, Window, div, prelude::FluentBuilder as _, px,
    rems,
};
use ytdownloader_core::logs::LogLevel;
use ytdownloader_core::playlist::{SEARCH_PAGE_SIZE, SearchResultItem, search_youtube_page_with_cancel};
use ytdownloader_core::ytdlp::CancelHandle;

use crate::app_state::{AppState, copy_url, h_flex_dir, wait_for_ytdlp_update};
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
    request: u64,
    submitted: String,
    offset: usize,
    more: bool,
    duration: usize,
    order: usize,
    active: Option<CancelHandle>,
    workers: usize,
    remember: bool,
    remember_request: bool,
    history_error: bool,
    error_message: Option<String>,
    show_details: bool,
    _query_subscription: Subscription,
}

impl SearchView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = state
            .read(cx)
            .translations
            .t("searchPlaceholder")
            .to_owned();
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let sub = cx.subscribe_in(
            &query_input,
            window,
            |this, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::PressEnter { .. } => this.run_search(cx),
                InputEvent::Change if this.query_input.read(cx).value().is_empty() => {
                    this.run_search(cx)
                }
                _ => cx.notify(),
            },
        );

        Self {
            state,
            query_input,
            results: Vec::new(),
            request: 0,
            submitted: String::new(),
            offset: 0,
            more: false,
            duration: 0,
            order: 0,
            active: None,
            workers: 0,
            remember: false,
            remember_request: false,
            history_error: false,
            error_message: None,
            show_details: false,
            _query_subscription: sub,
        }
    }

    pub(crate) fn is_searching_now(&self) -> bool {
        self.active.is_some() || self.workers != 0
    }

    fn run_search(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.active.take() {
            cancel.cancel();
        }
        self.remember_request = self.remember;
        self.submitted = self.query_input.read(cx).value().trim().to_owned();
        self.offset = 0;
        self.duration = 0;
        self.order = 0;
        self.more = false;
        self.results.clear();
        self.error_message = None;
        if self.submitted.is_empty() {
            self.request = self.request.wrapping_add(1);
            cx.notify();
            return;
        }
        self.fetch_page(cx);
    }

    fn fetch_page(&mut self, cx: &mut Context<Self>) {
        if self.active.is_some() || self.submitted.is_empty() {
            return;
        }
        self.request = self.request.wrapping_add(1);
        let request = self.request;
        let query = self.submitted.clone();
        let offset = self.offset;
        self.show_details = false;
        let cancel = CancelHandle::new();
        self.active = Some(cancel.clone());
        self.error_message = None;
        cx.notify();
        let st = self.state.read(cx);
        let binaries = st.binaries.clone();
        let proxy = st.proxy_url();
        let Ok(cookie_args) = st.config.cookie_args() else {
            self.active = None;
            self.more = true;
            self.error_message = Some(ytdownloader_core::config::COOKIE_PREPARATION_ERROR.into());
            cx.notify();
            return;
        };
        let logs = st.logs.clone();

        let state_entity = self.state.clone();
        cx.spawn(async move |this, cx| {
            wait_for_ytdlp_update(&state_entity, cx).await;
            if cancel.is_cancelled() {
                return;
            }
            // Superseded children still hold the executable until capture returns.
            let current = this.update(cx, |view, _| {
                if view.request != request {
                    return false;
                }
                view.workers += 1;
                true
            });
            if !matches!(current, Ok(true)) {
                return;
            }
            let task = cx.background_executor().spawn(async move {
                search_youtube_page_with_cancel(
                    &binaries,
                    &query,
                    offset,
                    proxy.as_deref(),
                    &cookie_args,
                    Some(&logs),
                    &cancel,
                )
            });
            let res = task.await;
            let _ = this.update(cx, |view, cx| {
                view.workers -= 1;
                view.apply_page(request, res, cx);
            });
        })
        .detach();
    }

    fn apply_page(
        &mut self,
        request: u64,
        res: Result<Vec<SearchResultItem>, ytdownloader_core::ytdlp::YtdlError>,
        cx: &mut Context<Self>,
    ) {
        if request != self.request {
            return;
        }
        self.active = None;
        match res {
            Ok(items) => {
                if self.offset == 0 && self.remember_request {
                    let query = self.submitted.clone();
                    self.edit_recent(cx, |recent| {
                        recent.retain(|q| q != &query);
                        recent.insert(0, query);
                        recent.truncate(8);
                    });
                }
                self.more = items.len() == SEARCH_PAGE_SIZE;
                self.offset += items.len();
                for item in items {
                    if !self.results.iter().any(|existing| existing.url == item.url) {
                        self.results.push(item);
                    }
                }
            }
            Err(err) => {
                self.more = true;
                let msg = err.to_string();
                self.state
                    .read(cx)
                    .logs
                    .push(LogLevel::Error, "search", &msg);
                self.error_message = Some(msg);
            }
        }
        cx.notify();
    }

    fn render_empty_search(&self, palette: &ThemePalette, cx: &App) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;

        let hint = tr.t("searchHint").to_owned();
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
                div().text_color(muted).child(
                    Icon::new(LucideIcon::Search).size(rems(if material { 2. } else { 3. })),
                ),
            )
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
        item: &SearchResultItem,
        palette: ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let box_main = palette.surface_color(palette.box_main);
        let box_toggle = palette.surface_color(palette.box_toggle);
        let border = palette.surface_border();
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let blue = hsla(palette.blue_btn);
        let tr = &self.state.read(cx).translations;
        let mut metadata = Vec::new();
        if !item.channel.is_empty() {
            metadata.push(item.channel.clone());
        }
        if let Some(views) = item.view_count {
            metadata.push(format!("{} {views}", tr.t("searchViews")));
        }
        if item.published > 0
            && let Ok(time) = jiff::Timestamp::from_second(item.published)
        {
            let zone = if item.date_only {
                jiff::tz::TimeZone::UTC
            } else {
                jiff::tz::TimeZone::system()
            };
            metadata.push(time.to_zoned(zone).date().to_string());
        }
        let duration = div()
            .absolute()
            .bottom_1()
            .right_1()
            .px_1p5()
            .py_0p5()
            .rounded_sm()
            .bg(gpui_kit::black().opacity(0.78))
            .text_xs()
            .font_semibold()
            .text_color(gpui_kit::white())
            .child(item.duration_string.clone());
        let thumbnail = div()
            .w(px(120.))
            .h(px(68.))
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .rounded_lg()
            .bg(box_toggle)
            .child(thumbnail_img(&item.thumbnail))
            .when(!item.duration_string.is_empty(), |tile| {
                tile.child(duration)
            });
        let info = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .text_base()
                    .font_semibold()
                    .text_color(fg)
                    .truncate()
                    .child(item.title.clone()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .truncate()
                    .child(metadata.join(" · ")),
            );

        let url = SharedString::from(item.url.clone());
        let download_url = url.clone();
        let download = Button::new("search-open")
            .when(palette.uses_material_layout(), |button| button.primary())
            .when(!palette.uses_material_layout(), |button| button.success())
            .with_size(Size::Small)
            .icon(LucideIcon::Download)
            .tooltip(tr.t("download").to_owned())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(SearchEvent::OpenVideoUrl(download_url.to_string()));
            }));
        let youtube = url.clone();
        let open = Button::new("youtube")
            .ghost()
            .icon(LucideIcon::ExternalLink)
            .tooltip(tr.t("searchOpenYoutube").to_owned())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                if crate::assets::is_http_url(&youtube) {
                    cx.open_url(&youtube);
                }
            }));
        let link = url.clone();
        let copy = Button::new("search-copy")
            .primary()
            .with_size(Size::Small)
            .icon(IconName::Copy)
            .tooltip(tr.t("copyUrl").to_owned())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                let tr = this.state.read(cx).translations.clone();
                copy_url(&link, &tr, window, cx);
            }));
        let actions = h_flex_dir(cx)
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(download)
            .child(open)
            .child(copy);

        h_flex_dir(cx)
            .id(url.clone())
            .flex_shrink_0()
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
                cx.emit(SearchEvent::OpenVideoUrl(url.to_string()));
            }))
            .child(thumbnail)
            .child(info)
            .child(actions)
    }

    fn render_query_controls(
        &self,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let focused = self
            .query_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let border = if focused {
            hsla(palette.blue_btn)
        } else {
            palette.surface_border()
        };
        let row = h_flex_dir(cx)
            .w_full()
            .items_center()
            .p_1()
            .gap_2()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(palette.surface_color(palette.box_main))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.query_input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .cleanable(true)
                        .prefix(IconName::Search),
                ),
            )
            .child(
                Button::new("yt-search-submit")
                    .primary()
                    .px_5()
                    .label(tr.t("navSearch").to_string())
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.run_search(cx))),
            );
        v_flex()
            .w_full()
            .gap_4()
            .child(
                div()
                    .text_2xl()
                    .font_semibold()
                    .child(tr.t("youtubeSearch").to_owned()),
            )
            .child(row)
            .child(
                Checkbox::new("remember-searches")
                    .label(tr.t("searchRemember").to_owned())
                    .checked(self.remember)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.remember = *checked;
                        cx.notify();
                    })),
            )
            .when(self.history_error, |col| {
                col.child(
                    div()
                        .text_sm()
                        .text_color(hsla(palette.red_btn))
                        .child(tr.t("searchSaveFailed").to_owned()),
                )
            })
    }

    fn recent_queries(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let st = self.state.read(cx);
        let tr = &st.translations;
        let header = h_flex_dir(cx)
            .justify_between()
            .items_center()
            .child(div().font_semibold().child(tr.t("searchRecent").to_owned()))
            .child(
                Button::new("clear-recent")
                    .ghost()
                    .label(tr.t("searchClear").to_owned())
                    .on_click(cx.listener(|this, _, _, cx| this.remove_recent(None, cx))),
            );
        v_flex().gap_1().child(header).children(
            st.config
                .recent_youtube_searches
                .iter()
                .enumerate()
                .map(|(i, term)| {
                    let query = term.clone();
                    h_flex_dir(cx)
                        .items_center()
                        .gap_2()
                        .child(
                            gpui_kit::base::Button::new(("reuse", i))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .py_2()
                                .gap_2()
                                .items_center()
                                .accessibility_label(term.clone())
                                .child(Icon::new(crate::assets::AppIcon::NavHistory))
                                .child(div().flex_1().min_w_0().truncate().child(term.clone()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.query_input.update(cx, |input, cx| {
                                        input.set_value(query.clone(), window, cx)
                                    });
                                    this.run_search(cx);
                                })),
                        )
                        .child(
                            Button::new(("remove-query", i))
                                .ghost()
                                .icon(IconName::Close)
                                .accessibility_label(tr.t("delete").to_owned())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_recent(Some(i), cx)
                                })),
                        )
                }),
        )
    }

    fn remove_recent(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.edit_recent(cx, |recent| {
            match index {
                Some(i) if i < recent.len() => {
                    recent.remove(i);
                }
                None => recent.clear(),
                _ => (),
            }
        });
        cx.notify();
    }

    fn edit_recent(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Vec<String>)) {
        self.history_error = self.state.update(cx, |state, _| {
            let previous = state.config.recent_youtube_searches.clone();
            edit(&mut state.config.recent_youtube_searches);
            if previous != state.config.recent_youtube_searches && state.try_save().is_err() {
                state.config.recent_youtube_searches = previous;
                return true;
            }
            false
        });
    }

    fn visible_results(&self) -> Vec<&SearchResultItem> {
        let mut items: Vec<_> = self
            .results
            .iter()
            .filter(|item| match self.duration {
                1 => item.duration > 0. && item.duration < 240.,
                2 => (240.0..=1200.0).contains(&item.duration),
                3 => item.duration > 1200.,
                _ => true,
            })
            .collect();
        match self.order {
            1 => items.sort_by_key(|item| std::cmp::Reverse(item.published)),
            2 => items.sort_by_key(|item| std::cmp::Reverse(item.view_count)),
            _ => {}
        }
        items
    }

    fn render_filters(&self, visible: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let tr = &self.state.read(cx).translations;
        let count = if self.duration == 0 {
            visible.to_string()
        } else {
            format!("{} / {}", visible, self.results.len())
        };
        h_flex_dir(cx)
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(
                div()
                    .flex_1()
                    .child(format!("{}  {count}", tr.t("searchResultsLabel"))),
            )
            .child(filter_menu(
                Button::new("duration"),
                tr.t("duration"),
                vec![
                    tr.t("duration").into(),
                    "< 4:00".into(),
                    "4:00 – 20:00".into(),
                    "> 20:00".into(),
                ],
                self.duration,
                |view, i, _| view.duration = i,
                cx,
            ))
            .child(filter_menu(
                Button::new("order"),
                tr.t("searchSort"),
                ["searchRelevance", "searchNewest", "searchViews"]
                    .map(|k| tr.t(k).to_owned())
                    .into(),
                self.order,
                |view, i, _| view.order = i,
                cx,
            ))
    }

    fn render_error(
        &self,
        message: &str,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let tr = &self.state.read(cx).translations;
        let red = hsla(palette.red_btn);
        let details = Button::new("search-error-details")
            .ghost()
            .label(tr.t("errorDetails").to_owned())
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_details = !this.show_details;
                cx.notify();
            }));
        let summary = h_flex_dir(cx)
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(tr.t("errorSearch").to_owned()),
            )
            .child(details);
        v_flex()
            .gap_2()
            .w_full()
            .px_4()
            .py_3()
            .rounded_lg()
            .border_1()
            .border_color(red)
            .bg(red.opacity(0.1))
            .text_sm()
            .child(summary)
            .when(self.show_details, |col| {
                col.child(
                    div()
                        .text_xs()
                        .whitespace_normal()
                        .child(message.to_owned()),
                )
            })
    }

    fn render_results_region(
        &self,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let state = self.state.read(cx);
        let tr = &state.translations;
        let list = v_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap_2p5()
            .smooth_y_scrollbar();
        if self.submitted.is_empty() {
            return if state.config.recent_youtube_searches.is_empty() {
                list.items_center()
                    .justify_center()
                    .child(self.render_empty_search(palette, cx))
            } else {
                list.child(self.recent_queries(cx))
            }
            .into_any_element();
        }

        let visible = self.visible_results();
        let count = visible.len();
        let cards = visible
            .into_iter()
            .map(|item| self.render_result_card(item, *palette, cx));
        let mut list = list.children(cards);
        if self.active.is_some() {
            let key = if state.ytdlp_update.is_running() {
                "waitingForYtdlpUpdate"
            } else {
                "searching"
            };
            list = list.child(
                v_flex()
                    .items_center()
                    .gap_2()
                    .py_10()
                    .child(Spinner::new())
                    .child(div().text_sm().child(tr.t(key).to_owned())),
            );
        } else {
            if count == 0 && self.error_message.is_none() {
                list = list.child(
                    v_flex()
                        .items_center()
                        .gap_2()
                        .py_10()
                        .child(Icon::new(LucideIcon::Search).size(px(44.)))
                        .child(
                            div()
                                .font_semibold()
                                .child(tr.t("noResultsFound").to_owned()),
                        ),
                );
            }
            if self.more {
                list = list.child(
                    Button::new("load-more")
                        .outline()
                        .label(if self.error_message.is_some() {
                            tr.t("retry").to_owned()
                        } else {
                            tr.t("searchLoadMore").to_owned()
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.fetch_page(cx))),
                );
            }
        }

        v_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap_4()
            .when_some(self.error_message.as_deref(), |col, err| {
                col.child(self.render_error(err, palette, cx))
            })
            .when(!self.results.is_empty(), |col| {
                col.child(self.render_filters(count, cx))
            })
            .child(list)
            .into_any_element()
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = active_palette_or(&self.state.read(cx).config.theme, cx);
        let fg = hsla(palette.text);
        v_flex()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .px_8()
            .pt_6()
            .max_w(px(1044.))
            .mx_auto()
            .pb_5()
            .gap_4()
            .text_color(fg)
            .child(self.render_query_controls(&palette, window, cx))
            .child(self.render_results_region(&palette, cx))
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
            ..Default::default()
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
                view.submitted = "sample".into();
                view.results = vec![result()];
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("search-empty-state").is_none());
        });
    }

    #[gpui_kit::test]
    fn filters_duration_and_sorts_without_changing_relevance(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            SearchView::new(state, window, cx)
        });
        cx.update(|_, cx| {
            view.update(cx, |view, _| {
                view.results = [239., 240., 1200., 1201.]
                    .into_iter()
                    .enumerate()
                    .map(|(i, duration)| SearchResultItem {
                        duration,
                        published: i as i64,
                        view_count: Some([1, 4, 3, 2][i]),
                        ..result()
                    })
                    .collect();
                for (filter, count) in [(1, 1), (2, 2), (3, 1), (0, 4)] {
                    view.duration = filter;
                    assert_eq!(view.visible_results().len(), count);
                }
                for (order, first) in [(1, 1201.), (2, 240.), (0, 239.)] {
                    view.order = order;
                    assert_eq!(view.visible_results()[0].duration, first);
                }
            })
        });
    }

    #[gpui_kit::test]
    fn pagination_counts_duplicates_and_clear_discards_pending_results(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            SearchView::new(state, window, cx)
        });
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.submitted = "sample".into();
                view.apply_page(0, Err(ytdownloader_core::ytdlp::YtdlError::YtDlpNotFound), cx);
                assert!(view.more);
                assert_eq!(view.offset, 0);
                let page = (0..SEARCH_PAGE_SIZE)
                    .map(|i| SearchResultItem {
                        url: format!("https://www.youtube.com/watch?v=sample{i}"),
                        ..result()
                    })
                    .collect();
                view.apply_page(0, Ok(page), cx);
                assert!(view.more);
                assert!(view.state.read(cx).config.recent_youtube_searches.is_empty());
                assert_eq!(view.offset, SEARCH_PAGE_SIZE);
                view.duration = 1;
                view.order = 2;
            });
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.try_find("load-more").is_some());
            view.update(cx, |view, cx| {
                let duplicate = view.results[0].clone();
                view.apply_page(0, Ok(vec![duplicate, result()]), cx);
                assert_eq!(view.offset, SEARCH_PAGE_SIZE + 2);
                assert_eq!(view.results.len(), SEARCH_PAGE_SIZE + 1);
                assert_eq!((view.duration, view.order), (1, 2));
                assert!(!view.more);
            });
            window.render_frame(cx);
            assert!(window.try_find("load-more").is_none());
            view.update(cx, |view, cx| {
                let cancel = CancelHandle::new();
                view.active = Some(cancel.clone());
                view.workers = 1;
                view.run_search(cx);
                assert!(cancel.is_cancelled());
                assert!(view.is_searching_now());
                view.workers -= 1;
                view.apply_page(0, Ok(vec![result()]), cx);
                assert!(view.results.is_empty());
                assert!(!view.is_searching_now());
                assert!(view.submitted.is_empty());
            });
        });
    }
}
