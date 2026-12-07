//! Download Playlist view (`html/index.html` `#view-playlist` & `src/playlist.js` equivalent).

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    Disableable as _, Icon, IconName, IndexPath, Sizable as _, Size, StyledExt as _,
    VirtualListScrollHandle, WindowExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::{
    Anchor, Animation, AnimationExt as _, App, AppContext as _, Bounds, BoxShadow, ClipboardItem,
    Context, ElementId, Entity, FocusHandle, Focusable as _, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div,
    linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _, px, rems, rgb, size,
};
use ytdownloader_core::history::HistoryItem;
use ytdownloader_core::i18n::Translations;
use ytdownloader_core::logs::LogLevel;
use ytdownloader_core::playlist::{
    BatchPlaylistKind, BatchPlaylistSpec, PlaylistBatchEvent, PlaylistEntry,
    fetch_playlist_metadata, run_batch_playlist, sanitize_playlist_folder_name,
};
use ytdownloader_core::ytdlp::{
    CancelHandle, DownloadMode, DownloadSpec, YtdlError, reveal_in_file_manager,
    run_download_with_logs, validate_url,
};

use crate::app_state::{AppState, h_flex_dir};
use crate::assets::{AppIcon, thumbnail_img};
use crate::mode_toggle::ModeToggle;
use crate::progress_bar::ProgressBar;
use crate::smooth_scroll::{AutoScroll, SmoothScrollElement as _, reveal_child};
use crate::themes::{ThemePalette, active_palette_or, hsla};

#[derive(Clone)]
struct SelectOpt {
    title: SharedString,
    value: String,
}

impl SelectItem for SelectOpt {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlaylistMode {
    Batch,
    Selective,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MediaKind {
    Video,
    Audio,
}

#[derive(Clone)]
struct BatchItemCard {
    index: String,
    title: String,
    thumbnail: String,
    kind_label: String,
    percent: f32,
    status_text: String,
    completed: bool,
}

#[derive(Clone)]
struct SelectiveRow {
    entry: PlaylistEntry,
    selected: bool,
    is_video: bool,
    quality: String,
    format: String,
    audio_ext: String,
    show_progress: bool,
    percent: f32,
    status_text: String,
    completed: bool,
    failed: bool,
}

const VIDEO_QUALITIES: &[(&str, &str)] = &[
    ("best", "Best"),
    ("worst", "Worst"),
    ("144", "144p"),
    ("240", "240p"),
    ("360", "360p"),
    ("480", "480p"),
    ("720", "720p (HD)"),
    ("1080", "1080p (FHD)"),
    ("1440", "1440p (2K)"),
    ("2160", "2160p (4K)"),
    ("4320", "4320p (8K)"),
];

const SELECTIVE_MEDIA_KINDS: &[(&str, &str)] = &[("video", "Video"), ("audio", "Audio")];
const SELECTIVE_VIDEO_FORMATS: &[(&str, &str)] = &[
    ("auto", "Auto"),
    ("mp4", "MP4"),
    ("mkv", "MKV"),
    ("webm", "WebM"),
];
const SELECTIVE_AUDIO_FORMATS: &[(&str, &str)] = &[
    ("mp3", "MP3"),
    ("m4a", "M4A"),
    ("opus", "Opus"),
    ("wav", "WAV"),
    ("flac", "FLAC"),
    ("alac", "ALAC"),
];

impl SelectiveRow {
    fn height(&self) -> Pixels {
        px(if self.show_progress { 134. } else { 98. })
    }
}

pub struct PlaylistView {
    state: Entity<AppState>,
    mode: PlaylistMode,
    focus_handle: FocusHandle,

    // Batch mode state
    batch_url: Option<String>,
    batch_media: MediaKind,
    batch_show_options: bool,
    batch_options_closing: bool,
    batch_options_anim_epoch: u64,
    batch_advanced_open: bool,
    batch_advanced_closing: bool,
    batch_advanced_anim_epoch: u64,
    batch_subtitles: bool,
    batch_is_downloading: bool,
    batch_download_epoch: u64,
    batch_cancel: Option<CancelHandle>,
    batch_playlist_name: String,
    batch_error: Option<String>,
    batch_show_error_details: bool,
    batch_total_count: usize,
    batch_completed_count: usize,
    batch_items: Vec<BatchItemCard>,
    page_scroll_handle: AutoScroll,
    pending_batch_reveal: bool,

    batch_video_quality: Entity<SelectState<Vec<SelectOpt>>>,
    batch_video_type: Entity<SelectState<Vec<SelectOpt>>>,
    batch_audio_format: Entity<SelectState<Vec<SelectOpt>>>,
    batch_audio_quality: Entity<SelectState<Vec<SelectOpt>>>,
    range_start_input: Entity<InputState>,
    range_end_input: Entity<InputState>,

    // Selective mode state
    selective_url: String,
    selective_title: String,
    selective_channel: String,
    selective_entries: Vec<SelectiveRow>,
    selective_is_fetching: bool,
    selective_is_downloading: bool,
    selective_download_epoch: u64,
    selective_active_cancel: Option<CancelHandle>,
    selective_error: Option<String>,
    selective_show_error_details: bool,
    selective_completed_count: usize,
    selective_current_percent: f32,
    selective_total_selected: usize,
    selective_scroll_handle: VirtualListScrollHandle,
    selective_auto_scroll: AutoScroll,
    pending_selective_reveal: Option<usize>,
    selective_item_sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,

    bulk_is_video: bool,
    bulk_quality: Entity<SelectState<Vec<SelectOpt>>>,
    bulk_format: Entity<SelectState<Vec<SelectOpt>>>,
    bulk_audio_ext: Entity<SelectState<Vec<SelectOpt>>>,

    _subs: Vec<Subscription>,
}

fn opt(value: &str, title: &str) -> SelectOpt {
    SelectOpt {
        title: SharedString::from(title.to_string()),
        value: value.to_string(),
    }
}

fn make_select(
    items: Vec<SelectOpt>,
    default_val: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SelectState<Vec<SelectOpt>>> {
    let idx = items
        .iter()
        .position(|i| i.value == default_val)
        .or_else(|| (!items.is_empty()).then_some(0))
        .map(|row| IndexPath::default().row(row));
    cx.new(|cx| SelectState::new(items, idx, window, cx))
}

fn tr_or<'a>(tr: &'a Translations, key: &'a str, fallback: &'a str) -> &'a str {
    let val = tr.t(key);
    if val == key { fallback } else { val }
}

fn notify_playlist_completed(state: &AppState, folder: PathBuf) {
    let message = tr_or(
        &state.translations,
        "playlistDownloaded",
        "Playlist download finished",
    );
    crate::notifications::playlist_completed(message.to_owned(), folder);
}

fn white() -> Hsla {
    rgb(0xffffff).into()
}

fn copy_error_button(
    id: impl Into<ElementId>,
    error_text: String,
    copy_label: String,
    copied_msg: String,
) -> impl IntoElement {
    Button::new(id)
        .cursor_pointer()
        .ghost()
        .with_size(Size::XSmall)
        .icon(Icon::new(IconName::Copy).size(px(12.)))
        .label(copy_label)
        .on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(error_text.clone()));
            window.push_notification(
                Notification::success(copied_msg.clone()).placement(Anchor::BottomLeft),
                cx,
            );
        })
}

fn render_error_banner(
    button_id: &'static str,
    err: &str,
    max_width: f32,
    radius: f32,
    red: Hsla,
    copy_label: String,
    copied_msg: String,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .max_w(px(max_width))
        .mx_auto()
        .p_3()
        .items_start()
        .justify_between()
        .gap_2()
        .rounded(px(radius))
        .border_1()
        .border_color(red)
        .bg(red.opacity(0.1))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .text_xs()
                .text_color(red)
                .child(err.to_owned()),
        )
        .child(copy_error_button(
            button_id,
            err.to_owned(),
            copy_label,
            copied_msg,
        ))
}

/// Blends two 24-bit RGB hex colors (`weight_a` in `0.0..=1.0` for `a`).
fn mix_hex(a: u32, b: u32, weight_a: f32) -> Hsla {
    let t = weight_a.clamp(0.0, 1.0);
    let mix = |shift: u32| -> u32 {
        let ca = ((a >> shift) & 0xff) as f32;
        let cb = ((b >> shift) & 0xff) as f32;
        (ca * t + cb * (1.0 - t)).round().clamp(0.0, 255.0) as u32
    };
    rgb((mix(16) << 16) | (mix(8) << 8) | mix(0)).into()
}

fn truncate_middle(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars || max_chars < 6 {
        return text.to_string();
    }
    let keep = (max_chars - 3) / 2;
    let start: String = text.chars().take(keep).collect();
    let end: String = text.chars().skip(count - keep).collect();
    format!("{start}...{end}")
}

impl PlaylistView {
    pub(crate) fn active_download_percents(&self) -> impl Iterator<Item = f32> {
        let batch = self.batch_is_downloading.then(|| {
            let current = self.batch_items.last().map_or(0.0, |item| item.percent);
            if self.batch_total_count == 0 {
                current
            } else {
                (100.0 * self.batch_completed_count as f32 + current) / self.batch_total_count as f32
            }
        });
        let selective =
            (self.selective_is_downloading && self.selective_total_selected > 0).then(|| {
                (100.0 * self.selective_completed_count as f32 + self.selective_current_percent)
                    / self.selective_total_selected as f32
            });
        batch.into_iter().chain(selective)
    }

    pub fn has_active_downloads(&self) -> bool {
        self.batch_is_downloading || self.selective_is_downloading
    }

    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cfg = state.read(cx).config.clone();
        let pref_q = cfg.preferred_video_quality.to_string();
        let pref_audio = cfg.preferred_audio_format.clone();

        let quality_opts: Vec<SelectOpt> = VIDEO_QUALITIES.iter().map(|(v, l)| opt(v, l)).collect();
        let batch_video_quality = make_select(quality_opts.clone(), &pref_q, window, cx);
        let batch_video_type = make_select(
            vec![opt("auto", "Auto"), opt("mp4", "MP4"), opt("webm", "WebM")],
            "auto",
            window,
            cx,
        );
        let batch_audio_format = make_select(
            vec![
                opt("mp3", "MP3"),
                opt("m4a", "M4A"),
                opt("opus", "Opus"),
                opt("wav", "WAV"),
                opt("alac", "ALAC"),
                opt("flac", "FLAC"),
            ],
            &pref_audio,
            window,
            cx,
        );
        let batch_audio_quality = make_select(
            vec![
                opt("auto", "Auto"),
                opt("5", "Normal"),
                opt("0", "Best"),
                opt("2", "Good"),
                opt("8", "Bad"),
                opt("10", "Worst"),
            ],
            "auto",
            window,
            cx,
        );

