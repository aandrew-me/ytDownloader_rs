//! Download History view (`html/index.html` `#view-history` & `src/history_ui.js` equivalent).

use std::path::Path;
use std::rc::Rc;

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{
    Disableable as _, Icon, IconName, IndexPath, Sizable as _, Size, StyledExt as _,
    v_flex,
};
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, DispatchPhase, Entity, HitboxBehavior, Hsla,
    InteractiveElement as _, IntoElement, ListAlignment, ListOffset, ListState, ParentElement as _,
    Render, ScrollEvent, SharedString, Styled as _, Subscription, TestSupportExt as _, Window,
    canvas, div, list, prelude::FluentBuilder as _, px, rgb,
};
use ytdownloader_core::history::{HistoryItem, HistoryStats, format_display_date, format_duration_short};
use ytdownloader_core::i18n::Translations;
use ytdownloader_core::utils::format_bytes;
use ytdownloader_core::ytdlp::reveal_in_file_manager;

use crate::app_state::{AppState, h_flex_dir};
use crate::assets::{AppIcon, is_http_url, thumbnail_img};
use crate::smooth_scroll::smooth_scroll_listener;
use crate::themes::{ThemePalette, hsla, palette_for};

#[derive(Clone)]
struct FormatFilterOption {
    title: SharedString,
    value: String,
}

impl SelectItem for FormatFilterOption {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .child(self.title())
            .child(crate::app_state::select_option_cursor())
    }
}

#[derive(Clone)]
enum PendingConfirm {
    DeleteItem { id: String, title: String },
    ClearAll,
}

pub struct HistoryView {
    state: Entity<AppState>,
    search_input: Entity<InputState>,
    format_select: Entity<SelectState<Vec<FormatFilterOption>>>,
    list_state: ListState,
    filtered_items: Rc<Vec<HistoryItem>>,
    stats: HistoryStats,
    history_dirty: bool,
    pending_confirm: Option<PendingConfirm>,
    toast: Option<(String, bool)>,
    _subs: Vec<Subscription>,
}

fn tr_or<'a>(tr: &'a Translations, key: &'a str, fallback: &'a str) -> &'a str {
    let val = tr.t(key);
    if val == key { fallback } else { val }
}

fn white() -> Hsla {
    rgb(0xffffff).into()
}

fn is_audio_format(fmt: &str) -> bool {
    matches!(
        fmt.to_ascii_lowercase().as_str(),
        "mp3" | "m4a" | "opus" | "wav" | "flac" | "alac" | "ogg" | "aac"
    )
}

fn history_row_height_hint(window: &Window) -> gpui_kit::Pixels {
    // Thumbnail, borders, vertical padding, and spacing between cards.
    px(62.) + window.rem_size() * 2.375
}

