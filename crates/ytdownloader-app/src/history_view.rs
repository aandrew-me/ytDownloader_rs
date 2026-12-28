//! Download History view (`html/index.html` `#view-history` & `src/history_ui.js` equivalent).

use std::path::Path;
use std::rc::Rc;

use crate::select_choice::filter_menu;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{
    Disableable as _, Icon, IconName, Sizable as _, Size, StyledExt as _, WindowExt as _, v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, DispatchPhase, Entity, HitboxBehavior, InteractiveElement as _,
    IntoElement, ListAlignment, ListOffset, ListState, ParentElement as _, Render, ScrollEvent,
    SharedString, Styled as _, Subscription, TestSupportExt as _, Window, canvas, div, list,
    prelude::FluentBuilder as _, px,
};
use ytdownloader_core::history::{HistoryItem, format_display_date, format_duration_short};
use ytdownloader_core::utils::format_bytes;
use ytdownloader_core::ytdlp::reveal_in_file_manager;

use crate::app_state::{AppState, copy_url, h_flex_dir};
use crate::assets::{AppIcon, is_http_url, thumbnail_img};
use crate::smooth_scroll::smooth_scroll_listener;
use crate::themes::{ThemePalette, active_palette_or, hsla};

#[derive(Clone)]
enum HistoryRemoval {
    DeleteItem { id: String, title: String },
    ClearAll,
}

pub struct HistoryView {
    state: Entity<AppState>,
    search_input: Entity<InputState>,
    formats: Vec<String>,
    format: String,
    media: usize,
    order: usize,
    list_state: ListState,
    filtered_items: Rc<Vec<HistoryItem>>,
    history_dirty: bool,
    load_warning_shown: bool,
    toast: Option<(String, bool)>,
    _subs: Vec<Subscription>,
}

fn media_type(item: &HistoryItem) -> &str {
    if let Some(kind @ ("audio" | "video")) = item.extra.get("mediaType").and_then(|v| v.as_str()) {
        return kind;
    }
    match item.format.to_ascii_lowercase().as_str() {
        "mp3" | "m4a" | "opus" | "wav" | "flac" | "alac" | "ogg" | "aac" | "oga" | "aiff"
        | "wma" | "mka" => "audio",
        "auto" | "mp4" | "webm" | "mkv" | "avi" | "mov" | "m4v" | "flv" | "wmv" | "ts" | "3gp"
        | "mpg" | "mpeg" => "video",
        _ => "",
    }
}

fn downloaded_at(item: &HistoryItem) -> Option<jiff::Timestamp> {
    i64::try_from(item.timestamp)
        .ok()
        .filter(|&n| n > 0)
        .and_then(|n| jiff::Timestamp::from_millisecond(n).ok())
        .or_else(|| item.download_date.parse().ok())
}

fn local_day(item: &HistoryItem) -> String {
    downloaded_at(item)
        .map(|t| t.to_zoned(jiff::tz::TimeZone::system()).date().to_string())
        .unwrap_or_else(|| format_display_date(&item.download_date))
}

fn sort_history(items: &mut [&HistoryItem], order: usize) {
    use std::cmp::Reverse;
    match order {
        1 => items.sort_by_cached_key(|item| downloaded_at(item).unwrap_or(jiff::Timestamp::MAX)),
        2 => items.sort_by_cached_key(|item| item.title.to_lowercase()),
        3 => items.sort_by_key(|item| Reverse(item.file_size)),
        _ => items.sort_by_cached_key(|item| Reverse(downloaded_at(item))),
    }
}

// Thumbnail, vertical padding and the bottom divider.
const HISTORY_ROW_HEIGHT: gpui_kit::Pixels = px(54. + 2. * 13. + 1.);