        let range_start_input = cx.new(|cx| InputState::new(window, cx).placeholder("1"));
        let range_end_input = cx.new(|cx| InputState::new(window, cx).placeholder("Max"));

        let bulk_quality = make_select(quality_opts, &pref_q, window, cx);
        let bulk_format = make_select(
            SELECTIVE_VIDEO_FORMATS
                .iter()
                .map(|&(value, title)| opt(value, title))
                .collect(),
            "auto",
            window,
            cx,
        );
        let bulk_audio_ext = make_select(
            SELECTIVE_AUDIO_FORMATS
                .iter()
                .map(|&(value, title)| opt(value, title))
                .collect(),
            &pref_audio,
            window,
            cx,
        );

        let sub_q = cx.subscribe(
            &batch_video_quality,
            |_, _, _: &SelectEvent<Vec<SelectOpt>>, cx| {
                cx.notify();
            },
        );

        let selective_auto_scroll = AutoScroll::default();
        Self {
            state,
            mode: PlaylistMode::Batch,
            focus_handle: cx.focus_handle(),
            batch_url: None,
            batch_media: MediaKind::Video,
            batch_show_options: false,
            batch_options_closing: false,
            batch_options_anim_epoch: 0,
            batch_advanced_open: false,
            batch_advanced_closing: false,
            batch_advanced_anim_epoch: 0,
            batch_subtitles: false,
            batch_is_downloading: false,
            batch_download_epoch: 0,
            batch_cancel: None,
            batch_playlist_name: String::new(),
            batch_error: None,
            batch_show_error_details: false,
            batch_total_count: 0,
            batch_completed_count: 0,
            batch_items: Vec::new(),
            page_scroll_handle: AutoScroll::default(),
            pending_batch_reveal: false,
            batch_video_quality,
            batch_video_type,
            batch_audio_format,
            batch_audio_quality,
            range_start_input,
            range_end_input,
            selective_url: String::new(),
            selective_title: String::new(),
            selective_channel: String::new(),
            selective_entries: Vec::new(),
            selective_is_fetching: false,
            selective_is_downloading: false,
            selective_download_epoch: 0,
            selective_active_cancel: None,
            selective_error: None,
            selective_show_error_details: false,
            selective_completed_count: 0,
            selective_current_percent: 0.0,
            selective_total_selected: 0,
            selective_scroll_handle: VirtualListScrollHandle::from(
                selective_auto_scroll.handle().clone(),
            ),
            selective_auto_scroll,
            pending_selective_reveal: None,
            selective_item_sizes: Rc::new(Vec::new()),
            bulk_is_video: true,
            bulk_quality,
            bulk_format,
            bulk_audio_ext,
            _subs: vec![sub_q],
        }
    }

    pub fn load_playlist_url(&mut self, raw_url: String, cx: &mut Context<Self>) {
        let trimmed = raw_url.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if self.mode == PlaylistMode::Selective {
            if !self.selective_is_fetching && !self.selective_is_downloading {
                self.fetch_selective(trimmed, cx);
            }
        } else if !self.batch_is_downloading {
            self.batch_url = Some(trimmed);
            self.batch_show_options = true;
            self.batch_options_closing = false;
            self.batch_options_anim_epoch = self.batch_options_anim_epoch.wrapping_add(1);
            self.batch_error = None;
            self.batch_show_error_details = false;
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn set_batch_advanced_open_for_test(&mut self, open: bool, cx: &mut Context<Self>) {
        self.batch_advanced_open = open;
        self.batch_advanced_closing = false;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_selective_entries_for_test(
        &mut self,
        title: String,
        entries: Vec<PlaylistEntry>,
        cx: &mut Context<Self>,
    ) {
        self.mode = PlaylistMode::Selective;
        self.selective_title = title;
        self.selective_entries = entries
            .into_iter()
            .map(|entry| SelectiveRow {
                entry,
                selected: true,
                is_video: true,
                quality: "1080".into(),
                format: "auto".into(),
                audio_ext: "mp3".into(),
                show_progress: false,
                percent: 0.0,
                status_text: "Ready".into(),
                completed: false,
                failed: false,
            })
            .collect();
        self.sync_selective_item_sizes();
        cx.notify();
    }

    fn sync_selective_item_sizes(&mut self) {
        self.selective_item_sizes = Rc::new(
            self.selective_entries
                .iter()
                .map(|row| size(px(0.), row.height()))
                .collect(),
        );
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle.focus(window, cx);
    }

    fn any_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.range_start_input.focus_handle(cx).is_focused(window)
            || self.range_end_input.focus_handle(cx).is_focused(window)
    }

    fn paste_from_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            if self.mode == PlaylistMode::Batch {
                self.batch_error =
                    Some("Clipboard does not contain text. Copy a playlist URL first.".into());
            } else {
                self.selective_error =
                    Some("Clipboard does not contain text. Copy a playlist URL first.".into());
            }
            cx.notify();
            return;
        };
        self.load_playlist_url(text, cx);
    }

    fn pick_download_folder(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select Playlist Download Folder".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = this.update(cx, |view, cx| {
                    view.state.update(cx, |st, _| {
                        st.set_session_download_dir(dir);
                    });
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_downloads_folder(&self, cx: &App) {
        let base = self.state.read(cx).download_dir();
        let folder = if !self.batch_playlist_name.is_empty() {
            let sub = base.join(&self.batch_playlist_name);
            if sub.is_dir() { sub } else { base }
        } else {
            base
        };
        let _ = reveal_in_file_manager(&folder);
    }

    fn start_batch_download(&mut self, kind: BatchPlaylistKind, cx: &mut Context<Self>) {
        if self.batch_is_downloading {
            return;
        }
        let Some(raw_url) = self.batch_url.clone() else {
            return;
        };
        let url = match validate_url(&raw_url) {
            Ok(u) => u,
            Err(_) => {
                self.batch_error = Some("Invalid playlist URL.".into());
                cx.notify();
                return;
            }
        };

        let range_start = self
            .range_start_input
            .read(cx)
            .value()
            .trim()
            .parse::<u32>()
            .unwrap_or(1)
            .max(1);
        let range_end = self
            .range_end_input
            .read(cx)
            .value()
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|&e| e >= range_start);

        let st = self.state.read(cx);
        let binaries = st.binaries.clone();
        let logs = st.logs.clone();
        let spec = BatchPlaylistSpec {
            url,
            download_dir: st.download_dir(),
            foldername_format: st.config.foldername_format.clone(),
            filename_format: st.config.filename_format.clone(),
            kind,
            video_quality: self
                .batch_video_quality
                .read(cx)
                .selected_value()
                .cloned()
                .unwrap_or_else(|| "1080".into()),
            video_type: self
                .batch_video_type
                .read(cx)
                .selected_value()
                .cloned()
                .unwrap_or_else(|| "auto".into()),
            preferred_codec: st.config.preferred_video_codec.clone(),
            audio_format: self
                .batch_audio_format
                .read(cx)
                .selected_value()
                .cloned()
                .unwrap_or_else(|| "mp3".into()),
            audio_quality: self
                .batch_audio_quality
                .read(cx)
                .selected_value()
                .cloned()
                .unwrap_or_else(|| "auto".into()),
            range_start,
            range_end,
            download_subtitles: self.batch_subtitles,
            embed_thumbnail: st.config.embed_thumbnail,
            concurrent_fragments: st.config.concurrent_fragments,
            custom_args: st.config.custom_yt_dlp_args.clone(),
            proxy: st.proxy_url(),
            cookie_args: st.config.cookie_args(),
        };

        let kind_label = match kind {
            BatchPlaylistKind::Video => "Video",
            BatchPlaylistKind::Audio => "Audio",
            BatchPlaylistKind::Thumbnails => "Thumbnail",
            BatchPlaylistKind::Links => "Link",
        }
        .to_string();
        let base_dir = spec.download_dir.clone();
        let folder_template = spec.foldername_format.clone();

        let cancel = CancelHandle::new();
        self.batch_cancel = Some(cancel.clone());
        self.batch_is_downloading = true;
        self.batch_download_epoch += 1;
        let epoch = self.batch_download_epoch;
        self.batch_show_options = false;
        self.batch_error = None;
        self.batch_show_error_details = false;
        self.batch_playlist_name.clear();
        self.batch_items.clear();
        self.pending_batch_reveal = false;
        self.batch_completed_count = 0;
        self.batch_total_count = range_end
            .map(|end| (end - range_start + 1) as usize)
            .unwrap_or(0);
        cx.notify();

        enum BatchMsg {
            Event(PlaylistBatchEvent),
            Finished(Result<(), YtdlError>),
        }

        let (tx, rx) = async_channel::unbounded::<BatchMsg>();
        std::thread::spawn(move || {
            let res = run_batch_playlist(&binaries, &spec, &cancel, Some(&logs), |ev| {
                let _ = tx.send_blocking(BatchMsg::Event(ev));
            });
            let _ = tx.send_blocking(BatchMsg::Finished(res));
        });

        cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let mut done = false;
                let updated = this.update(cx, |view, cx| {
                    if view.batch_download_epoch != epoch {
                        done = true;
                        return;
                    }
                    match msg {
                        BatchMsg::Event(PlaylistBatchEvent::PlaylistTitle(name)) => {
                            view.batch_playlist_name = name;
                        }
                        BatchMsg::Event(PlaylistBatchEvent::ItemStarted {
                            index,
                            title,
                            thumbnail,
                            total_count,
                        }) => {
                            if let Some(prev) = view.batch_items.last_mut() {
                                prev.percent = 100.0;
                                prev.status_text = "Completed".into();
                                prev.completed = true;
                            }
                            if let Some(total) = total_count {
                                view.batch_total_count = if let Some(end) = range_end {
                                    let eff_end = (end as usize).min(total);
                                    eff_end.saturating_sub(range_start as usize) + 1
                                } else {
                                    total.saturating_sub(range_start as usize) + 1
                                };
                            }
                            view.batch_completed_count = view.batch_items.len();
                            view.batch_items.push(BatchItemCard {
                                index,
                                title,
                                thumbnail,
                                kind_label: kind_label.clone(),
                                percent: 0.0,
                                status_text: "Downloading...".into(),
                                completed: false,
                            });
                            view.pending_batch_reveal = view.mode == PlaylistMode::Batch
                                && view.state.read(cx).config.auto_scroll_downloads;
                        }
                        BatchMsg::Event(PlaylistBatchEvent::Progress(prog)) => {
                            if let Some(cur) = view.batch_items.last_mut() {
                                if let Some(pct) = prog.percent {
                                    if cur.percent >= 99.0 && pct < cur.percent {
                                        cur.percent = pct;
                                    } else {
                                        cur.percent = cur.percent.max(pct);
                                    }
                                }
                                let mut parts = Vec::new();
                                if let Some(st) = prog.status {
                                    parts.push(st);
                                }
                                if let Some(sp) = prog.speed {
                                    parts.push(sp);
                                }
                                if !parts.is_empty() {
                                    cur.status_text = parts.join(" • ");
                                }
                            }
                        }
                        BatchMsg::Finished(res) => {
                            done = true;
                            let was_downloading = view.batch_is_downloading;
                            view.batch_is_downloading = false;
                            view.batch_cancel = None;
                            match res {
                                Ok(()) => {
                                    if let Some(cur) = view.batch_items.last_mut() {
                                        cur.percent = 100.0;
                                        cur.status_text = "Completed".into();
                                        cur.completed = true;
                                    }
                                    view.batch_completed_count = view.batch_items.len();
                                    if view.batch_total_count == 0 {
                                        view.batch_total_count = view.batch_items.len();
                                    }
                                    if was_downloading {
                                        let template = folder_template.trim();
                                        let folder = if template.is_empty() {
                                            base_dir.join(&view.batch_playlist_name)
                                        } else {
                                            base_dir.join(template.replace(
                                                "%(playlist_title)s",
                                                &view.batch_playlist_name,
                                            ))
                                        };
                                        let folder = if folder.is_dir() {
                                            folder
                                        } else {
                                            base_dir.clone()
                                        };
                                        notify_playlist_completed(view.state.read(cx), folder);
                                    }
                                }
                                Err(YtdlError::Cancelled) => {
                                    if let Some(cur) = view.batch_items.last_mut()
                                        && !cur.completed
                                    {
                                        cur.status_text = "Cancelled".into();
                                    }
                                }
                                Err(err) => {
                                    view.batch_error = Some(err.to_string());
                                    view.batch_show_options = true;
                                }
                            }
                        }
                    }
                    cx.notify();
                });
                if updated.is_err() || done {
                    break;
                }
            }
        })
        .detach();
    }

    fn stop_batch_download(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.batch_cancel.take() {
            cancel.cancel();
        }
        self.batch_is_downloading = false;
        cx.notify();
    }

    fn fetch_selective(&mut self, raw_url: String, cx: &mut Context<Self>) {
        if self.selective_is_fetching || self.selective_is_downloading {
            return;
        }
        self.selective_url = raw_url.clone();
        self.selective_is_fetching = true;
        self.selective_error = None;
        self.selective_show_error_details = false;
        self.selective_entries.clear();
        self.pending_selective_reveal = None;
        self.sync_selective_item_sizes();
        cx.notify();

        let st = self.state.read(cx);
        let binaries = st.binaries.clone();
        let proxy = st.proxy_url();
        let cookie_args = st.config.cookie_args();
        let logs = st.logs.clone();
        let def_q = st.config.preferred_video_quality.to_string();
        let def_a = st.config.preferred_audio_format.clone();

        let task = cx.background_executor().spawn(async move {
            fetch_playlist_metadata(
                &binaries,
                &raw_url,
                proxy.as_deref(),
                &cookie_args,
                Some(&logs),
            )
        });

        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |view, cx| {
                view.selective_is_fetching = false;
                match res {
                    Ok(meta) => {
                        view.selective_title = meta.title;
                        view.selective_channel = meta.channel;
                        view.selective_entries = meta
                            .entries
                            .into_iter()
                            .map(|entry| SelectiveRow {
                                entry,
                                selected: true,
                                is_video: true,
                                quality: def_q.clone(),
                                format: "auto".into(),
                                audio_ext: def_a.clone(),
                                show_progress: false,
                                percent: 0.0,
                                status_text: "Ready".into(),
                                completed: false,
                                failed: false,
                            })
                            .collect();
                        view.sync_selective_item_sizes();
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        view.state
                            .read(cx)
                            .logs
                            .push(LogLevel::Error, "playlist", &msg);
                        view.selective_error = Some(msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_select_all(&mut self, cx: &mut Context<Self>) {
        let all_selected =
            !self.selective_entries.is_empty() && self.selective_entries.iter().all(|r| r.selected);
        let next = !all_selected;
        for row in &mut self.selective_entries {
            row.selected = next;
        }
        cx.notify();
    }

    fn apply_bulk_settings(&mut self, cx: &mut Context<Self>) {
        let is_video = self.bulk_is_video;
        let q = self
            .bulk_quality
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "1080".into());
        let fmt = self
            .bulk_format
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "auto".into());
        let aext = self
            .bulk_audio_ext
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "mp3".into());

        for row in &mut self.selective_entries {
            if !row.selected {
                continue;
            }
            row.is_video = is_video;
            row.quality = q.clone();
            row.format = fmt.clone();
            row.audio_ext = aext.clone();
        }
        cx.notify();
    }

    fn start_selective_downloads(&mut self, cx: &mut Context<Self>) {
        if self.selective_is_downloading {
            return;
        }
        let selected_indices: Vec<usize> = self
            .selective_entries
            .iter()
            .enumerate()
            .filter(|(_, r)| r.selected)
            .map(|(i, _)| i)
            .collect();
        if selected_indices.is_empty() {
            return;
        }

        self.selective_is_downloading = true;
        self.selective_download_epoch += 1;
        let epoch = self.selective_download_epoch;
        self.selective_completed_count = 0;
        self.selective_current_percent = 0.0;
        self.selective_total_selected = selected_indices.len();

        for &idx in &selected_indices {
            if let Some(row) = self.selective_entries.get_mut(idx) {
                row.show_progress = true;
                row.percent = 0.0;
                row.status_text = "Queued".into();
                row.completed = false;
                row.failed = false;
            }
        }
        self.sync_selective_item_sizes();
        cx.notify();

        let st = self.state.read(cx);
        let binaries = st.binaries.clone();
        let logs = st.logs.clone();
        let base_dir = st.download_dir();
        let safe_folder = sanitize_playlist_folder_name(&self.selective_title);
        let folder_tpl = st
            .config
            .foldername_format
            .replace("%(playlist_title)s", &safe_folder);
        let target_dir = if folder_tpl.trim().is_empty() {
            base_dir
        } else {
            base_dir.join(folder_tpl)
        };
        let filename_tpl = st.config.filename_format.clone();
        let preferred_codec = st.config.preferred_video_codec.clone();
        let custom_args = st.config.custom_yt_dlp_args.clone();
        let proxy = st.proxy_url();
        let cookie_args = st.config.cookie_args();
        let concurrent_fragments = st.config.concurrent_fragments;
        let embed_thumbnail = st.config.embed_thumbnail;
        self.batch_playlist_name = safe_folder.clone();

        let jobs: Vec<(usize, SelectiveRow)> = selected_indices
            .into_iter()
            .filter_map(|idx| self.selective_entries.get(idx).cloned().map(|r| (idx, r)))
            .collect();

        cx.spawn(async move |this, cx| {
            let mut any_succeeded = false;
            for (idx, row) in jobs {
                let cancelled = this
                    .read_with(cx, |v, _| {
                        !v.selective_is_downloading || v.selective_download_epoch != epoch
                    })
                    .unwrap_or(true);
                if cancelled {
                    break;
                }

                let cancel = CancelHandle::new();
                let _ = this.update(cx, |v, cx| {
                    v.selective_active_cancel = Some(cancel.clone());
                    if let Some(item) = v.selective_entries.get_mut(idx) {
                        item.status_text = "Downloading...".into();
                        if v.mode == PlaylistMode::Selective
                            && v.state.read(cx).config.auto_scroll_downloads
                        {
                            v.pending_selective_reveal = Some(idx);
                        }
                    }
                    cx.notify();
                });

                let fmt_tpl = filename_tpl
                    .replace("%(playlist_index)s", &row.entry.index.to_string())
                    .replace("%(playlist_title)s", &safe_folder);

                let mode = DownloadMode::AutoPreset {
                    is_video: row.is_video,
                    quality: row.quality.clone(),
                    format: if row.is_video {
                        row.format.clone()
                    } else {
                        row.audio_ext.clone()
                    },
                    preferred_codec: preferred_codec.clone(),
                    compatible_mode: false,
                };

                let spec = DownloadSpec {
                    url: row.entry.url.clone(),
                    title: row.entry.title.clone(),
                    download_dir: target_dir.clone(),
                    mode,
                    custom_args: custom_args.clone(),
                    proxy: proxy.clone(),
                    cookie_args: cookie_args.clone(),
                    concurrent_fragments,
                    embed_thumbnail,
                    range_cmd: None,
                    chapter_title: None,
                    sidecar_subs: None,
                    target_duration_secs: None,
                    filename_template: Some(fmt_tpl),
                };

                enum ItemMsg {
                    Prog(ytdownloader_core::ytdlp::ProgressEvent),
                    Done(Result<PathBuf, YtdlError>),
                }

                let (tx, rx) = async_channel::unbounded::<ItemMsg>();
                let bins_c = binaries.clone();
                let logs_c = logs.clone();
                std::thread::spawn(move || {
                    let res =
                        run_download_with_logs(&bins_c, &spec, &cancel, Some(&logs_c), |ev| {
                            let _ = tx.send_blocking(ItemMsg::Prog(ev));
                        });
                    let _ = tx.send_blocking(ItemMsg::Done(res));
                });

                while let Ok(msg) = rx.recv().await {
                    let mut finished = false;
                    let updated = this.update(cx, |view, cx| {
                        if view.selective_download_epoch != epoch {
                            finished = true;
                            return;
                        }
                        let Some(target) = view.selective_entries.get_mut(idx) else {
                            return;
                        };
                        match msg {
                            ItemMsg::Prog(ev) => {
                                if let Some(pct) = ev.percent {
                                    if target.percent >= 99.0 && pct < target.percent {
                                        target.percent = pct;
                                    } else {
                                        target.percent = target.percent.max(pct);
                                    }
                                    view.selective_current_percent = target.percent;
                                }
                                if let Some(st) = ev.status {
                                    target.status_text = st;
                                }
                            }
                            ItemMsg::Done(res) => {
                                finished = true;
                                view.selective_current_percent = 0.0;
                                view.selective_active_cancel = None;
                                match res {
                                    Ok(path) => {
                                        any_succeeded = true;
                                        target.percent = 100.0;
                                        target.status_text = "Completed".into();
                                        target.completed = true;
                                        view.selective_completed_count += 1;

                                        let file_size =
                                            std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                                        let filename = path
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or(&target.entry.title)
                                            .to_string();
                                        let ext = path
                                            .extension()
                                            .and_then(|e| e.to_str())
                                            .map(|s| s.to_ascii_lowercase())
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or_else(|| {
                                                if target.is_video {
                                                    "mp4".into()
                                                } else {
                                                    target.audio_ext.clone()
                                                }
                                            });
                                        let hist_item = HistoryItem {
                                            title: target.entry.title.clone(),
                                            url: target.entry.url.clone(),
                                            filename,
                                            file_path: path.to_string_lossy().into_owned(),
                                            file_size,
                                            format: ext,
                                            thumbnail: target.entry.thumbnail.clone(),
                                            duration: target.entry.duration,
                                            ..Default::default()
                                        };
                                        view.state.update(cx, |st, cx| {
                                            st.record_history(hist_item);
                                            cx.notify();
                                        });
                                    }
                                    Err(YtdlError::Cancelled) => {
                                        target.status_text = "Cancelled".into();
                                    }
                                    Err(err) => {
                                        target.failed = true;
                                        target.status_text = format!("Failed: {err}");
                                        view.selective_completed_count += 1;
                                    }
                                }
                            }
                        }
                        cx.notify();
                    });
                    if updated.is_err() || finished {
                        break;
                    }
                }
            }

            let _ = this.update(cx, |view, cx| {
                if view.selective_download_epoch != epoch {
                    return;
                }
                let was_downloading = view.selective_is_downloading;
                view.selective_is_downloading = false;
                view.selective_active_cancel = None;
                if was_downloading && any_succeeded {
                    notify_playlist_completed(view.state.read(cx), target_dir);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn stop_selective_downloads(&mut self, cx: &mut Context<Self>) {
        self.selective_is_downloading = false;
        if let Some(c) = self.selective_active_cancel.take() {
            c.cancel();
        }
        cx.notify();
    }

    fn render_paste_banner(
        &self,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tr = &self.state.read(cx).translations;
        let label = tr_or(
            tr,
            "pastePlaylistLinkTooltip",
            "Click to paste playlist link from clipboard",
        )
        .to_string();
        let top = hsla(0x34d399);
        let bottom = hsla(0x059669);
        let hover_top = hsla(0x10b981);
        let keycap_border = hsla(0x026b48).opacity(0.6);

        h_flex()
            .id("playlist-paste-btn")
            .test_support()
            .mx_auto()
            .px_6()
            .py_2p5()
            .gap_3()
            .items_center()
            .rounded(px(14.))
            .font_family("Ubuntu")
            .bg(linear_gradient(
                135.,
                linear_color_stop(top, 0.),
                linear_color_stop(bottom, 1.),
            ))
            .shadow(vec![BoxShadow {
                color: bottom.opacity(0.35),
                offset: point(px(0.), px(6.)),
                blur_radius: px(16.),
                spread_radius: px(0.),
                inset: false,
            }])
            .text_color(white())
            .font_bold()
            .text_base()
            .when(disabled, |el| el.opacity(0.55))
            .when(!disabled, |el| {
                el.cursor_pointer().hover(move |s| {
                    s.bg(linear_gradient(
                        135.,
                        linear_color_stop(hover_top, 0.),
                        linear_color_stop(bottom, 1.),
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| this.paste_from_clipboard(cx)))
            })
            .child(label)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(px(6.))
                            .bg(white().opacity(0.16))
                            .border_b_2()
                            .border_color(keycap_border)
                            .font_family("Inter")
                            .text_xs()
                            .font_semibold()
                            .child("Ctrl"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(px(6.))
                            .bg(white().opacity(0.16))
                            .border_b_2()
                            .border_color(keycap_border)
                            .font_family("Inter")
                            .text_xs()
                            .font_semibold()
                            .child("V"),
                    ),
            )
    }

    fn render_empty_state(palette: ThemePalette, title: String, hint: String) -> impl IntoElement {
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let blue = hsla(palette.blue_btn);

        v_flex()
            .flex_1()
            .w_full()
            .py_10()
            .items_center()
            .justify_center()
            .gap_3()
            .opacity(0.45)
            .child(
                div()
                    .w(px(72.))
                    .h(px(72.))
                    .rounded_full()
                    .bg(blue.opacity(0.1))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(blue)
                    .child(Icon::new(AppIcon::DownloadCloud).size(px(38.))),
            )
            .child(div().text_lg().font_semibold().text_color(fg).child(title))
            .child(div().text_sm().text_color(muted).child(hint))
    }

    fn auto_scroll_toggle(&self, id: &'static str, cx: &Context<Self>) -> Switch {
        let st = self.state.read(cx);
        Switch::new(id)
            .cursor_pointer()
            .with_size(Size::Small)
            .label(tr_or(&st.translations, "autoScroll", "Auto-scroll").to_string())
            .checked(st.config.auto_scroll_downloads)
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                this.pending_batch_reveal = false;
                this.pending_selective_reveal = None;
                this.state.update(cx, |st, cx| {
                    st.config.auto_scroll_downloads = *checked;
                    st.save();
                    cx.notify();
                });
                cx.notify();
            }))
    }

    fn render_batch_section(
        &self,
        palette: ThemePalette,
        reveal: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let paste_banner = self.render_paste_banner(self.batch_is_downloading, cx);
        let sel_quality = self
            .batch_video_quality
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "1080".into());
        let tr = &self.state.read(cx).translations;
        let bg = hsla(palette.background);
        let box_main = hsla(palette.box_main);
        let box_toggle = hsla(palette.box_toggle);
        let box_toggle_on = hsla(palette.box_toggle_on);
        let item_bg = hsla(palette.item_bg);
        let card_inset_bg = mix_hex(palette.item_bg, palette.box_main, 0.65);
        let close_bg = mix_hex(palette.item_bg, palette.box_main, 0.90);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let completed_color = if palette.is_dark { white() } else { fg };
        let green = hsla(palette.green_btn);
        let green_bottom = hsla(palette.green_btn_bottom);
        let blue = hsla(palette.blue_btn);
        let red = hsla(palette.red_btn);
        let copy_label = tr_or(tr, "copy", "Copy").to_owned();
        let copied_msg = tr_or(tr, "copiedText", "Copied!").to_owned();

        let show_empty =
            !self.batch_show_options && !self.batch_is_downloading && self.batch_items.is_empty();

        let show_video_fmt = !matches!(sel_quality.as_str(), "best" | "worst");

        let overall_pct = if self.batch_total_count > 0 {
            ((self.batch_completed_count as f32 / self.batch_total_count as f32) * 100.0)
                .clamp(0.0, 100.0)
        } else {
            0.0
        };

        let empty_title = tr_or(tr, "noDownloadsYet", "No downloads yet").to_string();
        let empty_hint = tr_or(
            tr,
            "noPlaylistDownloadsHint",
            "Paste a playlist URL to start downloading.",
        )
        .to_string();

        v_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap_4()
            .child(paste_banner)
            .when_some(self.batch_error.as_ref(), |col, err| {
                col.child(render_error_banner(
                    "copy-batch-error",
                    err,
                    820.,
                    10.,
                    red,
                    copy_label.clone(),
                    copied_msg.clone(),
                ))
            })
            .when(show_empty, |col| {
                col.child(Self::render_empty_state(palette, empty_title, empty_hint))
            })
            .when(self.batch_show_options, |col| {
                let closing = self.batch_options_closing;
                let anim_epoch = self.batch_options_anim_epoch;
                let url_text = self.batch_url.clone().unwrap_or_default();
                let link_label = tr_or(tr, "link", "Link:").to_string();
                let batch_title = tr_or(tr, "batchPlaylist", "Batch (All)").to_string();
                let video_label = tr_or(tr, "video", "Video").to_string();
                let audio_label = tr_or(tr, "audio", "Audio").to_string();
                let video_qual_label = tr_or(tr, "videoQuality", "Video Quality").to_string();
                let video_fmt_label = tr_or(tr, "selectVideoFormat", "Select Video Format")
                    .trim()
                    .to_string();
                let audio_fmt_label = tr_or(tr, "selectAudioFormat", "Select Audio Format")
                    .trim()
                    .to_string();
                let audio_qual_label = tr_or(tr, "selectQuality", "Select Quality").to_string();
                let download_label = tr_or(tr, "download", "Download").to_string();
                let more_opts_label = tr_or(tr, "moreOptions", "More options").to_string();
                let range_label = tr_or(tr, "playlistRange", "Playlist range").to_string();
                let start_label = tr_or(tr, "start", "Start").to_ascii_uppercase();
                let end_label = tr_or(tr, "end", "End").to_ascii_uppercase();
                let subs_label = tr_or(tr, "subtitles", "Subtitles").to_string();
                let subs_desc = tr_or(
                    tr,
                    "downloadSubtitlesAvailable",
                    "Download subtitles if available",
                )
                .to_string();
                let thumbs_label =
                    tr_or(tr, "downloadThumbnails", "Download thumbnails").to_string();
                let save_links_label =
                    tr_or(tr, "saveVideoLinksToFile", "Save video links to a file").to_string();

                col.child(
                    v_flex()
                        .id("pl-batch-options")
                        .test_support()
                        .w_full()
                        .max_w(px(820.))
                        .mx_auto()
                        .p_6()
                        .gap_4()
                        .rounded(px(20.))
                        .border_1()
                        .border_color(border)
                        .bg(box_main)
                        .shadow_lg()
                        .child(
                            h_flex_dir(cx)
                                .w_full()
                                .pb_3()
                                .border_b_1()
                                .border_color(border)
                                .items_center()
                                .justify_between()
                                .child(
                                    h_flex_dir(cx)
                                        .items_center()
                                        .gap_2p5()
                                        .child(
                                            Icon::new(LucideIcon::List)
                                                .size(px(20.))
                                                .text_color(blue),
                                        )
                                        .child(
                                            div()
                                                .text_lg()
                                                .font_bold()
                                                .child(batch_title),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("playlist-batch-close")
                                        .test_support()
                                        .w(px(34.))
                                        .h(px(34.))
                                        .rounded(px(10.))
                                        .border_1()
                                        .border_color(border)
                                        .bg(close_bg)
                                        .text_color(fg)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(red).border_color(red).text_color(white())
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.batch_options_closing = true;
                                            this.batch_options_anim_epoch =
                                                this.batch_options_anim_epoch.wrapping_add(1);
                                            cx.notify();
                                            cx.spawn(async move |this, cx| {
                                                cx.background_executor()
                                                    .timer(Duration::from_millis(220))
                                                    .await;
                                                let _ = this.update(cx, |view, cx| {
                                                    if view.batch_options_closing {
                                                        view.batch_show_options = false;
                                                        view.batch_options_closing = false;
                                                        cx.notify();
                                                    }
                                                });
                                            })
                                            .detach();
                                        }))
                                        .child(Icon::new(IconName::Close).size(px(16.))),
                                ),
                        )
                        .child(
                            h_flex_dir(cx)
                                .w_full()
                                .px_4()
                                .py_2p5()
                                .gap_2p5()
                                .items_center()
                                .rounded(px(12.))
                                .border_1()
                                .border_color(border)
                                .bg(card_inset_bg)
                                .child(Icon::new(LucideIcon::Link).size(px(16.)).text_color(blue))
                                .child(div().text_sm().font_semibold().child(link_label))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family("JetBrains Mono")
                                        .text_sm()
                                        .text_color(fg.opacity(0.85))
                                        .child(url_text),
                                ),
                        )
                        .child(
                            h_flex_dir(cx)
                                .w_full()
                                .gap_3()
                                .child(
                                    h_flex()
                                        .id("pl-tab-video")
                                        .flex_1()
                                        .py_3()
                                        .px_5()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        .rounded(px(14.))
                                        .border_1()
                                        .border_color(if self.batch_media == MediaKind::Video {
                                            gpui_kit::transparent_black()
                                        } else {
                                            border
                                        })
                                        .cursor_pointer()
                                        .bg(if self.batch_media == MediaKind::Video {
                                            box_toggle_on
                                        } else {
                                            box_toggle
                                        })
                                        .when(self.batch_media == MediaKind::Video, |el| el.shadow_sm())
                                        .hover(move |s| s.border_color(blue))
                                        .text_color(if self.batch_media == MediaKind::Video {
                                            white()
                                        } else {
                                            fg
                                        })
                                        .font_semibold()
                                        .text_base()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.batch_media = MediaKind::Video;
                                            cx.notify();
                                        }))
                                        .child(Icon::new(AppIcon::Video).size(px(20.)))
                                        .child(video_label),
                                )
                                .child(
                                    h_flex()
                                        .id("pl-tab-audio")
                                        .flex_1()
                                        .py_3()
                                        .px_5()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        .rounded(px(14.))
                                        .border_1()
                                        .border_color(if self.batch_media == MediaKind::Audio {
                                            gpui_kit::transparent_black()
                                        } else {
                                            border
                                        })
                                        .cursor_pointer()
                                        .bg(if self.batch_media == MediaKind::Audio {
                                            box_toggle_on
                                        } else {
                                            box_toggle
                                        })
                                        .when(self.batch_media == MediaKind::Audio, |el| el.shadow_sm())
                                        .hover(move |s| s.border_color(blue))
                                        .text_color(if self.batch_media == MediaKind::Audio {
                                            white()
                                        } else {
                                            fg
                                        })
                                        .font_semibold()
                                        .text_base()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.batch_media = MediaKind::Audio;
                                            cx.notify();
                                        }))
                                        .child(Icon::new(AppIcon::Music).size(px(20.)))
                                        .child(audio_label),
                                ),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .p_5()
                                .gap_4()
                                .rounded(px(16.))
                                .border_1()
                                .border_color(border)
                                .bg(card_inset_bg)
                                .when(self.batch_media == MediaKind::Video, |card| {
                                    card.child(
                                        h_flex_dir(cx)
                                            .w_full()
                                            .flex_wrap()
                                            .items_stretch()
                                            .gap_4()
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .min_w(px(240.))
                                                    .p_4()
                                                    .gap_2p5()
                                                    .rounded(px(14.))
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(box_main)
                                                    .child(
                                                        h_flex_dir(cx)
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                Icon::new(LucideIcon::Monitor)
                                                                    .size(px(18.))
                                                                    .text_color(blue),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_semibold()
                                                                    .child(video_qual_label),
                                                            ),
                                                    )
                                                    .child(
                                                        Select::new(&self.batch_video_quality)
                                                            .cursor_pointer()
                                                            .bg(bg)
                                                            .border_color(border)
                                                            .rounded(px(10.)),
                                                    ),
                                            )
                                            .when(show_video_fmt, |row| {
                                                row.child(
                                                    v_flex()
                                                        .flex_1()
                                                        .min_w(px(240.))
                                                        .p_4()
                                                        .gap_2p5()
                                                        .rounded(px(14.))
                                                        .border_1()
                                                        .border_color(border)
                                                        .bg(box_main)
                                                        .child(
                                                            h_flex_dir(cx)
                                                                .items_center()
                                                                .gap_2()
                                                                .child(
                                                                    Icon::new(LucideIcon::FileText)
                                                                        .size(px(18.))
                                                                        .text_color(blue),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_sm()
                                                                        .font_semibold()
                                                                        .child(video_fmt_label),
                                                                ),
                                                        )
                                                        .child(
                                                            Select::new(&self.batch_video_type)
                                                                .cursor_pointer()
                                                                .bg(bg)
                                                                .border_color(border)
                                                                .rounded(px(10.)),
                                                        ),
                                                )
                                            }),
                                    )
                                })
                                .when(self.batch_media == MediaKind::Audio, |card| {
                                    card.child(
                                        h_flex_dir(cx)
                                            .w_full()
                                            .flex_wrap()
                                            .gap_4()
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .min_w(px(240.))
                                                    .p_4()
                                                    .gap_2p5()
                                                    .rounded(px(14.))
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(box_main)
                                                    .child(
                                                        h_flex_dir(cx)
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                Icon::new(AppIcon::Music)
                                                                    .size(px(18.))
                                                                    .text_color(blue),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_semibold()
                                                                    .child(audio_fmt_label),
                                                            ),
                                                    )
                                                    .child(
                                                        Select::new(&self.batch_audio_format)
                                                            .cursor_pointer()
                                                            .bg(bg)
                                                            .border_color(border)
                                                            .rounded(px(10.)),
                                                    ),
                                            )
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .min_w(px(240.))
                                                    .p_4()
                                                    .gap_2p5()
                                                    .rounded(px(14.))
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(box_main)
                                                    .child(
                                                        h_flex_dir(cx)
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                Icon::new(AppIcon::Sliders)
                                                                    .size(px(18.))
                                                                    .text_color(blue),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_semibold()
                                                                    .child(audio_qual_label),
                                                            ),
                                                    )
                                                    .child(
                                                        Select::new(&self.batch_audio_quality)
                                                            .cursor_pointer()
                                                            .bg(bg)
                                                            .border_color(border)
                                                            .rounded(px(10.)),
                                                    ),
                                            ),
                                    )
                                })
                                .child(
                                    h_flex().w_full().justify_center().child(
                                        div()
                                            .id("pl-batch-download")
                                            .test_support()
                                            .w_full()
                                            .max_w(px(320.))
                                            .h(px(48.))
                                            .rounded(px(14.))
                                            .cursor_pointer()
                                            .bg(linear_gradient(
                                                135.,
                                                linear_color_stop(green, 0.),
                                                linear_color_stop(green_bottom, 1.),
                                            ))
                                            .shadow(vec![BoxShadow {
                                                color: green.opacity(0.35),
                                                offset: point(px(0.), px(4.)),
                                                blur_radius: px(16.),
                                                spread_radius: px(0.),
                                                inset: false,
                                            }])
                                            .hover(|s| s.opacity(0.92))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let kind = match this.batch_media {
                                                    MediaKind::Video => BatchPlaylistKind::Video,
                                                    MediaKind::Audio => BatchPlaylistKind::Audio,
                                                };
                                                this.start_batch_download(kind, cx);
                                            }))
                                            .child(
                                                h_flex()
                                                    .size_full()
                                                    .items_center()
                                                    .justify_center()
                                                    .gap_2()
                                                    .text_base()
                                                    .font_bold()
                                                    .text_color(white())
                                                    .child(
                                                        Icon::new(AppIcon::DownloadCloud)
                                                            .size(px(18.)),
                                                    )
                                                    .child(download_label),
                                            ),
                                    ),
                                ),
                        )
                        .child(
                            h_flex().w_full().justify_center().child(
                                div()
                                    .id("pl-batch-adv")
                                    .test_support()
                                    .px_5()
                                    .py_2p5()
                                    .rounded(px(12.))
                                    .border_1()
                                    .border_color(blue.opacity(0.28))
                                    .bg(blue.opacity(0.12))
                                    .text_color(blue)
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(blue.opacity(0.20)).border_color(blue)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.batch_advanced_open && !this.batch_advanced_closing {
                                            this.batch_advanced_closing = true;
                                            this.batch_advanced_anim_epoch = this.batch_advanced_anim_epoch.wrapping_add(1);
                                            cx.notify();
                                            cx.spawn(async move |this, cx| {
                                                cx.background_executor().timer(Duration::from_millis(220)).await;
                                                let _ = this.update(cx, |view, cx| {
                                                    if view.batch_advanced_closing {
                                                        view.batch_advanced_open = false;
                                                        view.batch_advanced_closing = false;
                                                        cx.notify();
                                                    }
                                                });
                                            }).detach();
                                        } else {
                                            this.batch_advanced_open = true;
                                            this.batch_advanced_closing = false;
                                            this.batch_advanced_anim_epoch = this.batch_advanced_anim_epoch.wrapping_add(1);
                                            cx.notify();
                                        }
                                    }))
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .text_sm()
                                            .font_semibold()
                                            .child(Icon::new(LucideIcon::Settings).size(px(16.)))
                                            .child(more_opts_label)
                                            .child(
                                                Icon::new(if self.batch_advanced_open {
                                                    LucideIcon::ChevronUp
                                                } else {
                                                    LucideIcon::ChevronDown
                                                })
                                                .size(px(16.)),
                                            ),
                                    ),
                            ),
                        )
                        .when(self.batch_advanced_open || self.batch_advanced_closing, |card| {
                            let closing = self.batch_advanced_closing;
                            let anim_epoch = self.batch_advanced_anim_epoch;
                            card.child(
                                div().child(
                                v_flex()
                                    .id("pl-batch-advanced-panel")
                                    .test_support()
                                    .w_full()
                                    .p_5()
                                    .gap_4()
                                    .rounded(px(16.))
                                    .border_1()
                                    .border_color(border)
                                    .bg(card_inset_bg)
                                    .child(
                                        h_flex_dir(cx)
                                            .w_full()
                                            .flex_wrap()
                                            .gap_4()
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .min_w(px(260.))
                                                    .min_h(px(144.))
                                                    .p_4()
                                                    .gap_3()
                                                    .rounded(px(14.))
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(box_main)
                                                    .child(
                                                        h_flex_dir(cx)
                                                            .items_start()
                                                            .gap_3()
                                                            .child(
                                                                Icon::new(LucideIcon::ListOrdered)
                                                                    .size(px(20.))
                                                                    .text_color(blue)
                                                                    .mt_0p5(),
                                                            )
                                                            .child(
                                                                v_flex()
                                                                    .gap_0p5()
                                                                    .child(
                                                                        div()
                                                                            .text_sm()
                                                                            .font_semibold()
                                                                            .child(range_label),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .text_xs()
                                                                            .text_color(muted)
                                                                            .child("Download a specific range of videos"),
                                                                    ),
                                                            ),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .w_full()
                                                            .items_center()
                                                            .gap_2p5()
                                                            .child(
                                                                h_flex()
                                                                    .flex_1()
                                                                    .items_center()
                                                                    .gap_1p5()
                                                                    .pl_3()
                                                                    .pr_2()
                                                                    .py_1()
                                                                    .rounded(px(10.))
                                                                    .border_1()
                                                                    .border_color(border)
                                                                    .bg(bg)
                                                                    .child(
                                                                        div()
                                                                            .text_xs()
                                                                            .font_bold()
                                                                            .text_color(blue)
                                                                            .child(start_label),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .flex_1()
                                                                            .min_w(px(48.))
                                                                            .child(
                                                                                Input::new(&self.range_start_input)
                                                                                    .appearance(false)
                                                                                    .with_size(Size::Small),
                                                                            ),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_bold()
                                                                    .text_color(fg.opacity(0.5))
                                                                    .child("→"),
                                                            )
                                                            .child(
                                                                h_flex()
                                                                    .flex_1()
                                                                    .items_center()
                                                                    .gap_1p5()
                                                                    .pl_3()
                                                                    .pr_2()
                                                                    .py_1()
                                                                    .rounded(px(10.))
                                                                    .border_1()
                                                                    .border_color(border)
                                                                    .bg(bg)
                                                                    .child(
                                                                        div()
                                                                            .text_xs()
                                                                            .font_bold()
                                                                            .text_color(blue)
                                                                            .child(end_label),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .flex_1()
                                                                            .min_w(px(48.))
                                                                            .child(
                                                                                Input::new(&self.range_end_input)
                                                                                    .appearance(false)
                                                                                    .with_size(Size::Small),
                                                                            ),
                                                                    ),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                h_flex_dir(cx)
                                                    .id("pl-batch-subs-card")
                                                    .flex_1()
                                                    .min_w(px(260.))
                                                .min_h(px(144.))
                                                    .p_4()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_3()
                                                    .rounded(px(14.))
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(box_main)
                                                    .hover(move |s| s.border_color(blue))
                                                    .child(
                                                        h_flex_dir(cx)
                                                            .items_start()
                                                            .gap_3()
                                                            .child(
                                                                Icon::new(LucideIcon::Captions)
                                                                    .size(px(20.))
                                                                    .text_color(blue)
                                                                    .mt_0p5(),
                                                            )
                                                            .child(
                                                                v_flex()
                                                                    .gap_0p5()
                                                                    .child(
                                                                        div()
                                                                            .text_sm()
                                                                            .font_semibold()
                                                                            .child(subs_label),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .text_xs()
                                                                            .text_color(muted)
                                                                            .child(subs_desc),
                                                                    ),
                                                            ),
                                                    )
                                                    .child(
                                                        Switch::new("pl-batch-subs")
                                                            .cursor_pointer()
                                                            .checked(self.batch_subtitles)
                                                            .on_click(cx.listener(|this, val: &bool, _, cx| {
                                                                this.batch_subtitles = *val;
                                                                cx.notify();
                                                            })),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex_dir(cx)
                                            .w_full()
                                            .flex_wrap()
                                            .justify_center()
                                            .gap_3()
                                            .pt_1()
                                            .child(
                                                div()
                                                    .id("pl-dl-thumbs")
                                                    .test_support()
                                                    .px_4()
                                                    .py_2p5()
                                                    .rounded(px(12.))
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(item_bg)
                                                    .text_color(fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.border_color(blue).text_color(blue)
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.start_batch_download(
                                                            BatchPlaylistKind::Thumbnails,
                                                            cx,
                                                        );
                                                    }))
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .child(
                                                                Icon::new(LucideIcon::Image)
                                                                    .size(px(16.)),
                                                            )
                                                            .child(thumbs_label),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("pl-save-links")
                                                    .test_support()
                                                    .px_4()
                                                    .py_2p5()
                                                    .rounded(px(12.))
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(item_bg)
                                                    .text_color(fg)
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.border_color(blue).text_color(blue)
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.start_batch_download(
                                                            BatchPlaylistKind::Links,
                                                            cx,
                                                        );
                                                    }))
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .child(
                                                                Icon::new(LucideIcon::Link2)
                                                                    .size(px(16.)),
                                                            )
                                                            .child(save_links_label),
                                                    ),
                                            ),
                                    ),
                            )
                            .with_animation(
                                ElementId::NamedInteger("playlist-batch-advanced".into(), anim_epoch),
                                Animation::new(Duration::from_millis(220))
                                    .with_easing(|t| 1.0 - (1.0 - t).powi(3)),
                                move |el, delta| {
                                    let progress = if closing { 1.0 - delta } else { delta };
                                    el.opacity(0.2 + 0.8 * progress)
                                        .mt(px(8. * (1.0 - progress)))
                                },
                            ))
                        })
                        .with_animation(
                            ElementId::NamedInteger("playlist-batch-options".into(), anim_epoch),
                            Animation::new(Duration::from_millis(220))
                                .with_easing(|t| 1.0 - (1.0 - t).powi(3)),
                            move |el, delta| {
                                let progress = if closing { 1.0 - delta } else { delta };
                                el.opacity(0.2 + 0.8 * progress)
                                    .mt(px(8. * (1.0 - progress)))
                            },
                        ),
                )
            })
            .when(self.batch_is_downloading || !self.batch_items.is_empty(), |col| {
                col.child(
                    v_flex()
                        .w_full()
                        .max_w(px(820.))
                        .mx_auto()
                        .gap_3()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    div()
                                        .text_base()
                                        .font_semibold()
                                        .child(if self.batch_playlist_name.is_empty() {
                                            "Downloading playlist...".to_string()
                                        } else {
                                            self.batch_playlist_name.clone()
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .gap_2()
                                        .child(self.auto_scroll_toggle("pl-batch-auto-scroll", cx))
                                        .child(
                                            Button::new("pl-batch-open-dir")
                                                .cursor_pointer()
                                                .outline()
                                                .with_size(Size::Small)
                                                .icon(IconName::FolderOpen)
                                                .label(tr_or(tr, "openDownloadFolder", "Open download folder").to_string())
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.open_downloads_folder(cx);
                                                })),
                                        )
                                        .when(self.batch_is_downloading, |row| {
                                            row.child(
                                                Button::new("pl-batch-stop")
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
                                                    .label(tr_or(tr, "cancel", "Cancel").to_string())
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.stop_batch_download(cx);
                                                    })),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .p_3()
                                .gap_2()
                                .rounded(px(10.))
                                .border_1()
                                .border_color(border)
                                .bg(box_main)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .text_xs()
                                        .child(
                                            div()
                                                .font_semibold()
                                                .child(tr_or(tr, "overallProgress", "Overall Progress").to_string()),
                                        )
                                        .child(div().text_color(muted).child(format!(
                                            "{} / {} ({}%)",
                                            self.batch_completed_count,
                                            self.batch_total_count,
                                            overall_pct.round() as u32
                                        ))),
                                )
                                .child(ProgressBar::new("pl-batch-overall", overall_pct).compact()),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .when_some(
                                    self.batch_items.len().checked_sub(1).filter(|_| reveal),
                                    |list, index| {
                                        list.on_children_prepainted(reveal_child(&self.page_scroll_handle, index))
                                    },
                                )
                                .children(self.batch_items.iter().enumerate().map(|(idx, item)| {
                                    h_flex_dir(cx)
                                        .w_full()
                                        .items_center()
                                        .p_3()
                                        .gap_3()
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(border)
                                        .bg(box_main)
                                        .child(
                                            div()
                                                .w(px(130.))
                                                .h(px(76.))
                                                .flex_shrink_0()
                                                .relative()
                                                .overflow_hidden()
                                                .rounded(px(10.))
                                                .bg(box_toggle)
                                                .child(thumbnail_img(&item.thumbnail))
                                                .child(
                                                    div()
                                                        .absolute()
                                                        .bottom(px(4.))
                                                        .right(px(4.))
                                                        .px_1p5()
                                                        .rounded(px(4.))
                                                        .bg(gpui_kit::black().opacity(0.78))
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(gpui_kit::white())
                                                        .child(item.kind_label.clone()),
                                                ),
                                        )
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap_1p5()
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_sm()
                                                        .font_semibold()
                                                        .child(format!("{}. {}", item.index, item.title)),
                                                )
                                                .child(ProgressBar::new(("pl-batch-prog", idx), item.percent).compact())
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_xs()
                                                        .text_color(if item.completed { completed_color } else { muted })
                                                        .child(item.status_text.clone()),
                                                ),
                                        )
                                })),
                        ),
                )
            })
    }

    fn render_selective_row(
        &self,
        idx: usize,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let row = &self.selective_entries[idx];
        let tr = &self.state.read(cx).translations;
        let copy_label = tr_or(tr, "copy", "Copy").to_owned();
        let copied_msg = tr_or(tr, "copiedText", "Copied!").to_owned();
        let box_main = hsla(palette.box_main);
        let box_toggle = hsla(palette.box_toggle);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let red = hsla(palette.red_btn);

        let status_color = if row.completed {
            if palette.is_dark { white() } else { fg }
        } else if row.failed {
            red
        } else {
            muted
        };
        let dropdown = |id: &'static str,
                        value: &str,
                        options: &'static [(&'static str, &'static str)],
                        apply: fn(&mut SelectiveRow, &str)| {
            let label = options
                .iter()
                .find(|&&(key, _)| key == value)
                .map_or_else(|| value.to_owned(), |&(_, title)| title.to_owned());
            let value = value.to_owned();
            let view = cx.weak_entity();
            div().flex_1().min_w_0().child(
                Button::new((id, idx))
                    .w_full()
                    .min_w_0()
                    .h(px(26.))
                    .pl_3()
                    .pr_1()
                    .rounded(px(6.))
                    .ghost()
                    .bg(box_toggle)
                    .with_size(Size::Small)
                    .label(label)
                    .dropdown_caret(true)
                    .disabled(self.selective_is_downloading)
                    .when(self.selective_is_downloading, |button| button.opacity(0.65))
                    .when(!self.selective_is_downloading, |button| {
                        button.cursor_pointer()
                    })
                    .dropdown_menu(move |menu, _, _| {
                        options.iter().fold(menu, |menu, &(key, title)| {
                            let view = view.clone();
                            menu.item(PopupMenuItem::new(title).checked(key == value).on_click(
                                move |_, _, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        if !view.selective_is_downloading
                                            && let Some(row) = view.selective_entries.get_mut(idx)
                                        {
                                            apply(row, key);
                                            cx.notify();
                                        }
                                    });
                                },
                            ))
                        })
                    }),
            )
        };

        h_flex()
            .id(("sel-row", idx))
            .test_support()
            .w_full()
            .h(row.height())
            .px_6()
            .py_3()
            .gap_4()
            .items_center()
            .rounded(px(12.))
            .border_1()
            .border_color(if row.selected {
                border
            } else {
                border.opacity(0.45)
            })
            .bg(if row.selected {
                box_main
            } else {
                box_main.opacity(0.6)
            })
            .child(
                Checkbox::new(("sel-cb", idx))
                    .with_size(Size::Large)
                    .mr_2()
                    .flex_shrink_0()
                    .accessibility_label(row.entry.title.clone())
                    .cursor_pointer()
                    .checked(row.selected)
                    .on_click(cx.listener(move |this, val: &bool, _, cx| {
                        if let Some(item) = this.selective_entries.get_mut(idx) {
                            item.selected = *val;
                        }
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .w(px(120.))
                    .h(px(68.))
                    .flex_shrink_0()
                    .relative()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .bg(box_toggle)
                    .child(thumbnail_img(&row.entry.thumbnail))
                    .when(!row.entry.duration_str.is_empty(), |tile| {
                        tile.child(
                            div()
                                .absolute()
                                .bottom(px(4.))
                                .right(px(4.))
                                .px_1()
                                .rounded(px(4.))
                                .bg(gpui_kit::black().opacity(0.78))
                                .text_xs()
                                .font_semibold()
                                .text_color(gpui_kit::white())
                                .child(row.entry.duration_str.clone()),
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
                            .w_full()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .child(format!("{}. {}", row.entry.index, row.entry.title)),
                    )
                    .when(!row.entry.channel.is_empty(), |col| {
                        col.child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(row.entry.channel.clone()),
                        )
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .max_w(px(556.))
                            .mt_1()
                            .gap_2()
                            .child(dropdown(
                                "sel-kind",
                                if row.is_video { "video" } else { "audio" },
                                SELECTIVE_MEDIA_KINDS,
                                |row, key| row.is_video = key == "video",
                            ))
                            .when(row.is_video, |actions| {
                                actions
                                    .child(dropdown(
                                        "sel-qual",
                                        &row.quality,
                                        VIDEO_QUALITIES,
                                        |row, key| {
                                            row.quality = key.to_owned();
                                        },
                                    ))
                                    .child(dropdown(
                                        "sel-fmt",
                                        &row.format,
                                        SELECTIVE_VIDEO_FORMATS,
                                        |row, key| {
                                            row.format = key.to_owned();
                                        },
                                    ))
                            })
                            .when(!row.is_video, |actions| {
                                actions.child(dropdown(
                                    "sel-aext",
                                    &row.audio_ext,
                                    SELECTIVE_AUDIO_FORMATS,
                                    |row, key| {
                                        row.audio_ext = key.to_owned();
                                    },
                                ))
                            }),
                    )
                    .when(row.show_progress, |col| {
                        col.child(
                            v_flex()
                                .w_full()
                                .gap_1()
                                .pt_1()
                                .child(ProgressBar::new(("pl-sel-prog", idx), row.percent).compact())
                                .child(
                                    h_flex()
                                        .w_full()
                                        .min_w_0()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_xs()
                                                .text_color(status_color)
                                                .child(row.status_text.clone()),
                                        )
                                        .when(row.failed, |status_row| {
                                            status_row.child(copy_error_button(
                                                ("copy-sel-row-error", idx),
                                                row.status_text.clone(),
                                                copy_label.clone(),
                                                copied_msg.clone(),
                                            ))
                                        }),
                                ),
                        )
                    }),
            )
    }

    fn render_selective_section(
        &self,
        palette: ThemePalette,
        reveal: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let box_main = hsla(palette.box_main);
        let box_toggle = hsla(palette.box_toggle);
        let box_toggle_on = hsla(palette.box_toggle_on);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let green = hsla(palette.green_btn);
        let blue = hsla(palette.blue_btn);
        let red = hsla(palette.red_btn);

        let total = self.selective_entries.len();
        let selected_count = self.selective_entries.iter().filter(|e| e.selected).count();
        let all_selected = total > 0 && selected_count == total;
        let auto_scroll = self.state.read(cx).config.auto_scroll_downloads;
        let list_gap = rems(0.5);
        let list_padding = rems(0.625);
        // Off-screen rows have sizes but no rendered bounds in the virtual list.
        let reveal = reveal.and_then(|index| {
            let sizes = &self.selective_item_sizes;
            let row = sizes.get(index)?;
            let gap = list_gap.to_pixels(window.rem_size());
            let top = sizes[..index]
                .iter()
                .fold(px(0.), |top, size| top + size.height + gap);
            Some((top, row.height, list_padding.to_pixels(window.rem_size())))
        });
        let overall_pct = if self.selective_total_selected > 0 {
            ((self.selective_completed_count as f32 / self.selective_total_selected as f32) * 100.0)
                .clamp(0.0, 100.0)
        } else {
            0.0
        };

        let paste_banner = self.render_paste_banner(
            self.selective_is_fetching || self.selective_is_downloading,
            cx,
        );
        let tr = &self.state.read(cx).translations;
        let empty_title = tr_or(tr, "noDownloadsYet", "No downloads yet").to_string();
        let empty_hint = tr_or(
            tr,
            "noPlaylistDownloadsHint",
            "Paste a playlist URL to start downloading.",
        )
        .to_string();

        v_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap_4()
            .child(paste_banner)
            .when_some(self.selective_error.as_ref(), |col, err| {
                let tr = &self.state.read(cx).translations;
                col.child(render_error_banner(
                    "copy-selective-error",
                    err,
                    860.,
                    8.,
                    red,
                    tr_or(tr, "copy", "Copy").to_owned(),
                    tr_or(tr, "copiedText", "Copied!").to_owned(),
                ))
            })
            .when(self.selective_is_fetching, |col| {
                col.child(
                    v_flex()
                        .flex_1()
                        .w_full()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(Spinner::new())
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(tr_or(tr, "fetchingPlaylist", "Fetching playlist...").to_string()),
                        ),
                )
            })
            .when(!self.selective_is_fetching && self.selective_entries.is_empty(), |col| {
                col.child(Self::render_empty_state(palette, empty_title, empty_hint))
            })
            .when(!self.selective_is_fetching && !self.selective_entries.is_empty(), |col| {
                col.child(
                    v_flex()
                        .w_full()
                        .max_w(px(980.))
                        .mx_auto()
                        .flex_1()
                        .min_h_0()
                        .gap_3()
                        .child(
                            h_flex()
                                .w_full()
                                .p_4()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .rounded(px(10.))
                                .border_1()
                                .border_color(border)
                                .bg(box_main)
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_base()
                                                .font_semibold()
                                                .truncate()
                                                .child(self.selective_title.clone()),
                                        )
                                        .when(!self.selective_channel.is_empty(), |c| {
                                            c.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted)
                                                    .child(self.selective_channel.clone()),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .px_2p5()
                                        .py_1()
                                        .rounded(px(6.))
                                        .bg(box_toggle)
                                        .text_xs()
                                        .font_semibold()
                                        .child(format!("{total} videos ({selected_count} selected)")),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .p_3()
                                .gap_2()
                                .items_center()
                                .justify_between()
                                .rounded(px(10.))
                                .border_1()
                                .border_color(border)
                                .bg(box_main)
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            Button::new("sel-toggle-all")
                                                .cursor_pointer()
                                                .outline()
                                                .with_size(Size::Small)
                                                .label(if all_selected { "Deselect All" } else { "Select All" })
                                                .when(self.selective_is_downloading, |control| {
                                                    control.disabled(true).cursor_default()
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toggle_select_all(cx);
                                                })),
                                        )
                                        .child(
                                            h_flex()
                                                .p_0p5()
                                                .gap_1()
                                                .rounded(px(6.))
                                                .bg(box_toggle)
                                                .child(
                                                    Button::new("bulk-vid-btn")
                                                        .cursor_pointer()
                                                        .custom(
                                                            gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                                                .color(if self.bulk_is_video { box_toggle_on } else { box_toggle })
                                                                .foreground(if self.bulk_is_video { white() } else { fg })
                                                                .hover(box_toggle_on.opacity(0.85))
                                                                .active(box_toggle_on),
                                                        )
                                                        .bg(if self.bulk_is_video { box_toggle_on } else { box_toggle })
                                                        .with_size(Size::XSmall)
                                                        .label("Video")
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.bulk_is_video = true;
                                                            cx.notify();
                                                        })),
                                                )
                                                .child(
                                                    Button::new("bulk-aud-btn")
                                                        .cursor_pointer()
                                                        .custom(
                                                            gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                                                .color(if !self.bulk_is_video { box_toggle_on } else { box_toggle })
                                                                .foreground(if !self.bulk_is_video { white() } else { fg })
                                                                .hover(box_toggle_on.opacity(0.85))
                                                                .active(box_toggle_on),
                                                        )
                                                        .bg(if !self.bulk_is_video { box_toggle_on } else { box_toggle })
                                                        .with_size(Size::XSmall)
                                                        .label("Audio")
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.bulk_is_video = false;
                                                            cx.notify();
                                                        })),
                                                ),
                                        )
                                        .when(self.bulk_is_video, |row| {
                                            row.child(div().w(px(120.)).child(Select::new(&self.bulk_quality).cursor_pointer()))
                                                .child(div().w(px(95.)).child(Select::new(&self.bulk_format).cursor_pointer()))
                                        })
                                        .when(!self.bulk_is_video, |row| {
                                            row.child(div().w(px(100.)).child(Select::new(&self.bulk_audio_ext).cursor_pointer()))
                                        })
                                        .child(
                                            Button::new("bulk-apply")
                                                .cursor_pointer()
                                                .custom(
                                                    gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                                        .color(blue)
                                                        .foreground(white())
                                                        .hover(blue.opacity(0.88))
                                                        .active(blue.opacity(0.76)),
                                                )
                                                .when(!self.selective_is_downloading, |b| b.bg(blue))
                                                .with_size(Size::Small)
                                                .label("Apply")
                                                .when(self.selective_is_downloading, |control| {
                                                    control.disabled(true).cursor_default()
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.apply_bulk_settings(cx);
                                                })),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .flex_wrap()
                                        .gap_2()
                                        .child(self.auto_scroll_toggle("pl-selective-auto-scroll", cx))
                                        .child(
                                            Button::new("sel-open-folder")
                                                .cursor_pointer()
                                                .outline()
                                                .with_size(Size::Small)
                                                .icon(IconName::FolderOpen)
                                                .label("Open Folder")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.open_downloads_folder(cx);
                                                })),
                                        )
                                        .when(self.selective_is_downloading, |row| {
                                            row.child(
                                                Button::new("sel-stop")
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
                                                    .label("Stop")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.stop_selective_downloads(cx);
                                                    })),
                                            )
                                        })
                                        .when(!self.selective_is_downloading, |row| {
                                            row.child(
                                                Button::new("sel-dl-start")
                                                    .cursor_pointer()
                                                    .custom(
                                                        gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                                            .color(green)
                                                            .foreground(white())
                                                            .hover(green.opacity(0.88))
                                                            .active(green.opacity(0.76)),
                                                    )
                                                    .when(selected_count > 0, |b| b.bg(green))
                                                    .with_size(Size::Small)
                                                    .icon(LucideIcon::Download)
                                                    .label(format!("Download Selected ({selected_count})"))
                                                    .when(selected_count == 0, |control| {
                                                        control.disabled(true).cursor_default()
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.start_selective_downloads(cx);
                                                    })),
                                            )
                                        }),
                                ),
                        )
                        .when(self.selective_is_downloading || self.selective_completed_count > 0, |col| {
                            col.child(
                                v_flex()
                                    .w_full()
                                    .p_3()
                                    .gap_2()
                                    .rounded(px(10.))
                                    .border_1()
                                    .border_color(border)
                                    .bg(box_main)
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .justify_between()
                                            .text_xs()
                                            .child(div().font_semibold().child("Overall Progress"))
                                            .child(div().text_color(muted).child(format!(
                                                "{} / {} ({}%)",
                                                self.selective_completed_count,
                                                self.selective_total_selected,
                                                overall_pct.round() as u32
                                            ))),
                                    )
                                    .child(ProgressBar::new("pl-selective-overall", overall_pct).compact()),
                            )
                        })
                        .child(
                            div()
                                .when_some(reveal, |list, (top, height, padding)| {
                                    let scroll = self.selective_auto_scroll.clone();
                                    list.on_children_prepainted(move |_, window, _| {
                                        let handle = scroll.handle();
                                        let mut viewport = handle.bounds();
                                        viewport.origin.y += padding;
                                        viewport.size.height = (viewport.size.height - padding * 2.).max(px(0.));
                                        let row = Bounds::new(
                                            point(viewport.left(), viewport.top() + top + handle.offset().y),
                                            size(viewport.size.width, height),
                                        );
                                        scroll.reveal(viewport, row, window);
                                    })
                                })
                                .id("sel-list-container")
                                .test_support()
                                .relative()
                                .w_full()
                                .flex_1()
                                .min_h(px(200.))
                                .rounded(px(12.))
                                .border_1()
                                .border_color(border)
                                .bg(mix_hex(palette.item_bg, palette.box_main, 0.35))
                                .overflow_hidden()
                                .on_scroll(self.selective_auto_scroll.on_scroll(
                                    "selective-playlist-scroll".into(),
                                    auto_scroll,
                                    window,
                                    cx,
                                ))
                                .child(
                                    v_virtual_list(
                                        cx.entity(),
                                        "sel-virtual-list",
                                        self.selective_item_sizes.clone(),
                                        move |view, visible_range, _, cx| {
                                            let mut items = Vec::with_capacity(visible_range.len());
                                            for idx in visible_range {
                                                if idx < view.selective_entries.len() {
                                                    items.push(view.render_selective_row(
                                                        idx,
                                                        palette,
                                                        cx,
                                                    ));
                                                }
                                            }
                                            items
                                        },
                                    )
                                    .size_full()
                                    .p(list_padding)
                                    .pr_4()
                                    .gap(list_gap)
                                    // The container drives the same handle for wheel and touchpad input.
                                    .overflow_hidden()
                                    .track_scroll(&self.selective_scroll_handle),
                                )
                                .child(
                                    div().absolute().inset_0().child(
                                        Scrollbar::vertical(&self.selective_scroll_handle)
                                            .id("sel-list-scrollbar")
                                            .mode(ScrollbarMode::Always)
                                            .viewport_from_layout(),
                                    ),
                                ),
                        ),
                )
            })
    }
}