impl HistoryView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = {
            let st = state.read(cx);
            tr_or(&st.translations, "searchByTitleOrUrl", "Search by title or URL...").to_string()
        };
        let all_formats_label = {
            let st = state.read(cx);
            tr_or(&st.translations, "allFormats", "All Formats").to_string()
        };

        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let format_options = vec![
            FormatFilterOption {
                title: SharedString::from(all_formats_label),
                value: String::new(),
            },
            FormatFilterOption {
                title: "MP4".into(),
                value: "mp4".into(),
            },
            FormatFilterOption {
                title: "MKV".into(),
                value: "mkv".into(),
            },
            FormatFilterOption {
                title: "WebM".into(),
                value: "webm".into(),
            },
            FormatFilterOption {
                title: "MP3".into(),
                value: "mp3".into(),
            },
            FormatFilterOption {
                title: "M4A".into(),
                value: "m4a".into(),
            },
            FormatFilterOption {
                title: "Opus".into(),
                value: "opus".into(),
            },
            FormatFilterOption {
                title: "FLAC".into(),
                value: "flac".into(),
            },
        ];
        let format_select = cx.new(|cx| {
            SelectState::new(format_options, Some(IndexPath::default().row(0)), window, cx)
        });

        let search_sub = cx.subscribe(&search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.history_dirty = true;
                this.list_state.scroll_to(ListOffset::default());
                cx.notify();
            }
        });
        let format_sub =
            cx.subscribe(&format_select, |this, _, _: &SelectEvent<Vec<FormatFilterOption>>, cx| {
                this.history_dirty = true;
                this.list_state.scroll_to(ListOffset::default());
                cx.notify();
            });
        let history_sub = cx.observe(&state, |this, _, cx| {
            this.history_dirty = true;
            cx.notify();
        });

        Self {
            state,
            search_input,
            format_select,
            list_state: ListState::new(0, ListAlignment::Top, px(120.)),
            filtered_items: Rc::default(),
            stats: HistoryStats::default(),
            history_dirty: true,
            pending_confirm: None,
            toast: None,
            _subs: vec![search_sub, format_sub, history_sub],
        }
    }

    fn refresh_history(&mut self, window: &Window, cx: &App) {
        if !self.history_dirty {
            return;
        }
        self.history_dirty = false;
        let history = &self.state.read(cx).history;
        let search = self.search_input.read(cx).value();
        let format = self.format_select.read(cx).selected_value();
        let items = history.filter(&search, format.map_or("", String::as_str));
        if !items.iter().copied().eq(self.filtered_items.iter()) {
            let scroll_top = self.list_state.logical_scroll_top();
            self.list_state
                .reset_with_uniform_height(items.len(), history_row_height_hint(window));
            self.list_state.scroll_to(scroll_top);
            self.filtered_items = Rc::new(items.into_iter().cloned().collect());
        }
        self.stats = history.stats();
    }

    fn render_download_list(
        &self,
        palette: ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let items = self.filtered_items.clone();
        let view = cx.entity();
        let count = items.len();
        let list = list(self.list_state.clone(), move |index, _, cx| {
            view.update(cx, |this, cx| {
                div()
                    .when(index + 1 < count, |row| row.pb_2p5())
                    .child(this.render_history_item(index, &items[index], palette, cx))
                    .into_any_element()
            })
        })
        .size_full();

        let on_scroll = smooth_scroll_listener("history-wheel".into(), &self.list_state, window, cx);
        let state = self.list_state.clone();
        let previous_width = state.viewport_bounds().size.width;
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
                            state.with_uniform_item_height(history_row_height_hint(window));
                            window.request_animation_frame();
                        }
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |_, hitbox, window, _| {
                        // Handle the wheel before GPUI's list applies its default scroll step.
                        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture && hitbox.should_handle_scroll(window) {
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

    fn render_stat_card(
        label: &str,
        value: String,
        palette: ThemePalette,
    ) -> impl IntoElement {
        let box_main = hsla(palette.box_main);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);

        v_flex()
            .flex_1()
            .min_w(px(170.))
            .px_4()
            .py_3()
            .gap_1()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(box_main)
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .child(label.to_string()),
            )
            .child(
                div()
                    .text_lg()
                    .font_bold()
                    .text_color(fg)
                    .child(value),
            )
    }

    fn render_history_item(
        &self,
        row_idx: usize,
        item: &HistoryItem,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let box_main = hsla(palette.box_main);
        let box_toggle = hsla(palette.box_toggle);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.7);
        let blue = hsla(palette.blue_btn);
        let red = hsla(palette.red_btn);

        let (
            copy_label,
            open_label,
            delete_label,
            format_label,
            size_label,
            date_label,
            duration_label,
        ) = {
            let tr = &self.state.read(cx).translations;
            (
                tr_or(tr, "copyUrl", "Copy URL").to_string(),
                tr_or(tr, "open", "Open").to_string(),
                tr_or(tr, "delete", "Delete").to_string(),
                tr_or(tr, "format", "Format").to_string(),
                tr_or(tr, "size", "Size").to_string(),
                tr_or(tr, "date", "Date").to_string(),
                tr_or(tr, "duration", "Duration").to_string(),
            )
        };

        let item_id = item.id.clone();
        let item_title = item.title.clone();
        let item_url = item.url.clone();
        let item_path = item.file_path.clone();
        let format_upper = item.format.to_ascii_uppercase();
        let fmt_display = if item.format.is_empty() {
            "unknown".to_string()
        } else {
            item.format.clone()
        };
        let duration_str = format_duration_short(item.duration);
        let is_audio = is_audio_format(&item.format);

        h_flex_dir(cx)
            .id(("hist-item", row_idx))
            .test_support()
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
            .when(is_http_url(&item.thumbnail), |row_el| {
                let badge = if format_upper.is_empty() {
                    "FILE".to_string()
                } else {
                    format_upper.clone()
                };
                row_el.child(
                    div()
                        .w(px(96.))
                        .h(px(60.))
                        .flex_shrink_0()
                        .relative()
                        .overflow_hidden()
                        .rounded(px(8.))
                        .bg(box_toggle)
                        .child(thumbnail_img(&item.thumbnail))
                        .child(
                            div()
                                .absolute()
                                .bottom(px(4.))
                                .left(px(4.))
                                .px_1p5()
                                .py_0p5()
                                .rounded(px(4.))
                                .bg(gpui_kit::black().opacity(0.75))
                                .text_size(px(10.))
                                .font_bold()
                                .text_color(gpui_kit::white())
                                .child(badge),
                        ),
                )
            })
            .when(!is_http_url(&item.thumbnail), |row_el| {
                row_el.child(
                    v_flex()
                        .w(px(76.))
                        .h(px(60.))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .rounded(px(8.))
                        .bg(box_toggle)
                        .text_color(fg.opacity(0.85))
                        .child(
                            Icon::new(if is_audio {
                                LucideIcon::Music
                            } else {
                                LucideIcon::Video
                            })
                            .size(px(20.)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_bold()
                                .child(if format_upper.is_empty() {
                                    "FILE".to_string()
                                } else {
                                    format_upper.clone()
                                }),
                        ),
                )
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(fg)
                            .truncate()
                            .child(item.title.clone()),
                    )
                    .child(
                        h_flex_dir(cx)
                            .flex_wrap()
                            .gap_4()
                            .text_xs()
                            .text_color(muted)
                            .child(meta_pair(&format_label, &fmt_display, fg, cx))
                            .child(meta_pair(&size_label, &format_bytes(item.file_size), fg, cx))
                            .child(meta_pair(
                                &date_label,
                                &format_display_date(&item.download_date),
                                fg,
                                cx,
                            ))
                            .when(!duration_str.is_empty(), |row| {
                                row.child(meta_pair(&duration_label, &duration_str, fg, cx))
                            }),
                    ),
            )
            .child(
                h_flex_dir(cx)
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .when(!item_url.is_empty(), |row| {
                        let url_copy = item_url.clone();
                        row.child(
                            Button::new(("hist-copy", row_idx))
                                .cursor_pointer()
                                .custom(
                                    gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                        .color(blue)
                                        .foreground(white())
                                        .hover(blue.opacity(0.88))
                                        .active(blue.opacity(0.76)),
                                )
                                // ButtonCustomVariant::color paints 20% opacity at rest.
                                .bg(blue)
                                .with_size(Size::Small)
                                .icon(IconName::Copy)
                                .label(copy_label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        url_copy.clone(),
                                    ));
                                    let msg = tr_or(
                                        &this.state.read(cx).translations,
                                        "urlCopiedToClipboard",
                                        "URL copied to clipboard",
                                    )
                                    .to_string();
                                    this.toast = Some((msg, false));
                                    cx.notify();
                                })),
                        )
                    })
                    .when(!item_path.is_empty(), |row| {
                        let open_path = item_path.clone();
                        row.child(
                            Button::new(("hist-open", row_idx))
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
                                .icon(IconName::FolderOpen)
                                .label(open_label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let p = Path::new(&open_path);
                                    if p.exists() {
                                        if let Err(err) = reveal_in_file_manager(p) {
                                            this.toast =
                                                Some((format!("Failed to open file: {err}"), true));
                                            cx.notify();
                                        }
                                    } else {
                                        this.toast = Some((
                                            format!("File no longer exists: {}", p.display()),
                                            true,
                                        ));
                                        cx.notify();
                                    }
                                })),
                        )
                    })
                    .child(
                        Button::new(("hist-del", row_idx))
                            .cursor_pointer()
                            .custom(
                                gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                    .color(red)
                                    .foreground(white())
                                    .hover(red.opacity(0.88))
                                    .active(red.opacity(0.76)),
                            )
                            .bg(red)
                            .with_size(Size::Small)
                            .icon(Icon::new(AppIcon::Trash))
                            .label(delete_label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending_confirm = Some(PendingConfirm::DeleteItem {
                                    id: item_id.clone(),
                                    title: item_title.clone(),
                                });
                                cx.notify();
                            })),
                    ),
            )
    }
}