impl HistoryView {
    fn render_header(
        &self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let state = self.state.read(cx);
        let tr = &state.translations;
        let heading = h_flex_dir(cx)
            .items_center()
            .gap_3()
            .child(
                div()
                    .text_2xl()
                    .font_bold()
                    .child(tr.t("history").to_owned()),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(hsla(palette.text).opacity(0.75))
                    .child(self.filtered_items.len().to_string()),
            );
        let view = cx.weak_entity();
        let csv = tr.t("exportAsCsv").to_owned();
        let json = tr.t("exportAsJson").to_owned();
        let clear = tr.t("clearAllHistory").to_owned();
        let options = Button::new("history-options")
            .ghost()
            .when(!state.history.items().is_empty(), |button| button.cursor_pointer())
            .with_size(Size::Size(px(36.)))
            .icon(LucideIcon::Ellipsis)
            .accessibility_label(tr.t("moreOptions").to_owned())
            .disabled(state.history.items().is_empty())
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu;
                for (label, icon, as_csv) in [
                    (&csv, LucideIcon::FileSpreadsheet, true),
                    (&json, LucideIcon::FileText, false),
                ] {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label.clone()).icon(icon).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| this.export_history(as_csv, cx));
                        },
                    ));
                }
                let view = view.clone();
                menu.separator().item(
                    PopupMenuItem::new(clear.clone())
                        .icon(AppIcon::Trash)
                        .danger()
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.confirm_removal(HistoryRemoval::ClearAll, window, cx);
                            });
                        }),
                )
            });

        h_flex_dir(cx)
            .w_full()
            .items_center()
            .justify_between()
            .child(heading)
            .child(options)
    }

    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = state
            .read(cx)
            .translations
            .t("searchByTitleOrUrl")
            .to_owned();
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let search_sub = cx.subscribe(&search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.reset_filters_scroll();
                cx.notify();
            }
        });
        let history_sub = cx.observe(&state, |this, _, cx| {
            this.history_dirty = true;
            cx.notify();
        });

        Self {
            state,
            search_input,
            formats: Vec::new(),
            format: String::new(),
            media: 0,
            order: 0,
            list_state: ListState::new(0, ListAlignment::Top, px(120.)),
            filtered_items: Rc::default(),
            history_dirty: true,
            load_warning_shown: false,
            toast: None,
            _subs: vec![search_sub, history_sub],
        }
    }

    fn refresh_history(&mut self, cx: &App) {
        if !self.history_dirty {
            return;
        }
        self.history_dirty = false;
        let history = &self.state.read(cx).history;
        if !self.load_warning_shown
            && let Some(err) = history.load_error()
        {
            self.toast = Some((err.to_owned(), true));
            self.load_warning_shown = true;
        }
        let search = self.search_input.read(cx).value();
        let media = ["", "video", "audio"][self.media];
        let matches = |item: &HistoryItem| media.is_empty() || media_type(item) == media;
        self.formats = history
            .items()
            .iter()
            .filter(|i| matches(i))
            .map(|i| i.format.to_ascii_lowercase())
            .filter(|f| !f.is_empty() && f != "unknown")
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if !self.formats.contains(&self.format) {
            self.format.clear();
        }
        let mut items = history.filter(&search, &self.format);
        items.retain(|i| matches(i));
        sort_history(&mut items, self.order);
        if !items.iter().copied().eq(self.filtered_items.iter()) {
            let scroll_top = self.list_state.logical_scroll_top();
            self.list_state
                .reset_with_uniform_height(items.len(), HISTORY_ROW_HEIGHT);
            self.list_state.scroll_to(scroll_top);
            self.filtered_items = Rc::new(items.into_iter().cloned().collect());
        }
    }

    fn reset_filters_scroll(&mut self) {
        self.history_dirty = true;
        self.list_state.scroll_to(ListOffset::default());
    }

    fn render_download_list(
        &self,
        palette: ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let previous_width = self.list_state.viewport_bounds().size.width;
        let compact = previous_width > px(0.) && previous_width <= px(520.);
        let today = jiff::Zoned::now().date();
        let items = self.filtered_items.clone();
        let view = cx.entity();
        let list = list(self.list_state.clone(), move |index, _, cx| {
            view.update(cx, |this, cx| {
                let day = local_day(&items[index]);
                let heading = this.order < 2
                    && !day.is_empty()
                    && (index == 0 || local_day(&items[index - 1]) != day);
                div()
                    .when(heading, |row| {
                        let tr = &this.state.read(cx).translations;
                        let label = match day.parse::<jiff::civil::Date>() {
                            Ok(date) if date == today => tr.t("today").to_owned(),
                            Ok(date) if date.tomorrow().ok() == Some(today) => {
                                tr.t("yesterday").to_owned()
                            }
                            Ok(date) if tr.locale.starts_with("en") => {
                                date.strftime("%b %-d, %Y").to_string()
                            }
                            _ => day,
                        };
                        row.child(
                            div()
                                .pt_6()
                                .pb_2()
                                .text_size(px(15.))
                                .font_bold()
                                .child(label),
                        )
                    })
                    .child(this.render_history_item(index, &items[index], palette, compact, cx))
                    .into_any_element()
            })
        })
        .size_full();

        let on_scroll =
            smooth_scroll_listener("history-wheel".into(), &self.list_state, window, cx);
        let state = self.list_state.clone();
        div()
            .id("history-list")
            .test_support()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(list)
            .child(
                canvas(
                    move |bounds, window, _| {
                        // GPUI discards height estimates when the list width changes.
                        if previous_width != bounds.size.width {
                            state.with_uniform_item_height(HISTORY_ROW_HEIGHT);
                            window.request_animation_frame();
                        }
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |_, hitbox, window, _| {
                        // Handle the wheel before GPUI's list applies its default scroll step.
                        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture
                                && hitbox.should_handle_scroll(window)
                            {
                                on_scroll(event, window, cx);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::vertical(&self.list_state)
                        .id("history-scrollbar")
                        .viewport_from_layout(),
                ),
            )
    }

    fn confirm_removal(
        &self,
        removal: HistoryRemoval,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tr = &self.state.read(cx).translations;
        let (label, prompt) = match &removal {
            HistoryRemoval::DeleteItem { title, .. } => {
                let prompt = tr.t("confirmDeleteHistoryItem");
                (tr.t("delete"), format!("{prompt} ({title})"))
            }
            HistoryRemoval::ClearAll => (
                tr.t("clearAllHistory"),
                tr.t("confirmClearAllHistory").to_owned(),
            ),
        };
        let label = SharedString::from(label.to_owned());
        let cancel = SharedString::from(tr.t("cancel").to_owned());
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            let removal = removal.clone();
            alert
                .centered()
                .entrance(DialogEntrance::Fade)
                .confirm()
                .title(label.clone())
                .description(prompt.clone())
                .ok_text(label.clone())
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(cancel.clone())
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        let result = this.state.update(cx, |st, _| match &removal {
                            HistoryRemoval::DeleteItem { id, .. } => {
                                st.history.remove_item(id).map(|_| ())
                            }
                            HistoryRemoval::ClearAll => st.history.clear(),
                        });
                        this.history_dirty = true;
                        if let Err(err) = result {
                            this.toast = Some((format!("History update failed: {err}"), true));
                        }
                        cx.notify();
                    });
                    true
                })
        });
    }

    fn export_history(&mut self, as_csv: bool, cx: &mut Context<Self>) {
        let (dir, default_name, contents) = {
            let st = self.state.read(cx);
            if st.history.items().is_empty() {
                self.toast = Some(("No history to export.".into(), true));
                cx.notify();
                return;
            }
            let payload = if as_csv {
                st.history.export_csv()
            } else {
                st.history.export_json()
            };
            let name = if as_csv {
                "download_history.csv"
            } else {
                "download_history.json"
            };
            (st.download_dir(), name, payload)
        };

        let rx = cx.prompt_for_new_path(&dir, Some(default_name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(target_path))) = rx.await {
                let write_res = std::fs::write(&target_path, contents);
                let _ = this.update(cx, |view, cx| {
                    match write_res {
                        Ok(()) => {
                            view.toast = Some((
                                format!("Exported history to {}", target_path.display()),
                                false,
                            ));
                        }
                        Err(err) => {
                            view.toast = Some((format!("Export failed: {err}"), true));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn render_history_item(
        &self,
        row_idx: usize,
        item: &HistoryItem,
        palette: ThemePalette,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let box_toggle = palette.surface_color(palette.box_toggle);
        let border = palette.surface_border();
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.74);
        let audio = media_type(item) == "audio";
        let accent = hsla(if audio {
            palette.green_btn
        } else {
            palette.blue_btn
        });
        let tr = &self.state.read(cx).translations;
        let format = if item.format.eq_ignore_ascii_case("auto") {
            tr.t("auto").to_owned()
        } else {
            item.format.to_ascii_uppercase()
        };
        let mut details = Vec::new();
        if item.file_size > 0 {
            details.push(format_bytes(item.file_size));
        }
        if item.duration > 0. {
            details.push(format_duration_short(item.duration));
        }
        if self.order >= 2 {
            details.push(local_day(item));
        }
        if let Some(time) = downloaded_at(item) {
            details.push(
                time.to_zoned(jiff::tz::TimeZone::system())
                    .strftime(if tr.locale.starts_with("en") {
                        "%-I:%M %p"
                    } else {
                        "%H:%M"
                    })
                    .to_string(),
            );
        }
        let thumbnail = v_flex()
            .id(("history-thumbnail", row_idx))
            .test_support()
            .w(px(if audio || compact { 54. } else { 96. }))
            .h(px(54.))
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .rounded(px(6.))
            .bg(box_toggle);
        let thumbnail = if is_http_url(&item.thumbnail) {
            thumbnail.child(thumbnail_img(&item.thumbnail))
        } else {
            let icon = if audio {
                LucideIcon::Music
            } else {
                LucideIcon::Video
            };
            thumbnail
                .items_center()
                .justify_center()
                .text_color(fg.opacity(0.85))
                .child(Icon::new(icon).size_5())
        };
        let thumbnail = h_flex_dir(cx)
            .w(px(if compact { 54. } else { 96. }))
            .flex_shrink_0()
            .justify_center()
            .child(thumbnail);
        let metadata = h_flex_dir(cx)
            .flex_wrap()
            .items_center()
            .gap_2()
            .text_size(px(13.))
            .text_color(muted)
            .when(!format.is_empty() && format != "UNKNOWN", |row| {
                row.child(
                    div()
                        .px_1p5()
                        .rounded_sm()
                        .py(px(2.))
                        .text_size(px(11.))
                        .font_bold()
                        .bg(accent.opacity(0.16))
                        .text_color(fg)
                        .child(format),
                )
            })
            .child(details.join(" · "));
        let info = v_flex()
            .id(("history-info", row_idx))
            .test_support()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .child(
                div()
                    .text_size(px(15.))
                    .font_semibold()
                    .text_color(fg)
                    .whitespace_normal()
                    .line_height(px(21.))
                    .line_clamp(2)
                    .child(item.title.clone()),
            )
            .child(metadata);

        h_flex_dir(cx)
            .id(("hist-item", row_idx))
            .test_support()
            .w_full()
            .when(!compact, |row| row.px_2())
            .py(px(13.))
            .gap(px(if compact { 8. } else { 16. }))
            .items_center()
            .border_b_1()
            .border_color(border.opacity(0.8))
            .hover(|s| s.bg(palette.surface_color(palette.box_main)))
            .child(thumbnail)
            .child(info)
            .child(self.render_item_actions(row_idx, item, cx))
    }

    fn render_item_actions(
        &self,
        index: usize,
        item: &HistoryItem,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let tr = &self.state.read(cx).translations;
        let action = |id: &'static str| {
            // GPUI sizes the icon at 75% of the button preset. Keep the hit area independent.
            Button::new((id, index))
                .ghost()
                .cursor_pointer()
                .with_size(Size::Size(px(24.)))
                .size(px(36.))
        };
        let mut actions = h_flex_dir(cx).flex_shrink_0().items_center().gap(px(2.));
        if !item.file_path.is_empty() {
            let path = item.file_path.clone();
            let reveal = action("hist-open")
                .icon(AppIcon::Folder)
                .tooltip(tr.t("historyReveal").to_owned())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let path = Path::new(&path);
                    let message = if !path.exists() {
                        format!("File no longer exists: {}", path.display())
                    } else if let Err(err) = reveal_in_file_manager(path) {
                        format!("Failed to open file: {err}")
                    } else {
                        return;
                    };
                    this.toast = Some((message, true));
                    cx.notify();
                }));
            actions = actions.child(reveal);
        }
        if !item.url.is_empty() {
            let url = item.url.clone();
            let copy = action("hist-copy")
                .icon(LucideIcon::Link)
                .tooltip(tr.t("copyUrl").to_owned())
                .on_click(cx.listener(move |this, _, window, cx| {
                    let tr = this.state.read(cx).translations.clone();
                    copy_url(&url, &tr, window, cx);
                }));
            actions = actions.child(copy);
        }
        let removal = HistoryRemoval::DeleteItem {
            id: item.id.clone(),
            title: item.title.clone(),
        };
        let view = cx.weak_entity();
        let label = tr.t("historyRemove").to_owned();
        let options = action("history-item-options")
            .icon(LucideIcon::Ellipsis)
            .accessibility_label(tr.t("moreOptions").to_owned())
            .dropdown_menu(move |menu, _, _| {
                let view = view.clone();
                let removal = removal.clone();
                menu.item(
                    PopupMenuItem::new(label.clone())
                        .icon(AppIcon::Trash)
                        .danger()
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.confirm_removal(removal.clone(), window, cx);
                            });
                        }),
                )
            });
        actions.child(options)
    }

    fn render_history_controls(
        &self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tr = &self.state.read(cx).translations;
        let surface = palette.surface_color(palette.box_main);
        let filter = |id: &'static str| {
            Button::new(id)
                .h(px(40.))
                .px_4()
                .bg(surface)
                .border_color(palette.surface_border())
                .rounded(px(8.))
        };
        let mut formats = vec![tr.t("allFormats").to_owned()];
        formats.extend(self.formats.iter().map(|f| f.to_ascii_uppercase()));
        let selected = self
            .formats
            .iter()
            .position(|f| f == &self.format)
            .map_or(0, |i| i + 1);
        let order = ["searchNewest", "historyOldest", "title", "historyLargest"]
            .map(|key| tr.t(key).to_owned())
            .into();
        h_flex_dir(cx)
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div().flex_1().min_w(px(220.)).child(
                    Input::new(&self.search_input)
                        .h(px(40.))
                        .bg(surface)
                        .border_color(palette.surface_border())
                        .rounded(px(8.))
                        .cleanable(true)
                        .prefix(IconName::Search),
                ),
            )
            .child(filter_menu(
                filter("history-format"),
                tr.t("format"),
                formats,
                selected,
                |view, i, label| {
                    view.format = if i == 0 {
                        String::new()
                    } else {
                        label.to_ascii_lowercase()
                    };
                    view.reset_filters_scroll();
                },
                cx,
            ))
            .child(filter_menu(
                filter("history-sort"),
                tr.t("searchSort"),
                order,
                self.order,
                |view, i, _| {
                    view.order = i;
                    view.reset_filters_scroll();
                },
                cx,
            ))
    }

    fn media_tabs(&self, palette: ThemePalette, cx: &Context<Self>) -> impl IntoElement + use<> {
        let tr = &self.state.read(cx).translations;
        h_flex_dir(cx)
            .w_full()
            .gap_5()
            .border_b_1()
            .border_color(palette.surface_border())
            .children(
                ["historyAll", "video", "audio"]
                    .into_iter()
                    .enumerate()
                    .map(|(index, key)| {
                        div()
                            .border_b_2()
                            .hover(|tab| tab.border_color(hsla(palette.blue_btn)))
                            .border_color(hsla(palette.blue_btn).opacity(if index == self.media {
                                1.
                            } else {
                                0.
                            }))
                            .child(
                                Button::new(("history-media", index))
                                    .ghost()
                                    .cursor_pointer()
                                    .when(index == self.media, |button| button.font_semibold())
                                    .px_1()
                                    .h(px(42.))
                                    .label(tr.t(key).to_owned())
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.media = index;
                                        view.reset_filters_scroll();
                                        cx.notify();
                                    })),
                            )
                    }),
            )
    }

    fn render_toast(
        msg: &str,
        is_err: bool,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let accent = if is_err {
            hsla(palette.red_btn)
        } else {
            hsla(palette.green_btn)
        };

        h_flex_dir(cx)
            .w_full()
            .px_3()
            .py_2()
            .items_center()
            .justify_between()
            .rounded(px(8.))
            .border_1()
            .border_color(accent)
            .text_xs()
            .text_color(accent)
            .child(msg.to_string())
            .child(
                Button::new("hist-toast-close")
                    .cursor_pointer()
                    .ghost()
                    .with_size(Size::XSmall)
                    .icon(IconName::Close)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toast = None;
                        cx.notify();
                    })),
            )
    }
}