impl Render for PlaylistView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (palette, download_path, batch_label, selective_label) = {
            let st = self.state.read(cx);
            let tr = &st.translations;
            (
                active_palette_or(&st.config.theme, cx),
                st.download_dir().to_string_lossy().into_owned(),
                tr_or(tr, "batchPlaylist", "Batch (All)").to_string(),
                tr_or(tr, "selectivePlaylist", "Selective (Pick Videos)").to_string(),
            )
        };

        let bg = hsla(palette.background);
        let box_main = hsla(palette.box_main);
        let box_toggle = hsla(palette.box_toggle);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let blue = hsla(palette.blue_btn);

        let folder_label = truncate_middle(&download_path, 34);

        let selective_list_active = self.mode == PlaylistMode::Selective
            && !self.selective_is_fetching
            && !self.selective_entries.is_empty();
        let auto_scroll = self.state.read(cx).config.auto_scroll_downloads;
        let reveal_batch = std::mem::take(&mut self.pending_batch_reveal)
            && auto_scroll
            && self.batch_is_downloading;
        let reveal_selective = self.pending_selective_reveal.take().filter(|_| {
            selective_list_active && auto_scroll && self.selective_is_downloading
        });

        let toggle = ModeToggle::new(
            "playlist-mode-highlight",
            self.mode == PlaylistMode::Selective,
            window,
            cx,
        );
        let mode_buttons = [
            (
                "pl-mode-batch",
                batch_label,
                PlaylistMode::Batch,
                1. - toggle.progress,
            ),
            (
                "pl-mode-selective",
                selective_label,
                PlaylistMode::Selective,
                toggle.progress,
            ),
        ]
        .map(|(id, label, mode, progress)| {
            div()
                .id(id)
                .px_5()
                .py_2()
                .cursor_pointer()
                .text_sm()
                .font_semibold()
                .text_color(muted.blend(white().opacity(progress)))
                .when(self.mode != mode, |el| {
                    el.hover(move |s| s.text_color(fg.blend(white().opacity(progress))))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.mode = mode;
                    cx.notify();
                }))
                .child(label)
        });

        let root = div()
            .id("playlist-root")
            .size_full()
            .bg(bg)
            .text_color(fg)
            .on_key_down(
                cx.listener(|this, ev: &gpui_kit::KeyDownEvent, window, cx| {
                    if (ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform)
                        && ev.keystroke.key.eq_ignore_ascii_case("v")
                        && !this.batch_is_downloading
                        && !this.selective_is_fetching
                        && !this.selective_is_downloading
                        && !this.any_input_focused(window, cx)
                    {
                        this.paste_from_clipboard(cx);
                    }
                }),
            )
            .child(
                v_flex()
                    .w_full()
                    .when(selective_list_active, |el| el.h_full().min_h_0())
                    .when(!selective_list_active, |el| el.min_h_full())
                    .max_w(px(960.))
                    .mx_auto()
                    .p_6()
                    .gap_4()
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .items_center()
                            .justify_center()
                            .flex_wrap()
                            .gap_4()
                            .child(toggle.render(mode_buttons, box_main, box_toggle, blue))
                            .child(
                                h_flex_dir(cx)
                                    .id("pl-path-pill")
                                    .test_support()
                                    .px_4()
                                    .py_2()
                                    .gap_2()
                                    .items_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(box_toggle)
                                    .bg(box_main)
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.border_color(blue).text_color(fg).bg(blue.opacity(0.08))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pick_download_folder(cx);
                                    }))
                                    .child(Icon::new(AppIcon::Folder).size(px(15.)))
                                    .child(div().text_xs().child(folder_label)),
                            ),
                    )
                    .child(match self.mode {
                        PlaylistMode::Batch => {
                            self.render_batch_section(palette, reveal_batch, cx).into_any_element()
                        }
                        PlaylistMode::Selective => self
                            .render_selective_section(palette, reveal_selective, window, cx)
                            .into_any_element(),
                    }),
            );

        if selective_list_active {
            root.overflow_hidden()
                .track_focus(&self.focus_handle)
                .into_any_element()
        } else {
            root.smooth_y_scrollbar()
                .with_auto_scroll(
                    &self.page_scroll_handle,
                    auto_scroll && self.mode == PlaylistMode::Batch,
                )
                .track_focus(&self.focus_handle)
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, test::TestWindowExt as _};

    #[gpui_kit::test]
    fn smoothly_reveals_an_offscreen_selective_row(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let executor = cx.executor();
        let (view, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            PlaylistView::new(state, window, cx)
        });
        let last = 29;
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                let entries = (0..=last)
                    .map(|index| PlaylistEntry {
                        index: index + 1,
                        id: index.to_string(),
                        title: format!("Playlist video {index}"),
                        url: format!("https://example.com/{index}"),
                        thumbnail: String::new(),
                        duration: 0.,
                        duration_str: String::new(),
                        channel: String::new(),
                    })
                    .collect();
                view.set_selective_entries_for_test("Playlist".into(), entries, cx);
                view.selective_is_downloading = true;
                view.pending_selective_reveal = Some(last);
            });
            window.render_frame(cx);
            assert!(window.try_find(("sel-row", last)).is_none());
            window.simulate_next_frame(cx);
            window.render_frame(cx);
            assert!(view.read(cx).selective_scroll_handle.offset().y < px(0.));
            assert!(window.try_find(("sel-row", last)).is_none());
        });
        for _ in 0..18 {
            executor.advance_clock(Duration::from_millis(32));
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
            });
        }
        cx.update(|window, _| {
            let row = window.find(("sel-row", last)).bounds();
            let viewport = window.find("sel-list-container").bounds();
            assert!(row.top() >= viewport.top() && row.bottom() <= viewport.bottom());
        });
    }

    #[gpui_kit::test]
    fn copy_playlist_error_buttons_copy_error_messages(cx: &mut TestAppContext) {
        let (win, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                let state = cx.new(|_| AppState::new_for_test());
                cx.new(|cx| PlaylistView::new(state, window, cx))
            })
            .expect("open test PlaylistView window")
        });
        let win = win.downcast::<gpui_kit::component::Root>().expect("Root");
        cx.update_window(*win, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.batch_error = Some("Batch playlist download failed".into());
                cx.notify();
            });
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            window.render_frame(cx);
            window.click("copy-batch-error", cx);
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("Batch playlist download failed")
            );

            view.update(cx, |view, cx| {
                view.mode = PlaylistMode::Selective;
                view.selective_error = Some("Selective playlist fetch failed".into());
                cx.notify();
            });
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            window.render_frame(cx);
            window.click("copy-selective-error", cx);
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("Selective playlist fetch failed")
            );
        })
        .unwrap();
    }
}