fn meta_pair(label: &str, value: &str, value_color: Hsla, cx: &App) -> impl IntoElement {
    h_flex_dir(cx)
        .gap_1()
        .child(format!("{label}:"))
        .child(
            div()
                .font_semibold()
                .text_color(value_color)
                .child(value.to_string()),
        )
}

impl Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_history(window, cx);
        let (palette, strings) = {
            let st = self.state.read(cx);
            let palette = *palette_for(&st.config.theme);
            let tr = &st.translations;
            let strings = (
                tr_or(tr, "downloadHistory", "Download History").to_string(),
                tr_or(tr, "clearAllHistory", "Clear All History").to_string(),
                tr_or(tr, "totalDownloads", "Total Downloads").to_string(),
                tr_or(tr, "totalSize", "Total Size").to_string(),
                tr_or(tr, "mostCommonFormat", "Most Common Format").to_string(),
                tr_or(tr, "noDownloadsYet", "No downloads yet").to_string(),
                tr_or(
                    tr,
                    "downloadHistoryPlaceholder",
                    "Your download history will appear here",
                )
                .to_string(),
                tr_or(
                    tr,
                    "confirmDeleteHistoryItem",
                    "Are you sure you want to delete this item from history?",
                )
                .to_string(),
                tr_or(
                    tr,
                    "confirmClearAllHistory",
                    "Are you sure you want to clear all download history? This cannot be undone!",
                )
                .to_string(),
                tr_or(tr, "delete", "Delete").to_string(),
                tr_or(tr, "cancel", "Cancel").to_string(),
            );
            (palette, strings)
        };
        let total_count = self.stats.total_downloads;
        let total_size = self.stats.total_size;
        let has_any_history = total_count > 0;

        let bg = hsla(palette.background);
        let box_main = hsla(palette.box_main);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let red = hsla(palette.red_btn);
        let green = hsla(palette.green_btn);

        let (
            title_label,
            clear_all_label,
            total_dl_label,
            total_size_label,
            common_fmt_label,
            empty_title,
            empty_desc,
            confirm_del_msg,
            confirm_clear_msg,
            delete_label,
            cancel_label,
        ) = strings;

        let most_common = self
            .stats
            .most_common_format
            .clone()
            .unwrap_or_else(|| "N/A".to_string());

        v_flex()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .p_5()
            .gap_4()
            .bg(bg)
            .text_color(fg)
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(1100.))
                    .mx_auto()
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                h_flex_dir(cx)
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_lg().font_semibold().child(title_label))
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(px(6.))
                                            .bg(box_main)
                                            .border_1()
                                            .border_color(border)
                                            .text_xs()
                                            .text_color(muted)
                                            .child(format!("{total_count} items")),
                                    ),
                            )
                            .child(
                                h_flex_dir(cx)
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Button::new("hist-export-csv")
                                            .cursor_pointer()
                                            .outline()
                                            .with_size(Size::Small)
                                            .icon(LucideIcon::FileSpreadsheet)
                                            .label("CSV")
                                            .when(!has_any_history, |control| {
                                                control.disabled(true).cursor_default()
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.export_history(true, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("hist-export-json")
                                            .cursor_pointer()
                                            .outline()
                                            .with_size(Size::Small)
                                            .icon(LucideIcon::FileText)
                                            .label("JSON")
                                            .when(!has_any_history, |control| {
                                                control.disabled(true).cursor_default()
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.export_history(false, cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .flex_wrap()
                            .gap_3()
                            .child(Self::render_stat_card(
                                &total_dl_label,
                                total_count.to_string(),
                                palette,
                            ))
                            .child(Self::render_stat_card(
                                &total_size_label,
                                format_bytes(total_size),
                                palette,
                            ))
                            .child(Self::render_stat_card(
                                &common_fmt_label,
                                most_common,
                                palette,
                            )),
                    )
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(220.))
                                    .child(
                                        Input::new(&self.search_input)
                                            .cleanable(true)
                                            .prefix(IconName::Search),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(160.))
                                    .child(Select::new(&self.format_select).cursor_pointer()),
                            )
                            .child(
                                Button::new("hist-clear-all")
                                    .cursor_pointer()
                                    .custom(
                                        gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                            .color(red)
                                            .foreground(white())
                                            .hover(red.opacity(0.88))
                                            .active(red.opacity(0.76)),
                                    )
                                    .when(has_any_history, |b| b.bg(red))
                                    .with_size(Size::Medium)
                                    .icon(Icon::new(AppIcon::Trash))
                                    .label(clear_all_label.clone())
                                    .when(!has_any_history, |control| {
                                        control.disabled(true).cursor_default()
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pending_confirm = Some(PendingConfirm::ClearAll);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when_some(self.pending_confirm.clone(), |col, pending| {
                        let (prompt, confirm_btn_label) = match &pending {
                            PendingConfirm::DeleteItem { title, .. } => (
                                format!("{confirm_del_msg} ({title})"),
                                delete_label.clone(),
                            ),
                            PendingConfirm::ClearAll => {
                                (confirm_clear_msg.clone(), clear_all_label.clone())
                            }
                        };
                        col.child(
                            h_flex_dir(cx)
                                .w_full()
                                .px_4()
                                .py_3()
                                .gap_3()
                                .items_center()
                                .justify_between()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(red)
                                .bg(red.opacity(0.12))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(fg)
                                        .child(prompt),
                                )
                                .child(
                                    h_flex_dir(cx)
                                        .gap_2()
                                        .child(
                                            Button::new("hist-confirm-yes")
                                                .cursor_pointer()
                                                .custom(
                                                    gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                                        .color(red)
                                                        .foreground(white())
                                                        .hover(red.opacity(0.88))
                                                        .active(red.opacity(0.76)),
                                                )
                                                .bg(red)
                                                .with_size(Size::Small)
                                                .label(confirm_btn_label)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let res = match &pending {
                                                        PendingConfirm::DeleteItem { id, .. } => {
                                                            let id = id.clone();
                                                            this.state
                                                                .update(cx, |st, _| {
                                                                    st.history.remove_item(&id).map(|_| ())
                                                                })
                                                        }
                                                        PendingConfirm::ClearAll => {
                                                            this.state.update(cx, |st, _| st.history.clear())
                                                        }
                                                    };
                                                    this.history_dirty = true;
                                                    if let Err(err) = res {
                                                        this.toast = Some((
                                                            format!("History update failed: {err}"),
                                                            true,
                                                        ));
                                                    }
                                                    this.pending_confirm = None;
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            Button::new("hist-confirm-no")
                                                .cursor_pointer()
                                                .outline()
                                                .with_size(Size::Small)
                                                .label(cancel_label.clone())
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.pending_confirm = None;
                                                    cx.notify();
                                                })),
                                        ),
                                ),
                        )
                    })
                    .when_some(self.toast.as_ref(), |col, (msg, is_err)| {
                        let accent = if *is_err { red } else { green };
                        col.child(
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
                                .child(msg.clone())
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
                                ),
                        )
                    })
                    .child(
                        v_flex()
                            .w_full()
                            .flex_1()
                            .min_h_0()
                            .rounded(px(12.))
                            .border_1()
                            .border_color(border)
                            .p_2()
                            .when(self.filtered_items.is_empty(), |list| {
                                list.items_center().justify_center().child(
                                    v_flex()
                                        .items_center()
                                        .gap_2()
                                        .py_10()
                                        .px_6()
                                        .text_color(muted)
                                        .child(Icon::new(AppIcon::DownloadCloud).size(px(48.)))
                                        .child(
                                            div()
                                                .text_base()
                                                .font_semibold()
                                                .text_color(fg)
                                                .child(empty_title),
                                        )
                                        .child(div().text_xs().child(empty_desc)),
                                )
                            })
                            .when(!self.filtered_items.is_empty(), |list| {
                                list.child(self.render_download_list(palette, window, cx))
                            }),
                    ),
            )
    }
}