impl Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_history(cx);
        let state = self.state.read(cx);
        let palette = active_palette_or(&state.config.theme, cx);
        let fg = hsla(palette.text);
        let content = if self.filtered_items.is_empty() {
            let empty = state.history.items().is_empty();
            let tr = &state.translations;
            let title = tr.t(if empty {
                "noDownloadsYet"
            } else {
                "noResultsFound"
            });
            v_flex()
                .items_center()
                .gap_2()
                .py_10()
                .px_6()
                .text_color(fg.opacity(0.68))
                .child(Icon::new(AppIcon::DownloadCloud).size(px(48.)))
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(fg)
                        .child(title.to_owned()),
                )
                .when(empty, |col| {
                    col.child(
                        div()
                            .text_xs()
                            .child(tr.t("downloadHistoryPlaceholder").to_owned()),
                    )
                })
                .into_any_element()
        } else {
            self.render_download_list(palette, window, cx)
                .into_any_element()
        };

        let page = v_flex()
            .w_full()
            .max_w(px(1200.))
            .mx_auto()
            .flex_1()
            .min_h_0()
            .child(self.render_header(palette, cx))
            .child(
                div()
                    .mt_4()
                    .mb_2()
                    .child(self.render_history_controls(palette, cx)),
            )
            .child(self.media_tabs(palette, cx))
            .when_some(self.toast.as_ref(), |col, (msg, is_err)| {
                col.child(Self::render_toast(msg, *is_err, palette, cx))
            })
            .child(v_flex().w_full().flex_1().min_h_0().child(content));
        v_flex()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .px_8()
            .pt_4()
            .pb_8()
            .text_color(fg)
            .child(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_media_type_overrides_legacy_format() {
        let mut item = HistoryItem {
            format: "WebM".into(),
            ..Default::default()
        };
        assert_eq!(media_type(&item), "video");
        item.extra.insert("mediaType".into(), "audio".into());
        assert_eq!(media_type(&item), "audio");
    }

    #[test]
    fn sorts_globally_with_iso_or_millisecond_dates() {
        let recent = HistoryItem {
            title: "Alpha".into(),
            download_date: "2026-02-02T12:00:00Z".into(),
            ..Default::default()
        };
        let old = HistoryItem {
            title: "beta".into(),
            timestamp: 1000,
            file_size: 100,
            ..Default::default()
        };
        let mut items = [&old, &recent];
        for (order, first) in [(0, &recent), (1, &old), (2, &recent), (3, &old)] {
            sort_history(&mut items, order);
            assert_eq!(items[0], first);
        }
    }
}
