//! Homepage view: faithful GPUI port of `html/index.html` `#view-home` & `src/renderer.js`.

use std::cell::Cell;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::{
    Button as BaseButton, Dialog, DialogBackdrop, DialogPopup, Easing, SelectableText, Transition,
    transition,
};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SearchableVec, Select, SelectDelegate, SelectItem, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, IndexPath, Sizable as _, Size,
    StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, AppContext as _, BoxShadow,
    ClipboardItem, Context, Div, ElementId, Entity, EventEmitter, FocusHandle, Focusable as _,
    Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Pixels, Render, SharedString, SpringAnimation, SpringConfig, Stateful,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px, radians,
};
use ytdownloader_core::formats::{
    AudioFormatOption, FormatSelection, SubtitleOption, VideoFormatOption, VideoMetadata,
    build_format_selection, build_subtitle_options,
};
use ytdownloader_core::history::HistoryItem;
use ytdownloader_core::logs::LogLevel;
use ytdownloader_core::utils::{format_time, time_to_seconds};
use ytdownloader_core::ytdlp::{
    CancelHandle, DownloadMode, DownloadSpec, YtdlError, build_download_args,
    extract_urls_from_text, fetch_metadata_with_cancel, fetch_metadata_with_opts, format_ytdlp_command, reveal_in_file_manager,
    run_download_with_logs,
};

use crate::browser_session::{EmbeddedCookieGrant, GRANT_CHAPTERS, GRANT_PREPARE_FAILED, GRANT_REQUIRED, GRANT_TTL};
use crate::app_state::{AppState, h_flex_dir, wait_for_ytdlp_update};
use crate::assets::{AppIcon, is_http_url, thumbnail_img};
use crate::mode_toggle::ModeToggle;
use crate::paste_button;
use crate::progress_bar::ProgressBar;
use crate::worker_progress::{ProgressThrottle, WORKER_CHANNEL_CAPACITY};
use crate::smooth_scroll::{AutoScroll, PAGE_ROWS_THRESHOLD, PageRows, SmoothScrollElement as _, reveal_child};
use crate::themes::{ThemePalette, active_palette_or, frosted_surface_style, glass_style, hsla};

#[derive(Clone)]
struct SelectOption {
    title: SharedString,
    value: String,
}

impl SelectItem for SelectOption {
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
struct VideoSelectOption {
    title: SharedString,
    value: String,
    quality: String,
    container: String,
    codec: String,
    bitrate: String,
    size: String,
    audio: Option<String>,
    extended: bool,
}

impl VideoSelectOption {
    fn from_format_label(label: &str, value: String, extended: bool) -> Self {
        let (details, audio) = label
            .split_once(" • 🔊")
            .map_or((label, None), |(details, lang)| {
                (details, Some(lang.trim().to_string()))
            });
        let fields: Vec<&str> = details.split(" • ").collect();
        let (codec, bitrate) = match fields.as_slice() {
            [_, _, codec, bitrate, _] => (*codec, *bitrate),
            [_, _, bitrate, _] if bitrate.ends_with(" kbps") => ("", *bitrate),
            [_, _, codec, _] => (*codec, ""),
            _ => ("", ""),
        };
        Self {
            title: SharedString::from(label.to_string()),
            value,
            quality: fields.first().copied().unwrap_or("").to_string(),
            container: fields.get(1).copied().unwrap_or("").to_ascii_uppercase(),
            codec: codec.to_string(),
            bitrate: bitrate.to_string(),
            size: fields
                .get(2..)
                .and_then(|details| details.last())
                .copied()
                .unwrap_or("")
                .to_string(),
            audio,
            extended,
        }
    }
}

impl SelectItem for VideoSelectOption {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn matches(&self, query: &str) -> bool {
        matches_format_label(&self.title, query)
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let fg = cx.theme().foreground;
        let audio_language = h_flex()
            .w(px(if self.extended { 80. } else { 60. }))
            .max_w(gpui_kit::relative(0.16))
            .min_w_0()
            .gap_1()
            .pl_1()
            .when_some(self.audio.clone(), |col, language| {
                col.child(
                    Icon::new(AppIcon::Music)
                        .xsmall()
                        .text_color(hsla(0x10b981)),
                )
                .child(div().min_w_0().truncate().text_xs().child(language))
            });

        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_1()
            .pl_2()
            .min_h_7()
            .child(crate::app_state::select_option_cursor())
            .child(
                div()
                    .w(px(if self.extended { 72. } else { 82. }))
                    .max_w(gpui_kit::relative(0.22))
                    .truncate()
                    .text_size(px(15.))
                    .font_semibold()
                    .child(self.quality.clone()),
            )
            .child(
                h_flex()
                    .w(px(if self.extended { 56. } else { 76. }))
                    .max_w(gpui_kit::relative(0.18))
                    .justify_center()
                    .child(format_badge(self.container.clone(), cx.theme().secondary)),
            )
            .when(self.extended, |row| {
                row.child(
                    div()
                        .w(px(65.))
                        .max_w(gpui_kit::relative(0.15))
                        .text_center()
                        .truncate()
                        .text_size(px(13.))
                        .font_family("JetBrains Mono")
                        .text_color(fg.opacity(0.75))
                        .child(self.codec.clone()),
                )
                .child(
                    div()
                        .w(px(90.))
                        .max_w(gpui_kit::relative(0.22))
                        .text_right()
                        .truncate()
                        .text_size(px(13.))
                        .font_family("JetBrains Mono")
                        .text_color(fg.opacity(0.85))
                        .child(self.bitrate.clone()),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_right()
                    .truncate()
                    .font_medium()
                    .child(self.size.clone())
                    .id("video-format-size")
                    .test_support(),
            )
            .child(audio_language)
    }
}

struct FormatItems<T>(SearchableVec<T>);

impl<T: SelectItem> FormatItems<T> {
    fn new(items: Vec<T>) -> Self {
        Self(items.into())
    }
}

impl<T: SelectItem + 'static> SelectDelegate for FormatItems<T> {
    type Item = T;

    fn items_count(&self, section: usize) -> usize {
        self.0.items_count(section)
    }

    fn item(&self, ix: IndexPath) -> Option<&Self::Item> {
        self.0.item(ix)
    }

    fn position<V: PartialEq>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: SelectItem<Value = V>,
    {
        SelectDelegate::position(&self.0, value)
    }

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui_kit::Task<()> {
        self.0.perform_search(query, window, cx)
    }

    fn render_item(
        &self,
        _: IndexPath,
        item: &Self::Item,
        checked: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        // The default label wrapper shrinks to its text width inside the dropdown.
        Some(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1()
                .child(item.render(window, cx))
                .child(
                    Icon::new(IconName::Check)
                        .xsmall()
                        .flex_shrink_0()
                        .when(!checked, |icon| icon.invisible()),
                )
                .into_any_element(),
        )
    }
}

fn matches_format_label(label: &str, query: &str) -> bool {
    let label = label.to_lowercase();
    query
        .split_whitespace()
        .all(|word| label.contains(&word.to_lowercase()))
}

fn format_badge(label: String, bg: Hsla) -> Div {
    div()
        .min_w_0()
        .truncate()
        .rounded(px(4.))
        .px_1p5()
        .py_0p5()
        .bg(bg)
        .text_size(px(11.))
        .font_semibold()
        .child(label)
}

#[derive(Clone)]
struct AudioSelectOption {
    title: SharedString,
    value: String,
    quality: String,
    format: String,
    size: String,
}

impl AudioSelectOption {
    fn from_format_label(label: &str, value: String) -> Self {
        if label == "No Audio" {
            return Self {
                title: SharedString::from(label.to_string()),
                value,
                quality: label.to_string(),
                format: String::new(),
                size: String::new(),
            };
        }
        let fields: Vec<&str> = label.split(" • ").collect();
        let field_count = fields.len();
        Self {
            title: SharedString::from(label.to_string()),
            value,
            quality: fields[..field_count.saturating_sub(2)].join(" • "),
            format: fields
                .get(field_count.saturating_sub(2))
                .copied()
                .unwrap_or("")
                .to_ascii_uppercase(),
            size: fields.last().copied().unwrap_or("").to_string(),
        }
    }

    fn row(&self, badge_bg: Hsla) -> Div {
        let quality = div()
            .flex_1()
            .min_w_0()
            .whitespace_normal()
            .line_clamp(2)
            .text_size(px(15.))
            .child(self.quality.clone())
            .id("audio-format-quality")
            .test_support()
            .when(!self.format.is_empty(), |quality| {
                let label = self.quality.clone();
                quality.tooltip(move |window, cx| {
                    Tooltip::new(label.clone())
                        .max_w(px(360.))
                        .whitespace_normal()
                        .build(window, cx)
                })
            });

        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .font_semibold()
            .child(quality)
            .when(!self.format.is_empty(), |row| {
                row.child(
                    h_flex()
                        .w(px(56.))
                        .max_w(gpui_kit::relative(0.2))
                        .flex_shrink_0()
                        .justify_center()
                        .child(format_badge(self.format.clone(), badge_bg)),
                )
                .child(
                    div()
                        .w(px(88.))
                        .max_w(gpui_kit::relative(0.3))
                        .flex_shrink_0()
                        .text_right()
                        .truncate()
                        .font_medium()
                        .child(self.size.clone())
                        .id("audio-format-size")
                        .test_support(),
                )
            })
    }
}

impl SelectItem for AudioSelectOption {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn matches(&self, query: &str) -> bool {
        matches_format_label(&self.title, query)
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // The dropdown measures one row for the whole list, so reserve both text lines.
        self.row(cx.theme().secondary)
            .h(gpui_kit::rems(2.5))
            .line_height(gpui_kit::rems(1.25))
            .child(crate::app_state::select_option_cursor())
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.row(gpui_kit::black().opacity(0.13)).into_any_element())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HomeMode {
    Single,
    Multiple,
}

const BROWSER_COOKIE_SETTINGS_CHANGED: &str = "The cookies selected in Preferences changed. Return to Browser to confirm this download again.";

/// A browser handoff belongs to one preview, not to the app-wide preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RequestOrigin {
    Regular,
    Browser { use_configured_cookies: bool },
}

impl RequestOrigin {
    fn is_browser(self) -> bool {
        matches!(self, Self::Browser { .. })
    }

    fn cookie_args(
        self,
        config: &ytdownloader_core::config::AppConfig,
    ) -> std::io::Result<ytdownloader_core::config::PreparedCookieArgs> {
        match self {
            Self::Regular => config.cookie_args(),
            Self::Browser {
                use_configured_cookies,
            } => {
                // In particular, do not load a local yt-dlp config which may specify
                // another browser profile even when no app cookie source is selected.
                let args = if use_configured_cookies {
                    config.cookie_args()?
                } else {
                    ytdownloader_core::config::PreparedCookieArgs::default()
                };
                Ok(args.ignore_config())
            }
        }
    }
    /// A change detector only; never retained on disk or included in diagnostics.
    fn cookie_scope(self, config: &ytdownloader_core::config::AppConfig) -> Option<u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        if !matches!(
            self,
            Self::Browser {
                use_configured_cookies: true
            }
        ) {
            return None;
        }
        let mut h = DefaultHasher::new();
        config.cookie_source.hash(&mut h);
        match config.cookie_source.as_str() {
            "browser" => config.browser.hash(&mut h),
            "netscape" => config.netscape_cookies.hash(&mut h),
            _ => {}
        }
        Some(h.finish())
    }
}

fn browser_handoff_url(raw: &str) -> Option<String> {
    let mut url = crate::browser_view::web_url(raw)?;
    // Fragments are not sent in HTTP requests and can contain sign-in tokens.
    url.set_fragment(None);
    Some(url.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MediaTab {
    Video,
    Audio,
}

const MEDIA_TAB_TRANSITION: Duration = Duration::from_millis(220);
const PRESET_BAR_TRANSITION: Duration = Duration::from_millis(220);

impl MediaTab {
    fn from_config(value: &str) -> Self {
        if value.eq_ignore_ascii_case("audio") {
            Self::Audio
        } else {
            Self::Video
        }
    }

    fn as_config_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DownloadStatus {
    Queued,
    Running,
    Paused,
    Completed(PathBuf),
    Cancelled,
    Failed(String),
}

const DOWNLOAD_EXIT: Duration = Duration::from_millis(160);
const DETAILS_DIALOG_EXIT: Duration = Duration::from_millis(200);

struct DownloadDetails {
    text: String,
    download_title: Option<String>,
    copied: bool,
    closing: bool,
}

struct DownloadEntry {
    id: u64,
    title: String,
    channel: Option<String>,
    tag_label: String,
    thumbnail: String,
    duration: f64,
    is_chapter: bool,
    is_batch: bool,
    spec: DownloadSpec,
    browser_origin: bool,
    browser_cookie_scope: Option<u64>,
    embedded_cookies: Option<EmbeddedCookieGrant>,
    command_preview: String,
    exit_started_at: Option<Instant>,
    height: Rc<Cell<Pixels>>,
    status_text: String,
    speed_text: String,
    percent: f32,
    status: DownloadStatus,
    cancel: CancelHandle,
}

impl DownloadEntry {
    fn completed_path(&self) -> Option<&Path> {
        match &self.status {
            DownloadStatus::Completed(path) => Some(path.as_path()),
            _ => None,
        }
    }

    fn failure_message(&self) -> Option<&str> {
        match &self.status {
            DownloadStatus::Failed(message) => Some(message),
            _ => None,
        }
    }

    fn is_running_or_paused(&self) -> bool {
        matches!(
            self.status,
            DownloadStatus::Running | DownloadStatus::Paused
        )
    }

    fn is_active(&self) -> bool {
        matches!(
            self.status,
            DownloadStatus::Running | DownloadStatus::Queued | DownloadStatus::Paused
        )
    }

    fn is_summary(&self) -> bool {
        matches!(
            self.status,
            DownloadStatus::Completed(_) | DownloadStatus::Failed(_)
        )
    }
}

/// Layout values shared by every row in the download list.
#[derive(Clone, Copy)]
struct DownloadListLayout {
    has_clearable: bool,
    now: Instant,
    row_gap: Pixels,
}

fn download_row_remaining(entry: &DownloadEntry, now: Instant) -> f32 {
    entry.exit_started_at.map_or(1., |started_at| {
        let elapsed = now.saturating_duration_since(started_at).as_secs_f32();
        let t = (elapsed / DOWNLOAD_EXIT.as_secs_f32()).min(1.);
        1. - t * t * (3. - 2. * t)
    })
}

fn download_channel(meta: &VideoMetadata) -> Option<String> {
    [meta.channel.as_ref(), meta.uploader.as_ref()]
        .into_iter()
        .flatten()
        .find(|name| !name.trim().is_empty())
        .cloned()
}

fn spec_format_hint(mode: &DownloadMode) -> String {
    match mode {
        DownloadMode::Video {
            output_format,
            video_ext,
            compatible_mode,
            ..
        } => {
            if *compatible_mode {
                "mp4".to_string()
            } else if !output_format.is_empty() && output_format != "auto" {
                output_format.clone()
            } else {
                video_ext.clone()
            }
        }
        DownloadMode::Audio { ext, .. } => ext.clone(),
        DownloadMode::Extract { format, .. } => {
            if format == "alac" {
                "m4a".to_string()
            } else {
                format.clone()
            }
        }
        DownloadMode::Subtitles { sub_format, .. } => sub_format.clone(),
        DownloadMode::AutoPreset { format, .. } => format.clone(),
    }
}

#[derive(Debug, Clone)]
pub enum HomeEvent {
    OpenPlaylist(String),
}

impl EventEmitter<HomeEvent> for HomeView {}

pub struct HomeView {
    state: Entity<AppState>,
    mode: HomeMode,
    mode_anim_epoch: u64,
    active_tab: MediaTab,
    media_tab_motion: Option<(Instant, Pixels)>,
    // Displayed and natural content heights from the last layout.
    media_content_heights: Rc<Cell<(Pixels, Pixels)>>,
    // Natural height of the preset bar from the last layout, used to size
    // its expand/collapse animation (see render_preset_bar_slot).
    preset_bar_height: Rc<Cell<Pixels>>,
    preset_is_video: bool,

    // Inputs & selectors
    last_url: String,
    preview_origin: RequestOrigin,
    preview_cookie_args: ytdownloader_core::config::PreparedCookieArgs,
    preview_cookie_scope: Option<u64>,
    preview_embedded: Option<EmbeddedCookieGrant>,
    batch_input: Entity<TextareaState>,
    title_input: Entity<InputState>,
    custom_args_input: Entity<TextareaState>,
    start_time_input: Entity<InputState>,
    end_time_input: Entity<InputState>,
    range_slider: Entity<SliderState>,

    video_select: Entity<SelectState<FormatItems<VideoSelectOption>>>,
    audio_for_video_select: Entity<SelectState<FormatItems<AudioSelectOption>>>,
    audio_select: Entity<SelectState<FormatItems<AudioSelectOption>>>,
    output_format_select: Entity<SelectState<Vec<SelectOption>>>,
    extract_format_select: Entity<SelectState<Vec<SelectOption>>>,
    extract_quality_select: Entity<SelectState<Vec<SelectOption>>>,
    sub_lang_select: Entity<SelectState<Vec<SelectOption>>>,
    sub_format_select: Entity<SelectState<Vec<SelectOption>>>,
    preset_quality_select: Entity<SelectState<Vec<SelectOption>>>,
    preset_format_select: Entity<SelectState<Vec<SelectOption>>>,

    // Fetched video state
    is_fetching: bool,
    paste_hovered: bool,
    paste_mouse_down: bool,
    paste_key_until: Option<Instant>,
    error_message: Option<String>,
    show_error_details: bool,
    loaded_meta: Option<VideoMetadata>,
    meta_anim_epoch: u64,
    meta_closing: bool,
    format_selection: FormatSelection,
    subtitle_options: Vec<SubtitleOption>,
    subtitles_badge: usize,

    // Advanced options state
    advanced_open: bool,
    selected_chapters: HashSet<usize>,
    download_subs_alongside: bool,
    compatible_mode: bool,
    close_on_finish: bool,
    close_after_success: bool,

    // Batch & download queue state
    is_batch_running: bool,
    batch_epoch: u64,
    batch_metadata_cancel: Option<CancelHandle>,
    downloads: Vec<DownloadEntry>,
    scroll_handle: AutoScroll,
    download_page_rows: PageRows,
    pending_download_reveal: Option<u64>,
    download_details: Option<DownloadDetails>,
    details_focus: FocusHandle,
    queued_ids: VecDeque<u64>,
    next_download_id: u64,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl HomeView {
    pub(crate) fn active_download_percents(&self) -> impl Iterator<Item = f32> + '_ {
        self.downloads
            .iter()
            .filter(|entry| {
                entry.exit_started_at.is_none() && entry.status == DownloadStatus::Running
            })
            .map(|entry| entry.percent)
    }

    pub(crate) fn is_fetching_info(&self) -> bool {
        self.is_fetching
    }

    fn queue_status_text(&self, cx: &App) -> String {
        let st = self.state.read(cx);
        if st.ytdlp_update.is_running() {
            tr_or(
                &st.translations,
                "waitingForYtdlpUpdate",
                "Waiting for yt-dlp update…",
            )
            .to_string()
        } else {
            "Queued".to_string()
        }
    }

    /// Releases queued downloads after a yt-dlp self-update finishes (or fails).
    pub(crate) fn on_ytdlp_update_finished(&mut self, cx: &mut Context<Self>) {
        let label = self.queue_status_text(cx);
        for entry in &mut self.downloads {
            if entry.status == DownloadStatus::Queued {
                entry.status_text = label.clone();
            }
        }
        self.process_queue(cx);
        cx.notify();
    }
    pub(crate) fn wants_close_after_downloads(&self) -> bool {
        self.close_on_finish && self.close_after_success
    }

    fn batch_is_current(&self, epoch: u64) -> bool {
        self.is_batch_running && self.batch_epoch == epoch
    }

    pub fn has_active_downloads(&self) -> bool {
        self.is_batch_running
            || self.downloads.iter().any(|entry| {
                matches!(
                    entry.status,
                    DownloadStatus::Queued | DownloadStatus::Running | DownloadStatus::Paused
                )
            })
    }

    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cfg = &state.read(cx).config;
        let preferred_quality = cfg.preferred_video_quality.to_string();
        let active_tab = MediaTab::from_config(&cfg.default_window);

        let batch_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("Paste video URLs (one per line)...")
        });
        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Video title"));
        let custom_args_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, usize::MAX)
                .placeholder("--sponsorblock-remove all")
        });
        let start_time_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value("00:00", window, cx);
            s
        });
        let end_time_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value("00:00", window, cx);
            s
        });
        let range_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1.0)
                .step(1.0)
                .default_value(SliderValue::Range(0.0, 1.0))
        });

        let video_select = cx.new(|cx| format_select(Vec::new(), window, cx));
        let audio_for_video_select = cx.new(|cx| format_select(Vec::new(), window, cx));
        let audio_select = cx.new(|cx| format_select(Vec::new(), window, cx));
        let sub_lang_select =
            cx.new(|cx| SelectState::new(Vec::<SelectOption>::new(), None, window, cx));

        let output_format_select = make_select(
            vec![
                opt("auto", "Auto (Default)"),
                opt("mp4", "MP4 (.mp4)"),
                opt("mkv", "MKV (.mkv)"),
                opt("webm", "WebM (.webm)"),
                opt("mov", "MOV (.mov)"),
            ],
            "auto",
            window,
            cx,
        );
        let extract_format_select = make_select(
            vec![
                opt("mp3", "MP3"),
                opt("m4a", "M4A"),
                opt("opus", "Opus"),
                opt("wav", "WAV"),
                opt("alac", "ALAC"),
                opt("flac", "FLAC"),
            ],
            "mp3",
            window,
            cx,
        );
        let extract_quality_select = make_select(
            vec![
                opt("5", "Normal"),
                opt("0", "Best"),
                opt("2", "Good"),
                opt("8", "Bad"),
                opt("10", "Worst"),
            ],
            "5",
            window,
            cx,
        );
        let sub_format_select = make_select(
            vec![
                opt("srt", "SRT (.srt)"),
                opt("vtt", "VTT (.vtt)"),
                opt("ass", "ASS (.ass)"),
                opt("lrc", "LRC (.lrc)"),
            ],
            "srt",
            window,
            cx,
        );
        let preset_quality_select = make_select(
            vec![
                opt("4320", "8K (4320p)"),
                opt("2160", "4K (2160p)"),
                opt("1440", "1440p (2K)"),
                opt("1080", "1080p"),
                opt("720", "720p"),
                opt("480", "480p"),
                opt("360", "360p"),
            ],
            &preferred_quality,
            window,
            cx,
        );
        let preset_format_select = make_select(video_preset_formats(), "mp4", window, cx);

        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(
            &range_slider,
            window,
            |this, _, ev: &SliderEvent, window, cx| {
                let (SliderEvent::Change(val) | SliderEvent::Release(val)) = ev;
                let s = val.start().max(0.0) as u64;
                let e = val.end().max(0.0) as u64;
                this.start_time_input.update(cx, |input, cx| {
                    input.set_value(format_time(Some(s as f64)), window, cx);
                });
                this.end_time_input.update(cx, |input, cx| {
                    input.set_value(format_time(Some(e as f64)), window, cx);
                });
                cx.notify();
            },
        ));
        subs.push(cx.subscribe_in(
            &start_time_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.sync_slider_from_inputs(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &end_time_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.sync_slider_from_inputs(window, cx);
                }
            },
        ));

        Self {
            state,
            mode: HomeMode::Single,
            mode_anim_epoch: 0,
            active_tab,
            media_tab_motion: None,
            media_content_heights: Rc::new(Cell::new((px(0.), px(0.)))),
            preset_bar_height: Rc::new(Cell::new(px(0.))),
            preset_is_video: true,
            last_url: String::new(),
            preview_origin: RequestOrigin::Regular,
            preview_cookie_args: Default::default(),
            preview_cookie_scope: None,
            preview_embedded: None,
            batch_input,
            title_input,
            custom_args_input,
            start_time_input,
            end_time_input,
            range_slider,
            video_select,
            audio_for_video_select,
            audio_select,
            output_format_select,
            extract_format_select,
            extract_quality_select,
            sub_lang_select,
            sub_format_select,
            preset_quality_select,
            preset_format_select,
            is_fetching: false,
            paste_hovered: false,
            paste_mouse_down: false,
            paste_key_until: None,
            error_message: None,
            show_error_details: false,
            loaded_meta: None,
            meta_anim_epoch: 0,
            meta_closing: false,
            format_selection: FormatSelection::default(),
            subtitle_options: Vec::new(),
            subtitles_badge: 0,
            advanced_open: false,
            selected_chapters: HashSet::new(),
            download_subs_alongside: false,
            compatible_mode: false,
            close_on_finish: false,
            close_after_success: false,
            is_batch_running: false,
            batch_epoch: 0,
            batch_metadata_cancel: None,
            downloads: Vec::new(),
            scroll_handle: AutoScroll::default(),
            download_page_rows: PageRows::default(),
            pending_download_reveal: None,
            download_details: None,
            details_focus: cx.focus_handle(),
            queued_ids: VecDeque::new(),
            next_download_id: 1,
            focus_handle: cx.focus_handle(),
            _subscriptions: subs,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        self.focus_handle.focus(window, cx);
    }

    fn set_active_tab(&mut self, tab: MediaTab, cx: &mut Context<Self>) {
        if self.active_tab == tab {
            return;
        }
        self.active_tab = tab;
        self.state.update(cx, |st, _| {
            st.config.default_window = tab.as_config_str().to_string();
            st.save();
        });
        self.media_tab_motion = if cx.reduce_motion() {
            None
        } else {
            let (displayed_height, _) = self.media_content_heights.get();
            self.media_content_heights
                .set((displayed_height, displayed_height));
            Some((cx.background_executor().now(), displayed_height))
        };
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn last_url(&self) -> &str {
        &self.last_url
    }

    fn any_input_focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.batch_input.focus_handle(cx).is_focused(window)
            || self.title_input.focus_handle(cx).is_focused(window)
            || self.custom_args_input.focus_handle(cx).is_focused(window)
            || self.start_time_input.focus_handle(cx).is_focused(window)
            || self.end_time_input.focus_handle(cx).is_focused(window)
    }

    fn sync_slider_from_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dur) = self.loaded_meta.as_ref().and_then(|m| m.duration) else {
            return;
        };
        if dur < 1.0 {
            return;
        }
        let max_dur = dur.ceil() as f32;
        let start =
            (time_to_seconds(&self.start_time_input.read(cx).value()) as f32).clamp(0.0, max_dur);
        let end =
            (time_to_seconds(&self.end_time_input.read(cx).value()) as f32).clamp(start, max_dur);
        self.range_slider.update(cx, |s, cx| {
            s.set_value(SliderValue::Range(start, end), window, cx);
        });
        cx.notify();
    }

    pub fn paste_and_fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_fetching {
            return;
        }
        let Some(text) = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            self.error_message =
                Some("Clipboard does not contain text. Copy a video URL first.".into());
            self.show_error_details = false;
            cx.notify();
            return;
        };

        self.last_url = text.clone();
        self.start_fetch(text, RequestOrigin::Regular, window, cx);
    }

    fn paste_from_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const PRESS_DURATION: Duration = Duration::from_millis(150);
        let until = cx.background_executor().now() + PRESS_DURATION;
        self.paste_key_until = Some(until);
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(until.saturating_duration_since(cx.background_executor().now()))
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.paste_key_until == Some(until) {
                    this.paste_key_until = None;
                    cx.notify();
                }
            });
        })
        .detach();
        self.paste_and_fetch(window, cx);
    }

    fn paste_into_batch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        let existing = self.batch_input.read(cx).value().to_string();
        let combined = if existing.trim().is_empty() {
            text
        } else {
            format!("{}\n{text}", existing.trim_end())
        };
        self.batch_input.update(cx, |ta, cx| {
            ta.set_value(combined, window, cx);
        });
        cx.notify();
    }

    pub fn open_video_url(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_fetching {
            return;
        }
        self.mode = HomeMode::Single;
        self.last_url = url.clone();
        self.start_fetch(url, RequestOrigin::Regular, window, cx);
    }

    /// Try the ordinary single-item format picker without treating a Browser
    /// action as a paste or replacing a metadata request already in progress.
    pub(crate) fn open_browser_url(
        &mut self,
        url: String,
        use_configured_cookies: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_fetching || self.is_batch_running {
            return false;
        }
        let Some(url) = browser_handoff_url(&url) else {
            return false;
        };
        self.mode = HomeMode::Single;
        self.last_url = url.clone();
        self.start_fetch(
            url,
            RequestOrigin::Browser {
                use_configured_cookies,
            },
            window,
            cx,
        );
        true
    }

    pub(crate) fn open_browser_session_url(
        &mut self,
        url: String,
        grant: &EmbeddedCookieGrant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_fetching || self.is_batch_running {
            return false;
        }
        let Some(url) = browser_handoff_url(&url) else { return false; };
        if !grant.valid_preview(&url) { return false; }
        self.mode = HomeMode::Single;
        self.last_url = url.clone();
        let expire = grant.expiry_action();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(GRANT_TTL).await;
            expire();
        }).detach();
        self.start_fetch_with_grant(
            url,
            RequestOrigin::Browser { use_configured_cookies: false },
            Ok(ytdownloader_core::config::PreparedCookieArgs::default().ignore_config()),
            Some(grant.clone()), window, cx,
        );
        true
    }

    fn start_fetch(
        &mut self,
        url: String,
        origin: RequestOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prepared = origin.cookie_args(&self.state.read(cx).config);
        self.start_fetch_prepared(url, origin, prepared, window, cx);
    }

    fn start_fetch_prepared(
        &mut self,
        url: String,
        origin: RequestOrigin,
        prepared: std::io::Result<ytdownloader_core::config::PreparedCookieArgs>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_fetch_with_grant(url, origin, prepared, None, window, cx);
    }

    fn start_fetch_with_grant(
        &mut self,
        url: String,
        origin: RequestOrigin,
        prepared: std::io::Result<ytdownloader_core::config::PreparedCookieArgs>,
        embedded: Option<EmbeddedCookieGrant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(old) = self.preview_embedded.take() {
            old.revoke();
        }
        self.preview_embedded = embedded.clone();
        self.preview_origin = origin;
        self.is_fetching = true;
        self.paste_mouse_down = false;
        self.meta_closing = false;
        self.error_message = None;
        self.show_error_details = false;
        self.loaded_meta = None;
        self.selected_chapters.clear();
        self.download_subs_alongside = false;
        cx.notify();

        let snapshot = self.state.read(cx);
        let binaries = snapshot.binaries.clone();
        let proxy = snapshot.proxy_url();
        let Ok(cookie_args) = prepared else {
            self.is_fetching = false;
            self.preview_cookie_scope = None;
            self.preview_cookie_args = Default::default();
            self.error_message = Some(ytdownloader_core::config::COOKIE_PREPARATION_ERROR.into());
            cx.notify();
            return;
        };
        let scope = origin.cookie_scope(&snapshot.config);
        self.preview_cookie_scope = scope;
        self.preview_cookie_args = if origin.is_browser() {
            cookie_args.clone()
        } else {
            Default::default()
        };
        let logs = snapshot.logs.clone();
        let raw_url = url.clone();

        let state_entity = self.state.clone();
        let window_handle = window.window_handle();

        cx.spawn(async move |this, cx| {
            wait_for_ytdlp_update(&state_entity, cx).await;
            if scope.is_some() && state_entity.read_with(cx, |st, _| origin.cookie_scope(&st.config) != scope) {
                let _ = this.update(cx, |view, cx| {
                    view.is_fetching = false;
                    view.error_message = Some(BROWSER_COOKIE_SETTINGS_CHANGED.into());
                    cx.notify();
                });
                return;
            }
            let cookie_args = if scope.is_some() {
                let prepared = state_entity.read_with(cx, |st, _| origin.cookie_args(&st.config));
                let Ok(prepared) = prepared else {
                    let _ = this.update(cx, |view, cx| {
                        view.is_fetching = false;
                        view.error_message = Some(ytdownloader_core::config::COOKIE_PREPARATION_ERROR.into());
                        cx.notify();
                    });
                    return;
                };
                prepared
            } else {
                cookie_args
            };
            let metadata_grant = embedded.clone();
            let task = cx
                .background_executor()
                .spawn(async move {
                    if let Some(grant) = metadata_grant {
                        let cancel = CancelHandle::new();
                        let input = grant.prepare(&url, None, &cancel)?;
                        return fetch_metadata_with_cancel(
                            &binaries, &url, proxy.as_deref(), &input.cookies, None, &cancel,
                        );
                    }
                    fetch_metadata_with_opts(
                        &binaries,
                        &url,
                        proxy.as_deref(),
                        &cookie_args,
                        (!origin.is_browser()).then_some(&logs),
                    )
                });
            let result = task.await;
            let _ = window_handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |view, cx| {
                    view.is_fetching = false;
                    if let Some(grant) = embedded.as_ref()
                        && !grant.valid(&raw_url)
                    {
                        view.preview_embedded = None;
                        view.error_message = Some(localized_grant_message(&view.state.read(cx).translations, GRANT_REQUIRED));
                        cx.notify();
                        return;
                    }
                    match result {
                        Ok(mut meta) => {
                            // Thumbnail URLs may also be signed. Do not send them to
                            // the app's separate image loader/cache or notifications.
                            if origin.is_browser() {
                                meta.thumbnail = None;
                            }
                            let auto_mode = !origin.is_browser()
                                && view.state.read(cx).config.auto_download_on_paste
                                && view.mode == HomeMode::Single;
                            view.apply_loaded_metadata(meta, window, cx);
                            if auto_mode {
                                view.enqueue_auto_preset_download(cx);
                            }
                        }
                        Err(YtdlError::PlaylistUrl) if origin.is_browser() => {
                            view.preview_cookie_args = Default::default();
                            if let Some(grant) = view.preview_embedded.take() { grant.revoke(); }
                            // Playlist has its own global cookie and custom-args settings;
                            // never silently switch a Browser action to that credential scope.
                            view.error_message = Some(
                                "This is a playlist link. To use your normal download settings, paste it in Playlist.".into()
                            );
                        }
                        Err(YtdlError::PlaylistUrl) => {
                            view.error_message = None;
                            cx.emit(HomeEvent::OpenPlaylist(raw_url.clone()));
                        }
                        Err(err) => {
                            view.preview_cookie_args = Default::default();
                            if let Some(grant) = view.preview_embedded.take() { grant.revoke(); }
                            let msg = if origin.is_browser() {
                                localized_grant_message(&view.state.read(cx).translations, &browser_error(&err))
                            } else {
                                format_fetch_error(&err)
                            };
                            if !origin.is_browser() {
                                view.state.read(cx).logs.push(LogLevel::Error, "fetch", &msg);
                            }
                            view.error_message = Some(msg);
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn apply_loaded_metadata(
        &mut self,
        meta: VideoMetadata,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.title_input.update(cx, |input, cx| {
            input.set_value(meta.title.clone(), window, cx);
        });

        let dur = meta.duration.filter(|&d| d >= 1.0).map(|d| d.ceil());
        let dur_f32 = dur.unwrap_or(1.0) as f32;
        self.range_slider.update(cx, |s, cx| {
            *s = SliderState::new()
                .min(0.0)
                .max(dur_f32)
                .step(1.0)
                .default_value(SliderValue::Range(0.0, dur_f32));
            cx.notify();
        });
        self.start_time_input.update(cx, |input, cx| {
            input.set_value("00:00", window, cx);
        });
        self.end_time_input.update(cx, |input, cx| {
            input.set_value(format_time(dur), window, cx);
        });

        let (sub_opts, sub_badge, sub_default) = build_subtitle_options(&meta);
        self.subtitles_badge = sub_badge;
        let sub_select_items: Vec<SelectOption> = sub_opts
            .iter()
            .map(|o| SelectOption {
                title: SharedString::from(o.label.clone()),
                value: o.key.clone(),
            })
            .collect();
        self.sub_lang_select.update(cx, |s, cx| {
            s.set_items(sub_select_items, window, cx);
            s.set_selected_index(sub_default.map(|i| IndexPath::default().row(i)), window, cx);
        });
        self.subtitle_options = sub_opts;

        self.loaded_meta = Some(meta);
        self.media_tab_motion = None;
        self.meta_closing = false;
        self.meta_anim_epoch = self.meta_anim_epoch.wrapping_add(1);
        self.rebuild_format_selectors(window, cx);
    }

    fn rebuild_format_selectors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(meta) = &self.loaded_meta else {
            return;
        };

        let cfg = &self.state.read(cx).config;
        let sel = build_format_selection(
            meta,
            cfg.preferred_video_quality,
            &cfg.preferred_video_codec,
            &cfg.preferred_audio_format,
            cfg.show_more_formats,
        );
        let video_items: Vec<VideoSelectOption> = sel
            .video_options
            .iter()
            .map(|o| {
                VideoSelectOption::from_format_label(
                    &o.label,
                    o.value.clone(),
                    cfg.show_more_formats,
                )
            })
            .collect();
        let audio_for_video_items: Vec<AudioSelectOption> = sel
            .audio_for_video_options
            .iter()
            .map(|o| AudioSelectOption::from_format_label(&o.label, o.value.clone()))
            .collect();
        let audio_items: Vec<AudioSelectOption> = sel
            .audio_options
            .iter()
            .map(|o| AudioSelectOption::from_format_label(&o.label, o.value.clone()))
            .collect();

        self.video_select.update(cx, |s, cx| {
            s.set_items(FormatItems::new(video_items), window, cx);
            s.set_selected_index(
                sel.default_video_index.map(|i| IndexPath::default().row(i)),
                window,
                cx,
            );
        });
        self.audio_for_video_select.update(cx, |s, cx| {
            s.set_items(FormatItems::new(audio_for_video_items), window, cx);
            s.set_selected_index(
                sel.default_audio_for_video_index
                    .map(|i| IndexPath::default().row(i)),
                window,
                cx,
            );
        });
        self.audio_select.update(cx, |s, cx| {
            s.set_items(FormatItems::new(audio_items), window, cx);
            s.set_selected_index(
                sel.default_audio_index.map(|i| IndexPath::default().row(i)),
                window,
                cx,
            );
        });

        self.format_selection = sel;
    }

    fn set_preset_kind(&mut self, is_video: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.preset_is_video = is_video;
        let items = if is_video {
            video_preset_formats()
        } else {
            audio_preset_formats()
        };
        let default_fmt = if is_video { "mp4" } else { "mp3" };
        let idx = items
            .iter()
            .position(|o| o.value == default_fmt)
            .map(|i| IndexPath::default().row(i));
        self.preset_format_select.update(cx, |s, cx| {
            s.set_items(items, window, cx);
            s.set_selected_index(idx, window, cx);
        });
        cx.notify();
    }

    fn pick_download_folder(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select Download Folder".into()),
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

    fn current_range_option(
        &self,
        meta: &VideoMetadata,
        cx: &App,
    ) -> (Option<String>, Option<f64>) {
        let Some(dur) = meta.duration.filter(|&d| d >= 1.0).map(|d| d.ceil()) else {
            return (None, None);
        };
        let start_str = self.start_time_input.read(cx).value().trim().to_string();
        let end_str = self.end_time_input.read(cx).value().trim().to_string();
        let start_sec = time_to_seconds(&start_str);
        let end_sec = time_to_seconds(&end_str);
        if start_sec <= 0.5 && (end_sec <= 0.0 || (end_sec - dur).abs() < 1.0) {
            return (None, None);
        }
        if end_sec > start_sec {
            (
                Some(format!("*{start_str}-{end_str}")),
                Some(end_sec - start_sec),
            )
        } else {
            (None, None)
        }
    }

    fn current_sidecar_subs(&self, cx: &App) -> Option<(String, String)> {
        if !self.download_subs_alongside || self.subtitle_options.is_empty() {
            return None;
        }
        let lang = self.sub_lang_select.read(cx).selected_value()?.clone();
        let fmt = self
            .sub_format_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "srt".to_string());
        Some((lang, fmt))
    }

    fn combined_custom_args(&self, cx: &App) -> String {
        let global_custom = self
            .state
            .read(cx)
            .config
            .custom_yt_dlp_args
            .trim()
            .to_string();
        let home_custom = self.custom_args_input.read(cx).value().trim().to_string();
        [global_custom, home_custom]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn make_base_spec(
        &mut self,
        url: String,
        title: String,
        mode: DownloadMode,
        origin: RequestOrigin,
        cx: &mut Context<Self>,
    ) -> Option<DownloadSpec> {
        let st = self.state.read(cx);
        let cookie_args = if origin.is_browser() {
            self.preview_cookie_args.clone()
        } else {
            match st.config.cookie_args() {
                Ok(args) => args,
                Err(_) => {
                    self.error_message =
                        Some(ytdownloader_core::config::COOKIE_PREPARATION_ERROR.into());
                    cx.notify();
                    return None;
                }
            }
        };
        if self.error_message.as_deref() == Some(ytdownloader_core::config::COOKIE_PREPARATION_ERROR) {
            self.error_message = None;
        }
        let filename_template = match &mode {
            DownloadMode::Audio { .. }
            | DownloadMode::Extract { .. }
            | DownloadMode::AutoPreset {
                is_video: false, ..
            } => Some(st.config.filename_template_audio.clone()),
            DownloadMode::Video { .. } | DownloadMode::AutoPreset { is_video: true, .. } => {
                Some(st.config.filename_template_video.clone())
            }
            DownloadMode::Subtitles { .. } => None,
        };
        Some(DownloadSpec {
            url,
            title,
            download_dir: st.download_dir(),
            mode,
            // Arbitrary saved args can re-enable cookies/config files. Browser jobs
            // deliberately use typed format/range/subtitle controls only.
            custom_args: if origin.is_browser() {
                String::new()
            } else {
                self.combined_custom_args(cx)
            },
            proxy: st.proxy_url(),
            cookie_args,
            concurrent_fragments: st.config.concurrent_fragments,
            embed_thumbnail: st.config.embed_thumbnail,
            range_cmd: None,
            chapter_title: None,
            sidecar_subs: None,
            target_duration_secs: None,
            filename_template,
        })
    }

    fn enqueue_primary_download(&mut self, is_extract: bool, cx: &mut Context<Self>) {
        let Some(meta) = self.loaded_meta.clone() else {
            return;
        };
        let url = meta_url(&meta, &self.last_url, self.preview_origin);
        let title = effective_title(&self.title_input.read(cx).value(), &meta.title);

        let (mode, tag_label) = if is_extract {
            let fmt = self
                .extract_format_select
                .read(cx)
                .selected_value()
                .cloned()
                .unwrap_or_else(|| "mp3".to_string());
            let qual = self
                .extract_quality_select
                .read(cx)
                .selected_value()
                .cloned()
                .unwrap_or_else(|| "5".to_string());
            (
                DownloadMode::Extract {
                    format: fmt.clone(),
                    quality: qual,
                },
                format!("Audio ({})", fmt.to_ascii_uppercase()),
            )
        } else {
            match self.active_tab {
                MediaTab::Video => {
                    let Some(video_opt) = self.selected_video_option(cx) else {
                        self.error_message = Some("No video format selected.".into());
                        cx.notify();
                        return;
                    };
                    let audio_opt = self.selected_audio_for_video_option(cx);
                    let (audio_format_id, audio_ext) = audio_opt
                        .map(|a| (a.format_id, a.ext))
                        .unwrap_or_else(|| ("none".to_string(), "none".to_string()));
                    let output_format = self
                        .output_format_select
                        .read(cx)
                        .selected_value()
                        .cloned()
                        .unwrap_or_else(|| "auto".to_string());
                    (
                        DownloadMode::Video {
                            video_format_id: video_opt.format_id,
                            video_ext: video_opt.ext,
                            video_codec: video_opt.vcodec,
                            video_has_audio: video_opt.has_audio,
                            audio_format_id,
                            audio_ext,
                            output_format,
                            compatible_mode: self.compatible_mode,
                        },
                        "Video".to_string(),
                    )
                }
                MediaTab::Audio => {
                    let Some(audio_opt) = self.selected_audio_option(cx) else {
                        self.error_message = Some("No audio format selected.".into());
                        cx.notify();
                        return;
                    };
                    (
                        DownloadMode::Audio {
                            format_id: audio_opt.format_id,
                            ext: audio_opt.ext,
                        },
                        "Audio".to_string(),
                    )
                }
            }
        };

        let (range_cmd, target_dur) = self.current_range_option(&meta, cx);
        let final_tag = match range_cmd.as_deref() {
            Some(r) => format!("{tag_label} • {}", r.trim_start_matches('*')),
            None => tag_label,
        };
        let thumbnail = meta.thumbnail.clone().unwrap_or_default();
        let duration = target_dur.or(meta.duration).unwrap_or(0.0);
        let Some(mut spec) = self.make_base_spec(url, title.clone(), mode, self.preview_origin, cx)
        else {
            return;
        };
        spec.range_cmd = range_cmd;
        spec.sidecar_subs = self.current_sidecar_subs(cx);
        spec.target_duration_secs = target_dur;

        self.loaded_meta = None;
        self.preview_cookie_args = Default::default();
        self.enqueue_job(
            title,
            download_channel(&meta),
            final_tag,
            thumbnail,
            duration,
            false,
            false,
            spec,
            cx,
        );
    }

    fn enqueue_auto_preset_download(&mut self, cx: &mut Context<Self>) {
        let Some(meta) = self.loaded_meta.clone() else {
            return;
        };
        let url = meta_url(&meta, &self.last_url, self.preview_origin);
        let title = effective_title(&self.title_input.read(cx).value(), &meta.title);
        let quality = self
            .preset_quality_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "1080".to_string());
        let format = self
            .preset_format_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| if self.preset_is_video { "mp4" } else { "mp3" }.to_string());
        let preferred_codec = self.state.read(cx).config.preferred_video_codec.clone();

        let mode = DownloadMode::AutoPreset {
            is_video: self.preset_is_video,
            quality,
            format,
            preferred_codec,
            compatible_mode: self.compatible_mode,
        };
        let tag = if self.preset_is_video {
            "Video • Auto".to_string()
        } else {
            "Audio • Auto".to_string()
        };
        let thumbnail = meta.thumbnail.clone().unwrap_or_default();
        let duration = meta.duration.unwrap_or(0.0);
        let Some(spec) = self.make_base_spec(url, title.clone(), mode, self.preview_origin, cx)
        else {
            return;
        };
        self.loaded_meta = None;
        self.preview_cookie_args = Default::default();
        self.enqueue_job(
            title,
            download_channel(&meta),
            tag,
            thumbnail,
            duration,
            false,
            false,
            spec,
            cx,
        );
    }

    fn download_selected_chapters(&mut self, cx: &mut Context<Self>) {
        if self.preview_embedded.is_some() {
            self.error_message = Some(localized_grant_message(&self.state.read(cx).translations, GRANT_CHAPTERS));
            cx.notify();
            return;
        }
        let Some(meta) = self.loaded_meta.clone() else {
            return;
        };
        if self.selected_chapters.is_empty() {
            return;
        }
        let url = meta_url(&meta, &self.last_url, self.preview_origin);
        let base_title = effective_title(&self.title_input.read(cx).value(), &meta.title);

        let mut indices: Vec<usize> = self.selected_chapters.iter().copied().collect();
        indices.sort_unstable();

        let (mode, kind_name) = match self.active_tab {
            MediaTab::Video => {
                let Some(v) = self.selected_video_option(cx) else {
                    return;
                };
                let (af, ae) = self
                    .selected_audio_for_video_option(cx)
                    .map(|a| (a.format_id, a.ext))
                    .unwrap_or_else(|| ("none".into(), "none".into()));
                let out_fmt = self
                    .output_format_select
                    .read(cx)
                    .selected_value()
                    .cloned()
                    .unwrap_or_else(|| "auto".into());
                (
                    DownloadMode::Video {
                        video_format_id: v.format_id,
                        video_ext: v.ext,
                        video_codec: v.vcodec,
                        video_has_audio: v.has_audio,
                        audio_format_id: af,
                        audio_ext: ae,
                        output_format: out_fmt,
                        compatible_mode: self.compatible_mode,
                    },
                    "Video",
                )
            }
            MediaTab::Audio => {
                let Some(a) = self.selected_audio_option(cx) else {
                    return;
                };
                (
                    DownloadMode::Audio {
                        format_id: a.format_id,
                        ext: a.ext,
                    },
                    "Audio",
                )
            }
        };

        let sidecar = self.current_sidecar_subs(cx);
        self.loaded_meta = None;

        for idx in indices {
            let Some(ch) = meta.chapters.get(idx) else {
                continue;
            };
            let start_sec = ch.start_time.unwrap_or(0.0).max(0.0).floor();
            let end_sec = ch
                .end_time
                .or(meta.duration)
                .unwrap_or(start_sec)
                .max(start_sec)
                .floor();
            let start_str = format_time(Some(start_sec));
            let end_str = format_time(Some(end_sec));
            let ch_title = ch
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Chapter {}", idx + 1));
            let numbered = format!("{}. {ch_title}", idx + 1);
            let full_title = format!("{base_title} - {numbered}");
            let range = format!("*{start_str}-{end_str}");
            let dur = (end_sec - start_sec).max(1.0);

            let Some(mut spec) = self.make_base_spec(
                url.clone(),
                full_title.clone(),
                mode.clone(),
                self.preview_origin,
                cx,
            ) else {
                return;
            };
            spec.range_cmd = Some(range);
            spec.chapter_title = Some(numbered.clone());
            spec.sidecar_subs = sidecar.clone();
            spec.target_duration_secs = Some(dur);
            self.enqueue_job(
                full_title,
                download_channel(&meta),
                format!("{kind_name} • {numbered}"),
                meta.thumbnail.clone().unwrap_or_default(),
                dur,
                true,
                false,
                spec,
                cx,
            );
        }
        self.preview_cookie_args = Default::default();
    }

    fn download_subtitles_only(&mut self, cx: &mut Context<Self>) {
        let Some(meta) = self.loaded_meta.clone() else {
            return;
        };
        let Some(sub_lang) = self.sub_lang_select.read(cx).selected_value().cloned() else {
            return;
        };
        let sub_format = self
            .sub_format_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "srt".to_string());
        let url = meta_url(&meta, &self.last_url, self.preview_origin);
        let title = effective_title(&self.title_input.read(cx).value(), &meta.title);

        let Some(spec) = self.make_base_spec(
            url,
            title.clone(),
            DownloadMode::Subtitles {
                sub_lang: sub_lang.clone(),
                sub_format: sub_format.clone(),
            },
            self.preview_origin,
            cx,
        ) else {
            return;
        };
        let thumbnail = meta.thumbnail.clone().unwrap_or_default();
        self.loaded_meta = None;
        self.preview_cookie_args = Default::default();
        self.enqueue_job(
            title,
            download_channel(&meta),
            format!("Subtitles ({sub_lang}.{sub_format})"),
            thumbnail,
            0.0,
            false,
            false,
            spec,
            cx,
        );
    }

    fn start_batch_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_batch_running {
            return;
        }
        self.error_message = None;
        let text = self.batch_input.read(cx).value().to_string();
        let urls = extract_urls_from_text(&text);
        if urls.is_empty() {
            self.error_message = Some("No valid http:// or https:// URLs found.".into());
            cx.notify();
            return;
        }

        self.is_batch_running = true;
        self.batch_epoch = self.batch_epoch.wrapping_add(1);
        let epoch = self.batch_epoch;
        let batch_cancel = CancelHandle::new();
        self.batch_metadata_cancel = Some(batch_cancel.clone());
        cx.notify();

        let quality = self
            .preset_quality_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "1080".to_string());
        let format = self
            .preset_format_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| if self.preset_is_video { "mp4" } else { "mp3" }.to_string());
        let is_video = self.preset_is_video;
        let compat = self.compatible_mode;

        let st = self.state.read(cx);
        let binaries = st.binaries.clone();
        let preferred_codec = st.config.preferred_video_codec.clone();
        let proxy = st.proxy_url();
        let Ok(cookie_args) = st.config.cookie_args() else {
            self.is_batch_running = false;
            self.batch_metadata_cancel = None;
            self.error_message = Some(ytdownloader_core::config::COOKIE_PREPARATION_ERROR.into());
            cx.notify();
            return;
        };
        let logs = st.logs.clone();
        let window_handle = window.window_handle();
        let state_entity = self.state.clone();

        cx.spawn(async move |this, cx| {
            for url in urls {
                if !this.read_with(cx, |view, _| view.batch_is_current(epoch)).unwrap_or(false) {
                    return;
                }

                wait_for_ytdlp_update(&state_entity, cx).await;
                if !this.read_with(cx, |view, _| view.batch_is_current(epoch)).unwrap_or(false) {
                    return;
                }
                let bins_c = binaries.clone();
                let url_c = url.clone();
                let proxy_c = proxy.clone();
                let cookies_c = cookie_args.clone();
                let logs_c = logs.clone();
                let cancel_c = batch_cancel.clone();
                let meta_res = cx
                    .background_executor()
                    .spawn(async move {
                        fetch_metadata_with_cancel(
                            &bins_c,
                            &url_c,
                            proxy_c.as_deref(),
                            &cookies_c,
                            Some(&logs_c),
                            &cancel_c,
                        )
                    })
                    .await;

                let (title, thumbnail, duration, channel) = match meta_res {
                    Ok(ref m) => (
                        if m.title.is_empty() {
                            url.clone()
                        } else {
                            m.title.clone()
                        },
                        m.thumbnail.clone().unwrap_or_default(),
                        m.duration.unwrap_or(0.0),
                        download_channel(m),
                    ),
                    _ => (url.clone(), String::new(), 0.0, None),
                };

                let _ = this.update(cx, |view, cx| {
                    if !view.batch_is_current(epoch) {
                        return;
                    }
                    let mode = DownloadMode::AutoPreset {
                        is_video,
                        quality: quality.clone(),
                        format: format.clone(),
                        preferred_codec: preferred_codec.clone(),
                        compatible_mode: compat,
                    };
                    let tag = if is_video {
                        format!("Batch • Video {quality}p")
                    } else {
                        format!("Batch • Audio {}", format.to_ascii_uppercase())
                    };
                    let Some(spec) =
                        view.make_base_spec(url, title.clone(), mode, RequestOrigin::Regular, cx)
                    else {
                        // Stop preparing new jobs without cancelling downloads
                        // that already started with successfully prepared cookies.
                        view.is_batch_running = false;
                        view.batch_epoch = view.batch_epoch.wrapping_add(1);
                        view.batch_metadata_cancel = None;
                        cx.notify();
                        return;
                    };
                    view.enqueue_job(
                        title, channel, tag, thumbnail, duration, false, true, spec, cx,
                    );
                });
            }

            let _ = window_handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |view, cx| {
                    if !view.batch_is_current(epoch) {
                        return;
                    }
                    view.is_batch_running = false;
                    view.batch_metadata_cancel = None;
                    view.batch_input.update(cx, |ta, cx| {
                        ta.set_value("", window, cx);
                    });
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn stop_batch_downloads(&mut self, cx: &mut Context<Self>) {
        self.batch_epoch = self.batch_epoch.wrapping_add(1);
        self.is_batch_running = false;
        if let Some(cancel) = self.batch_metadata_cancel.take() {
            cancel.cancel();
        }
        for d in &self.downloads {
            if d.is_batch && d.status == DownloadStatus::Running {
                d.cancel.cancel();
            }
        }
        self.remove_downloads(
            |entry| entry.is_batch && entry.status == DownloadStatus::Queued,
            cx,
        );
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_job(
        &mut self,
        title: String,
        channel: Option<String>,
        tag_label: String,
        thumbnail: String,
        duration: f64,
        is_chapter: bool,
        is_batch: bool,
        spec: DownloadSpec,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_download_id;
        self.next_download_id += 1;

        let browser_origin = !is_batch && self.preview_origin.is_browser();
        let embedded_cookies = if browser_origin {
            self.preview_embedded.take()
        } else {
            None
        };
        if let Some(grant) = embedded_cookies.as_ref()
            && !grant.claim(&spec.url, id)
        {
            self.error_message = Some(localized_grant_message(&self.state.read(cx).translations, GRANT_REQUIRED));
            cx.notify();
            return;
        }
        let st = self.state.read(cx);
        let command_preview = if browser_origin {
            // An address copied from the browser may be a short-lived signed URL.
            "Browser download (private URL omitted)".into()
        } else {
            let prepared = build_download_args(&st.binaries, &spec);
            format_ytdlp_command(st.binaries.yt_dlp.as_deref(), &prepared.args)
        };
        let max_active = st.config.max_active_downloads.max(1);
        let active_count = self
            .downloads
            .iter()
            .filter(|d| d.status == DownloadStatus::Running)
            .count();
        let has_active_chapter = self
            .downloads
            .iter()
            .any(|d| d.is_chapter && d.status == DownloadStatus::Running);

        let updating_ytdlp = st.ytdlp_update.is_running();
        let can_start_now = !updating_ytdlp
            && active_count < max_active
            && !(is_chapter && has_active_chapter);

        self.downloads.insert(
            0,
            DownloadEntry {
                id,
                title,
                channel,
                tag_label,
                thumbnail,
                duration,
                is_chapter,
                is_batch,
                spec,
                browser_origin,
                browser_cookie_scope: if browser_origin {
                    self.preview_cookie_scope
                } else {
                    None
                },
                embedded_cookies,
                command_preview,
                exit_started_at: None,
                height: Rc::default(),
                status_text: if can_start_now {
                    "Preparing...".into()
                } else if updating_ytdlp {
                    tr_or(
                        &st.translations,
                        "waitingForYtdlpUpdate",
                        "Waiting for yt-dlp update…",
                    )
                    .to_string()
                } else {
                    "Queued".into()
                },
                speed_text: String::new(),
                percent: 0.0,
                status: if can_start_now {
                    DownloadStatus::Running
                } else {
                    DownloadStatus::Queued
                },
                cancel: CancelHandle::new(),
            },
        );

        if can_start_now {
            self.spawn_download_entry(id, cx);
        } else {
            self.queued_ids.push_back(id);
            self.pending_download_reveal = self
                .state
                .read(cx)
                .config
                .auto_scroll_downloads
                .then_some(id);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn push_test_download(
        &mut self,
        title: &str,
        thumbnail: &str,
        completed: bool,
        cx: &mut Context<Self>,
    ) {
        let mode = DownloadMode::AutoPreset {
            is_video: true,
            quality: "1080".into(),
            format: "mp4".into(),
            preferred_codec: "avc1".into(),
            compatible_mode: false,
        };
        let spec = self.make_base_spec(
            "https://example.com/v".into(),
            title.into(),
            mode,
            RequestOrigin::Regular,
            cx,
        ).unwrap();
        let id = 9999 + self.downloads.len() as u64;
        self.downloads.insert(
            0,
            DownloadEntry {
                id,
                title: title.to_string(),
                channel: Some("Example channel".into()),
                tag_label: "Video 1080p".to_string(),
                thumbnail: thumbnail.to_string(),
                duration: 120.0,
                is_chapter: false,
                is_batch: false,
                spec,
                browser_origin: false,
                browser_cookie_scope: None,
                embedded_cookies: None,
                command_preview: "yt-dlp --no-playlist https://example.com/v".into(),
                exit_started_at: None,
                height: Rc::default(),
                status_text: "Downloading 45%".into(),
                speed_text: "2.4 MiB/s".into(),
                percent: 45.0,
                status: if completed {
                    DownloadStatus::Completed(PathBuf::from("sample.mp4"))
                } else {
                    DownloadStatus::Running
                },
                cancel: CancelHandle::new(),
            },
        );
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn push_failed_test_download(&mut self, message: &str, cx: &mut Context<Self>) {
        self.push_test_download("Failed download", "", false, cx);
        self.downloads[0].status = DownloadStatus::Failed(message.into());
        self.downloads[0].speed_text.clear();
    }

    fn process_queue(&mut self, cx: &mut Context<Self>) {
        if self.state.read(cx).ytdlp_update.is_running() {
            return;
        }
        let max_active = self.state.read(cx).config.max_active_downloads.max(1);
        loop {
            let active_count = self
                .downloads
                .iter()
                .filter(|d| d.status == DownloadStatus::Running)
                .count();
            if active_count >= max_active {
                break;
            }
            let has_active_chapter = self
                .downloads
                .iter()
                .any(|d| d.is_chapter && d.status == DownloadStatus::Running);

            let Some(pos) = self.queued_ids.iter().position(|qid| {
                self.downloads
                    .iter()
                    .find(|d| d.id == *qid && d.status == DownloadStatus::Queued)
                    .is_some_and(|d| !(d.is_chapter && has_active_chapter))
            }) else {
                break;
            };

            let next_id = self.queued_ids.remove(pos).expect("checked position");
            self.spawn_download_entry(next_id, cx);
        }
    }

    fn spawn_download_entry(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads.iter_mut().find(|d| d.id == id) else {
            return;
        };
        // The metadata and queued/retried download must not silently switch to a
        // new Preferences cookie source selected since the Browser handoff.
        if let Some(expected) = entry.browser_cookie_scope {
            let origin = RequestOrigin::Browser {
                use_configured_cookies: true,
            };
            if origin.cookie_scope(&self.state.read(cx).config) != Some(expected) {
                entry.status_text = "Failed".into();
                entry.status = DownloadStatus::Failed(BROWSER_COOKIE_SETTINGS_CHANGED.into());
                cx.notify();
                return;
            }
            let Ok(args) = origin.cookie_args(&self.state.read(cx).config) else {
                entry.status_text = "Failed".into();
                entry.status = DownloadStatus::Failed(
                    ytdownloader_core::config::COOKIE_PREPARATION_ERROR.into(),
                );
                cx.notify();
                return;
            };
            entry.spec.cookie_args = args;
        }
        entry.status = DownloadStatus::Running;
        entry.status_text = "Preparing...".into();
        entry.speed_text.clear();
        entry.cancel = CancelHandle::new();

        let spec = entry.spec.clone();
        let embedded_cookies = entry.embedded_cookies.clone();
        let browser_origin = entry.browser_origin;
        let cancel = entry.cancel.clone();
        let st = self.state.read(cx);
        self.pending_download_reveal = st.config.auto_scroll_downloads.then_some(id);
        let binaries = st.binaries.clone();
        let logs = st.logs.clone();

        enum Msg {
            Progress(ytdownloader_core::ytdlp::ProgressEvent),
            Finished(Result<(PathBuf, u64), YtdlError>),
        }

        let (tx, rx) = async_channel::bounded::<Msg>(WORKER_CHANNEL_CAPACITY);
        std::thread::spawn(move || {
            let send = |event| { let _ = tx.send_blocking(Msg::Progress(event)); };
            let mut throttle = ProgressThrottle::default();
            let res = (|| {
                let input = match embedded_cookies.as_ref() {
                    Some(grant) => Some(grant.prepare(&spec.url, Some(id), &cancel)?),
                    None => None,
                };
                let mut spec = spec;
                if let Some(input) = &input {
                    spec.cookie_args = input.cookies.clone();
                }
                run_download_with_logs(&binaries, &spec, &cancel, (!browser_origin).then_some(&logs), |event| {
                    throttle.push(event, &send);
                }).map(|path| {
                    let size = std::fs::metadata(&path).map(|metadata| metadata.len()).unwrap_or(0);
                    (path, size)
                })
            })();
            throttle.flush(&send);
            let _ = tx.send_blocking(Msg::Finished(res));
        });

        cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let mut done = false;
                let updated = this.update(cx, |view, cx| {
                    if let Some(entry) = view.downloads.iter_mut().find(|d| d.id == id) {
                        match msg {
                            Msg::Progress(ev) => {
                                if let Some(pct) = ev.percent {
                                    if entry.percent >= 99.0 && pct < entry.percent {
                                        entry.percent = pct;
                                    } else {
                                        entry.percent = entry.percent.max(pct);
                                    }
                                }
                                if let Some(status) = ev.status {
                                    entry.status_text = status;
                                }
                                let mut meta_parts = Vec::new();
                                if let Some(speed) = ev.speed {
                                    meta_parts.push(speed);
                                }
                                if let Some(eta) = ev.eta {
                                    meta_parts.push(format!("ETA {eta}"));
                                }
                                entry.speed_text = meta_parts.join(" • ");
                            }
                            Msg::Finished(res) => {
                                done = true;
                                entry.speed_text.clear();
                                match res {
                                    Ok((path, file_size)) => {
                                        view.close_after_success |= view.close_on_finish;
                                        entry.percent = 100.0;
                                        entry.status_text = "Completed".into();
                                        let filename = path
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or(&entry.title)
                                            .to_string();
                                        let format = path
                                            .extension()
                                            .and_then(|e| e.to_str())
                                            .map(|s| s.to_ascii_lowercase())
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or_else(|| spec_format_hint(&entry.spec.mode));
                                        let history_item = HistoryItem {
                                            extra: match &entry.spec.mode {
                                                DownloadMode::Audio { .. }
                                                | DownloadMode::Extract { .. }
                                                | DownloadMode::AutoPreset {
                                                    is_video: false,
                                                    ..
                                                } => Some("audio"),
                                                DownloadMode::Subtitles { .. } => None,
                                                _ => Some("video"),
                                            }
                                            .map(|kind| ("mediaType".into(), kind.into()))
                                            .into_iter()
                                            .collect(),
                                            title: entry.title.clone(),
                                            url: if browser_origin {
                                                String::new()
                                            } else {
                                                entry.spec.url.clone()
                                            },
                                            filename,
                                            file_path: path.to_string_lossy().into_owned(),
                                            file_size,
                                            format,
                                            thumbnail: if browser_origin {
                                                String::new()
                                            } else {
                                                entry.thumbnail.clone()
                                            },
                                            duration: entry.duration,
                                            ..Default::default()
                                        };
                                        entry.spec.cookie_args = Default::default();
                                        if let Some(grant) = entry.embedded_cookies.take() { grant.revoke(); }
                                        entry.status = DownloadStatus::Completed(path.clone());
                                        crate::notifications::download_completed(
                                            entry.title.clone(),
                                            path.clone(),
                                            if browser_origin {
                                                String::new()
                                            } else {
                                                entry.thumbnail.clone()
                                            },
                                        );
                                        view.state.update(cx, |st, cx| {
                                            st.logs.push(
                                                LogLevel::Info,
                                                "download",
                                                if browser_origin {
                                                    "Browser download completed.".to_string()
                                                } else {
                                                    format!("Completed: {}", path.display())
                                                },
                                            );
                                            st.record_history(history_item);
                                            cx.notify();
                                        });
                                    }
                                    Err(YtdlError::Paused) => {
                                        entry.status_text = "Paused".into();
                                        entry.status = DownloadStatus::Paused;
                                    }
                                    Err(YtdlError::Cancelled) => {
                                        entry.spec.cookie_args = Default::default();
                                        if let Some(grant) = entry.embedded_cookies.take() { grant.revoke(); }
                                        entry.status_text = "Cancelled".into();
                                        entry.status = DownloadStatus::Cancelled;
                                    }
                                    Err(err) => {
                                        let msg = if browser_origin {
                                            localized_grant_message(&view.state.read(cx).translations, &browser_error(&err))
                                        } else {
                                            err.to_string()
                                        };
                                        entry.status_text = "Failed".into();
                                        entry.status = DownloadStatus::Failed(msg);
                                    }
                                }
                                view.process_queue(cx);
                            }
                        }
                        cx.notify();
                    }
                });
                if updated.is_err() || done {
                    break;
                }
            }
        })
        .detach();
    }

    fn retry_download(&mut self, id: u64, cx: &mut Context<Self>) {
        let queue_label = self.queue_status_text(cx);
        let Some(entry) = self.downloads.iter_mut().find(|entry| {
            entry.id == id
                && entry.exit_started_at.is_none()
                && matches!(entry.status, DownloadStatus::Failed(_))
        }) else {
            return;
        };
        entry.status = DownloadStatus::Queued;
        entry.status_text = queue_label;
        entry.percent = 0.;
        self.queued_ids.push_back(id);
        self.process_queue(cx);
        cx.notify();
    }

    fn toggle_pause_resume(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(status) = self
            .downloads
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.status.clone())
        else {
            return;
        };
        match status {
            DownloadStatus::Running => {
                if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                    d.cancel.pause();
                    d.status_text = "Pausing...".into();
                }
            }
            DownloadStatus::Queued => {
                self.queued_ids.retain(|qid| *qid != id);
                if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                    d.status = DownloadStatus::Paused;
                    d.status_text = "Paused".into();
                }
            }
            DownloadStatus::Paused => {
                if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                    d.status = DownloadStatus::Queued;
                    d.status_text = "Queued".into();
                }
                self.queued_ids.push_back(id);
                self.process_queue(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn selected_video_option(&self, cx: &App) -> Option<VideoFormatOption> {
        let val = self.video_select.read(cx).selected_value()?.clone();
        self.format_selection
            .video_options
            .iter()
            .find(|o| o.value == val)
            .cloned()
    }

    fn selected_audio_for_video_option(&self, cx: &App) -> Option<AudioFormatOption> {
        let val = self
            .audio_for_video_select
            .read(cx)
            .selected_value()?
            .clone();
        self.format_selection
            .audio_for_video_options
            .iter()
            .find(|o| o.value == val)
            .cloned()
    }

    fn selected_audio_option(&self, cx: &App) -> Option<AudioFormatOption> {
        let val = self.audio_select.read(cx).selected_value()?.clone();
        self.format_selection
            .audio_options
            .iter()
            .find(|o| o.value == val)
            .cloned()
    }

    fn top_bar_hover(
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (f32, impl Fn(&bool, &mut Window, &mut App) + use<>) {
        let id = ElementId::NamedChild(ElementId::from(id).into(), "hover".into());
        let hovered = window.use_keyed_state(id.clone(), cx, |_, _| false);
        let progress = transition(
            id,
            if *hovered.read(cx) { 1. } else { 0. },
            Transition::new(Duration::from_millis(200)).easing(Easing::Ease),
            window,
            cx,
        );
        let view = cx.entity().downgrade();
        let on_hover = move |is_hovered: &bool, _: &mut Window, cx: &mut App| {
            hovered.update(cx, |hovered, _| *hovered = *is_hovered);
            let _ = view.update(cx, |_, cx| cx.notify());
        };
        (progress, on_hover)
    }

    fn render_top_bar(
        &self,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex_dir(cx)
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap_3()
            .child(self.render_mode_switch(palette, window, cx))
            .child(self.render_auto_paste_toggle(palette, window, cx))
            .child(self.render_download_dir_button(palette, cx))
    }

    fn render_mode_switch(
        &self,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let fg = hsla(palette.text);
        let (single_label, multi_label) = {
            let tr = &self.state.read(cx).translations;
            (
                tr_or(tr, "singleMode", "Single"),
                tr_or(tr, "multipleMode", "Multiple"),
            )
        };
        let (single_hover, on_single_hover) = Self::top_bar_hover("mode-single-btn", window, cx);
        let (multi_hover, on_multi_hover) = Self::top_bar_hover("mode-multi-btn", window, cx);
        let glass = glass_style(cx);
        let muted = if glass { 0.92 } else { 0.68 };
        let hover_fg = |progress| fg.opacity(muted + (1. - muted) * progress);
        let toggle = ModeToggle::new(
            "home-mode-highlight",
            self.mode == HomeMode::Multiple,
            window,
            cx,
        );
        let multiple_progress = toggle.progress;
        let mode_buttons = [
            mode_pill(
                "mode-single-btn",
                single_label,
                hover_fg(single_hover.max(1. - multiple_progress)),
            )
            .on_hover(on_single_hover)
            .on_click(cx.listener(|this, _, _, cx| {
                this.mode = HomeMode::Single;
                this.mode_anim_epoch = this.mode_anim_epoch.wrapping_add(1);
                this.error_message = None;
                cx.notify();
            })),
            mode_pill(
                "mode-multi-btn",
                multi_label,
                hover_fg(multi_hover.max(multiple_progress)),
            )
            .on_hover(on_multi_hover)
            .on_click(cx.listener(|this, _, _, cx| {
                this.mode = HomeMode::Multiple;
                this.mode_anim_epoch = this.mode_anim_epoch.wrapping_add(1);
                this.loaded_meta = None;
                this.preview_cookie_args = Default::default();
                if let Some(grant) = this.preview_embedded.take() { grant.revoke(); }
                this.error_message = None;
                cx.notify();
            })),
        ];

        toggle.render(
            mode_buttons,
            hsla(palette.box_main).alpha(if glass { 0.42 } else { 1.0 }),
            if glass {
                hsla(palette.box_separation).alpha(0.30)
            } else {
                hsla(palette.box_toggle)
            },
            hsla(palette.box_toggle_on).alpha(if glass { 0.82 } else { 1.0 }),
        )
    }

    fn render_auto_paste_toggle(
        &self,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let auto_on = self.state.read(cx).config.auto_download_on_paste;
        let auto_label = tr_or(&self.state.read(cx).translations, "auto", "Auto");
        let (auto_hover, on_auto_hover) = Self::top_bar_hover("auto-mode-btn", window, cx);
        let fg = hsla(palette.text);
        let material = palette.uses_material_layout();
        let blue = if material {
            cx.theme().ring
        } else {
            hsla(palette.blue_btn)
        };
        let box_main = hsla(palette.box_main);
        let box_toggle = hsla(palette.box_toggle);
        let glass = glass_style(cx);

        div()
            .id("auto-mode-btn")
            .test_support()
            .cursor_pointer()
            .px(px(14.))
            .py(px(7.))
            .rounded(if material { cx.theme().radius } else { px(10.) })
            .border_1()
            .border_color(if auto_on {
                blue
            } else if glass {
                hsla(palette.box_separation).opacity(0.30 + 0.25 * auto_hover)
            } else {
                box_toggle.blend(blue.opacity(auto_hover))
            })
            .bg(if auto_on {
                blue.opacity(0.18)
            } else {
                box_main.alpha(if glass { 0.5 } else { 1.0 })
            })
            .text_size(px(13.))
            .font_semibold()
            .text_color(if auto_on {
                blue
            } else if glass {
                fg
            } else {
                fg.opacity(0.68 + 0.32 * auto_hover)
            })
            .on_hover(on_auto_hover)
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.update(cx, |st, _| {
                    st.config.auto_download_on_paste = !st.config.auto_download_on_paste;
                    st.save();
                });
                cx.notify();
            }))
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(Icon::new(AppIcon::Bolt).size(px(13.)))
                    .child(auto_label),
            )
    }

    fn render_download_dir_button(
        &self,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let dir_label = truncate_middle(&self.state.read(cx).download_dir().to_string_lossy(), 34);
        let fg = hsla(palette.text);
        let material = palette.uses_material_layout();
        let blue = if material {
            cx.theme().ring
        } else {
            hsla(palette.blue_btn)
        };
        let border = hsla(palette.box_separation);

        div()
            .id("home-path-picker")
            .cursor_pointer()
            .px(px(16.))
            .py(px(7.))
            .rounded(if material { cx.theme().radius } else { px(20.) })
            .border_1()
            .border_color(border)
            .bg(hsla(palette.box_main))
            .when(glass_style(cx), |button| {
                button
                    .bg(cx.theme().secondary)
                    .border_color(border.opacity(0.30))
            })
            .hover(|s| s.border_color(blue))
            .on_click(cx.listener(|this, _, _, cx| {
                this.pick_download_folder(cx);
            }))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(13.))
                    .text_color(fg)
                    .child(Icon::new(AppIcon::Folder).size(px(16.)))
                    .child(dir_label),
            )
    }

    fn render_paste_button(
        &self,
        label: String,
        material: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let disabled = self.is_fetching;
        let on_hover = cx.listener(|this, hovered, _, cx| {
            this.paste_hovered = *hovered;
            cx.notify();
        });
        let on_mouse_down = cx.listener(|this, _, _, cx| {
            this.paste_mouse_down = true;
            cx.notify();
        });
        let on_mouse_up = cx.listener(|this, _: &gpui_kit::MouseUpEvent, _, cx| {
            if this.paste_mouse_down {
                this.paste_mouse_down = false;
                cx.notify();
            }
        });
        let on_click = cx.listener(
            |this, event: &gpui_kit::ClickEvent, window, cx| {
                if event.is_keyboard() {
                    this.paste_from_keyboard(window, cx);
                } else {
                    this.paste_and_fetch(window, cx);
                }
            },
        );
        paste_button::render_paste_button(
            "paste-url-hero",
            "paste-url-face",
            "paste-url-motion",
            label,
            paste_button::PasteButtonStyle {
                material,
                disabled,
                hovered: self.paste_hovered && !disabled,
                pressed: self.paste_mouse_down || self.paste_key_until.is_some(),
            },
            window,
            cx,
            on_hover,
            on_mouse_down,
            on_mouse_up,
            on_click,
        )
    }

    fn render_input_area(
        &self,
        palette: &ThemePalette,
        preset_progress: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let paste_button = (self.mode == HomeMode::Single).then(|| {
            let tr = &self.state.read(cx).translations;
            let label = tr_or(tr, "pasteText", "Click to paste video link from clipboard");
            self.render_paste_button(label, palette.uses_material_layout(), window, cx)
        });
        let show_preset_bar =
            self.mode == HomeMode::Multiple || self.state.read(cx).config.auto_download_on_paste;

        v_flex()
            .w_full()
            .gap_3()
            .when_some(paste_button, |col, button| {
                col.child(h_flex().w_full().justify_center().mb(px(15.)).child(button))
            })
            .when(self.mode == HomeMode::Multiple, |col| {
                col.child(self.render_batch_input_card(palette, cx))
            })
            .when(
                show_preset_bar
                    || preset_progress > 0.
                    || self.preset_bar_height.get() == px(0.),
                |col| col.child(self.render_preset_bar_slot(palette, preset_progress, window, cx)),
            )
            .when(self.is_fetching, |col| {
                col.child(self.render_fetching_notice(palette, cx))
            })
            .when(self.error_message.is_some(), |col| {
                col.child(self.render_error_banner(palette, cx))
            })
            .with_animation(
                ElementId::NamedInteger("home-input-mode".into(), self.mode_anim_epoch),
                Animation::new(Duration::from_millis(220)).with_easing(|t| 1.0 - (1.0 - t).powi(3)),
                |el, progress| el.opacity(0.2 + 0.8 * progress),
            )
    }

    fn render_batch_input_card(&self, palette: &ThemePalette, cx: &mut Context<Self>) -> Div {
        let tr = &self.state.read(cx).translations;
        let border = hsla(palette.box_separation);
        let green = hsla(palette.green_btn);
        let green_bottom = hsla(palette.green_btn_bottom);

        let paste = Button::new("paste-batch-btn")
            .cursor_pointer()
            .outline()
            .icon(IconName::Copy)
            .label(tr_or(tr, "pasteClipboard", "Paste Clipboard"))
            .when(self.is_batch_running, |control| {
                control.disabled(true).cursor_default()
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.paste_into_batch(window, cx);
            }));
        let download_or_stop = if self.is_batch_running {
            Button::new("stop-batch-btn")
                .cursor_pointer()
                .danger()
                .label(tr_or(tr, "stop", "Stop"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.stop_batch_downloads(cx);
                }))
        } else {
            Button::new("start-batch-btn")
                .cursor_pointer()
                .when(palette.backdrop.is_enabled(), |button| button.primary())
                .when(!palette.backdrop.is_enabled(), |button| {
                    button
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(green)
                                .foreground(gpui_kit::white())
                                .hover(green.opacity(0.9))
                                .active(green_bottom),
                        )
                        .bg(green)
                })
                .icon(IconName::ArrowDown)
                .label(tr_or(tr, "download", "Download"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.start_batch_downloads(window, cx);
                }))
        };
        let actions = h_flex()
            .w_full()
            .items_center()
            .justify_end()
            .gap_2()
            .child(paste)
            .child(download_or_stop);

        v_flex()
            .w_full()
            .p_4()
            .gap_3()
            .rounded(px(16.))
            .border_1()
            .border_color(border)
            .bg(hsla(palette.box_main))
            .child(Textarea::new(&self.batch_input).h(px(110.)))
            .child(actions)
    }

    fn render_fetching_notice(&self, palette: &ThemePalette, cx: &App) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);

        h_flex()
            .id("home-fetching-notice")
            .test_support()
            .w_full()
            .justify_center()
            .child(
            h_flex()
                .gap_3()
                .px_6()
                .min_h(px(52.))
                .rounded_full()
                .border_1()
                .border_color(border)
                .bg(hsla(palette.box_main))
                .text_base()
                .font_semibold()
                .text_color(fg.opacity(0.85))
                .child(loading_spinner(palette))
                .child(
                    if self.state.read(cx).ytdlp_update.is_running() {
                        tr_or(tr, "waitingForYtdlpUpdate", "Waiting for yt-dlp update…")
                    } else {
                        tr_or(tr, "processing", "Processing")
                    },
                ),
        )
    }

    fn render_error_banner(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let copy_label = tr_or(tr, "copy", "Copy");
        let copied_msg = tr_or(tr, "copiedText", "Copied!");
        let red = hsla(palette.red_btn);
        let fg = hsla(palette.text);
        let error = self.error_message.clone().unwrap_or_default();
        let first_line = error.lines().next().unwrap_or(&error).to_string();
        let error_to_copy = error.clone();

        let copy_error = Button::new("copy-home-error")
            .cursor_pointer()
            .ghost()
            .with_size(Size::XSmall)
            .icon(Icon::new(IconName::Copy).size(px(12.)))
            .label(copy_label)
            .on_click(cx.listener(move |_, _, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(error_to_copy.clone()));
                window.push_notification(
                    Notification::success(copied_msg.clone()).placement(Anchor::BottomLeft),
                    cx,
                );
            }));

        let details_toggle = Button::new("toggle-err-details")
            .cursor_pointer()
            .ghost()
            .with_size(Size::XSmall)
            .child(
                h_flex_dir(cx)
                    .items_center()
                    .gap_1()
                    .child("Error Details")
                    .child(
                        Icon::new(if self.show_error_details {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronLeft
                        })
                        .size(px(12.)),
                    ),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_error_details = !this.show_error_details;
                cx.notify();
            }));

        let summary = h_flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .text_sm()
                    .text_color(red)
                    .child(first_line),
            )
            .child(copy_error)
            .child(details_toggle);

        let details = Collapsible::new()
            .motion_id("home-err-details-panel")
            .open(self.show_error_details)
            .w_full()
            .content(
                div()
                    .min_w_0()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(fg.opacity(0.75))
                    .child(error),
            );

        v_flex()
            .id("home-error-banner")
            .test_support()
            .w_full()
            .p_3()
            .gap_2()
            .rounded(px(12.))
            .border_1()
            .border_color(red)
            .bg(hsla(palette.box_main))
            .child(summary)
            .child(details)
    }

    fn preset_bar_shown(&self, cx: &App) -> bool {
        self.mode == HomeMode::Multiple || self.state.read(cx).config.auto_download_on_paste
    }

    /// Animated 0..1 visibility of the preset bar, sampled once per frame
    /// and shared by the bar slot and the downloads compensation below.
    /// The transition channel is keyed by mode-switch epoch + mode, so a
    /// Single/Multiple switch starts a fresh channel that adopts the
    /// target immediately: the bar snaps with the mode change (gone at
    /// once in Single with Auto off) instead of lingering through a
    /// collapse. Toggling Auto within a mode keeps the channel and
    /// animates smoothly.
    fn preset_bar_progress(&self, window: &mut Window, cx: &mut App) -> f32 {
        let channel = self
            .mode_anim_epoch
            .wrapping_mul(2)
            .wrapping_add(u64::from(self.mode == HomeMode::Multiple));
        transition(
            ElementId::NamedInteger("home-preset-bar".into(), channel),
            if self.preset_bar_shown(cx) { 1. } else { 0. },
            Transition::new(PRESET_BAR_TRANSITION).easing(Easing::EaseInOut),
            window,
            cx,
        )
    }

    /// The Video/Audio preset bar, expanding/collapsing in flow with
    /// progress (its measured natural height times progress, clipped).
    /// Everything after it (fetching notice, error banner) keeps its
    /// original position: right below the paste button when hidden,
    /// below the bar when shown. The negative top margin cancels the
    /// input column's gap before the bar so a fully collapsed bar adds
    /// no height at all. The empty downloads state is separately
    /// compensated by the same animated height (see render_downloads)
    /// when there is room to keep it centered.
    fn render_preset_bar_slot(
        &self,
        palette: &ThemePalette,
        progress: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let height = self.preset_bar_height.clone();
        let measured = height.get();
        // Before the first measure (measured == 0) the slot sizes to the
        // bar's natural height below; it is replaced by the animated
        // height from the next frame on.
        div()
            .id("home-preset-bar-slot")
            .test_support()
            .w_full()
            .overflow_hidden()
            .mt(-(window.rem_size() * 0.75))
            .opacity(progress)
            .child(
                div()
                    .when(measured > px(0.), |slot| slot.h(progress * measured))
                    .on_children_prepainted(move |bounds, window, _| {
                        if let Some(child) = bounds.first()
                            && height.get() != child.size.height
                        {
                            height.set(child.size.height);
                            window.request_animation_frame();
                        }
                    })
                    .child(self.render_preset_bar(palette, window, cx)),
            )
    }

    fn render_preset_bar(
        &self,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let toggle = ModeToggle::new("preset-mode-highlight", !self.preset_is_video, window, cx);
        let tr = &self.state.read(cx).translations;
        let box_main = hsla(palette.box_main);
        let box_toggle = hsla(palette.box_toggle);
        let box_toggle_on = hsla(palette.box_toggle_on);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);

        let video = tr_or(tr, "video", "Video");
        let audio = tr_or(tr, "audio", "Audio");
        let buttons = [
            ("preset-video-btn", video, true, 1. - toggle.progress),
            ("preset-audio-btn", audio, false, toggle.progress),
        ]
        .map(|(id, label, is_video, progress)| {
            mode_pill(id, label, fg.opacity(0.68 + 0.32 * progress)).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.set_preset_kind(is_video, window, cx);
                },
            ))
        });
        let preset_fields = h_flex()
            .items_center()
            .gap_3()
            .when(self.preset_is_video, |row| {
                row.child(preset_field(
                    tr_or(tr, "quality", "Quality:"),
                    muted,
                    px(135.),
                    &self.preset_quality_select,
                    cx,
                ))
            })
            .child(preset_field(
                tr_or(tr, "format", "Format:"),
                muted,
                px(110.),
                &self.preset_format_select,
                cx,
            ));

        h_flex()
            .id("home-preset-bar")
            .test_support()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_2p5()
            .rounded(px(12.))
            .border_1()
            .border_color(border)
            .bg(box_main)
            .child(toggle.render(buttons, box_toggle, box_toggle, box_toggle_on))
            .child(preset_fields)
    }

    fn close_media_panel(&mut self, cx: &mut Context<Self>) {
        if self.meta_closing {
            return;
        }
        if let Some(grant) = &self.preview_embedded { grant.revoke(); }
        self.meta_closing = true;
        self.meta_anim_epoch = self.meta_anim_epoch.wrapping_add(1);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let _ = this.update(cx, |view, cx| {
                if !view.meta_closing { return; }
                view.preview_embedded = None;
                view.loaded_meta = None;
                view.preview_cookie_args = Default::default();
                view.meta_closing = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn media_tab_transition(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Pixels, f32)> {
        self.media_tab_motion.and_then(|(started_at, from_height)| {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(started_at);
            if cx.reduce_motion() || elapsed >= MEDIA_TAB_TRANSITION {
                return None;
            }
            window.request_animation_frame();
            let elapsed_fraction = elapsed.as_secs_f32() / MEDIA_TAB_TRANSITION.as_secs_f32();
            let progress = Easing::EaseInOut.sample(elapsed_fraction);
            let (_, target_height) = self.media_content_heights.get();
            Some((
                from_height + (target_height - from_height) * progress,
                progress,
            ))
        })
    }

    fn render_video_panel(
        &self,
        meta: &VideoMetadata,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_video = self.active_tab == MediaTab::Video;
        let audio_progress = transition(
            "home-media-tab",
            if is_video { 0. } else { 1. },
            Transition::new(MEDIA_TAB_TRANSITION).easing(Easing::EaseInOut),
            window,
            cx,
        );
        let motion = self.media_tab_transition(window, cx);
        let border = hsla(palette.box_separation);
        let meta_closing = self.meta_closing;

        let content = v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_4()
            .when(is_video, |panel| {
                panel.child(self.render_video_format_section(palette, cx))
            })
            .when(!is_video, |panel| {
                panel.child(self.render_audio_format_section(palette, cx))
            })
            .child(self.render_media_tab_actions(meta, palette, cx))
            .when(!is_video, |panel| {
                panel.child(self.render_extract_audio_section(palette, cx))
            });

        let heights = self.media_content_heights.clone();
        let animated_content = v_flex()
            .w_full()
            .when_some(motion, |el, (height, _)| el.h(height).overflow_hidden())
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(content) = bounds.first() {
                    let natural = content.size.height;
                    heights.set((motion.map_or(natural, |(height, _)| height), natural));
                }
            })
            .child(content.when_some(motion, |el, (_, progress)| el.opacity(0.3 + 0.7 * progress)));

        v_flex()
            .id("home-media-panel")
            .test_support()
            .relative()
            .w_full()
            .max_w(px(1150.))
            .mx_auto()
            .px_6()
            .pt(px(34.))
            .pb_7()
            .gap_4()
            .rounded(px(15.))
            .border_1()
            .border_color(border)
            .bg(hsla(palette.box_main))
            .shadow_md()
            .when(frosted_surface_style(cx), |panel| {
                panel
                    .bg(cx.theme().secondary)
                    .border_color(cx.theme().foreground.opacity(0.12))
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(4.), gpui_kit::black().opacity(0.14))
                            .blur_radius(px(16.)),
                    ])
            })
            .child(self.render_media_panel_close(palette, cx))
            .child(self.render_media_tab_cards(audio_progress, palette, cx))
            .child(self.render_media_title_input(palette, cx))
            .child(animated_content)
            .with_animation(
                ElementId::NamedInteger("home-video-panel".into(), self.meta_anim_epoch),
                Animation::new(Duration::from_millis(220)).with_easing(|t| 1.0 - (1.0 - t).powi(3)),
                move |el, delta| {
                    let progress = if meta_closing { 1.0 - delta } else { delta };
                    el.opacity(0.2 + 0.8 * progress)
                        .mt(px(8. * (1.0 - progress)))
                },
            )
    }

    fn render_media_panel_close(
        &self,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;

        div().absolute().top_3().right_2p5().child(
            Button::new("close-info-panel")
                .when(!self.meta_closing, |button| button.cursor_pointer())
                .ghost()
                .rounded_full()
                .bg(hsla(palette.box_toggle))
                .when(frosted_surface_style(cx), |button| {
                    button.bg(hsla(palette.box_toggle).alpha(0.46))
                })
                .with_size(Size::XSmall)
                .icon(IconName::Close)
                .accessibility_label(tr_or(tr, "close", "Close"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_media_panel(cx);
                })),
        )
    }

    fn render_media_tab_cards(
        &self,
        audio_progress: f32,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let glass = frosted_surface_style(cx);
        let box_toggle = hsla(palette.box_toggle).alpha(if glass { 0.36 } else { 1.0 });
        let box_toggle_on = hsla(palette.box_toggle_on).alpha(if glass { 0.66 } else { 1.0 });
        let border = hsla(palette.box_separation).alpha(if glass { 0.32 } else { 1.0 });
        let fg = hsla(palette.text);

        h_flex_dir(cx)
            .w_full()
            .px_2()
            .gap_1p5()
            .child(media_toggle_card(
                "video-toggle-card",
                tr_or(tr, "video", "Video"),
                AppIcon::Video,
                1. - audio_progress,
                box_toggle,
                box_toggle_on,
                border,
                fg,
                cx.listener(|this, _, _, cx| {
                    this.set_active_tab(MediaTab::Video, cx);
                }),
            ))
            .child(media_toggle_card(
                "audio-toggle-card",
                tr_or(tr, "audio", "Audio"),
                AppIcon::Music,
                audio_progress,
                box_toggle,
                box_toggle_on,
                border,
                fg,
                cx.listener(|this, _, _, cx| {
                    this.set_active_tab(MediaTab::Audio, cx);
                }),
            ))
    }

    fn render_media_title_input(&self, palette: &ThemePalette, cx: &App) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let fg = hsla(palette.text);

        h_flex_dir(cx)
            .w_full()
            .max_w(px(590.))
            .mx_auto()
            .mt_0p5()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_lg()
                    .font_bold()
                    .text_color(fg)
                    .child(format!("{} :", tr_or(tr, "title", "Title"))),
            )
            .child(
                div().flex_1().min_w_0().h(px(40.)).child(
                    Input::new(&self.title_input)
                        .min_h_full()
                        .rounded(px(8.))
                        .bg(hsla(palette.select))
                        .when(frosted_surface_style(cx), |input| {
                            input
                                .bg(hsla(palette.select).alpha(0.50))
                                .border_color(palette.surface_border())
                        })
                        .font_family("Ubuntu")
                        .text_base()
                        .text_center(),
                ),
            )
    }

    fn render_video_format_section(&self, palette: &ThemePalette, cx: &App) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let border = hsla(palette.box_separation);
        let select_width = if self.state.read(cx).config.show_more_formats {
            540.
        } else {
            450.
        };

        v_flex()
            .w_full()
            .max_w(px(680.))
            .mx_auto()
            .mt_2()
            .items_center()
            .gap_3()
            .child(
                div()
                    .text_2xl()
                    .font_bold()
                    .child(tr_or(tr, "video", "Video")),
            )
            .child(media_format_row(
                tr_or(tr, "selectFormat", "Select Format"),
                px(select_width),
                Select::new(&self.video_select)
                    .menu_max_h(px(300.))
                    .cursor_pointer()
                    .text_base()
                    .placeholder("No video formats"),
                palette,
                cx,
            ))
            .child(div().w_full().h(px(1.)).my_2().bg(if frosted_surface_style(cx) {
                border.opacity(0.36)
            } else {
                border
            }))
            .child(
                div()
                    .text_2xl()
                    .font_bold()
                    .child(tr_or(tr, "audio", "Audio")),
            )
            .child(media_format_row(
                tr_or(tr, "selectAudioFormat", "Select Audio Format"),
                px(450.),
                Select::new(&self.audio_for_video_select)
                    .menu_max_h(px(300.))
                    .cursor_pointer()
                    .text_base()
                    .placeholder("No audio tracks"),
                palette,
                cx,
            ))
    }

    fn render_audio_format_section(&self, palette: &ThemePalette, cx: &App) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;

        div().mt_2().child(media_format_row(
            tr_or(tr, "selectFormat", "Select Format"),
            px(450.),
            Select::new(&self.audio_select)
                .menu_max_h(px(300.))
                .cursor_pointer()
                .text_base()
                .placeholder("No audio formats"),
            palette,
            cx,
        ))
    }

    fn render_media_tab_actions(
        &self,
        meta: &VideoMetadata,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let is_video = self.active_tab == MediaTab::Video;
        let has_formats = if is_video {
            !self.format_selection.video_options.is_empty()
        } else {
            !self.format_selection.audio_options.is_empty()
        };
        let (download_id, options_id) = if is_video {
            ("video-download-btn", "more-opts-video-btn")
        } else {
            ("audio-download-btn", "more-opts-audio-btn")
        };
        let green = hsla(palette.green_btn);
        let green_hover = hsla(palette.green_btn_bottom);

        let actions = h_flex_dir(cx)
            .w_full()
            .justify_center()
            .gap_2()
            .pt_5()
            .child(self.render_primary_download_button(
                download_id,
                has_formats,
                green,
                green_hover,
                cx,
            ))
            .child(self.render_more_options_button(options_id, cx));
        let advanced_options = v_flex()
            .w_full()
            .pt_4()
            .child(self.render_advanced_panel(meta, palette, cx));

        v_flex().w_full().child(actions).child(
            Collapsible::new()
                .motion_id("home-adv-panel")
                .open(self.advanced_open)
                .w_full()
                .content(advanced_options),
        )
    }

    fn render_primary_download_button(
        &self,
        id: &'static str,
        has_formats: bool,
        green: Hsla,
        green_hover: Hsla,
        cx: &Context<Self>,
    ) -> Button {
        let tr = &self.state.read(cx).translations;

        media_action_button(id, green, green_hover, cx)
            .when(!has_formats, |button| {
                button
                    .disabled(true)
                    .cursor_default()
                    .bg(if frosted_surface_style(cx) {
                        cx.theme().secondary.opacity(0.45)
                    } else {
                        green.opacity(0.2)
                    })
            })
            .accessibility_label(tr_or(tr, "download", "Download"))
            .child(
                h_flex_dir(cx)
                    .gap_1p5()
                    .text_lg()
                    .child(Icon::new(gpui_kit::assets::IconName::Download).size(px(20.)))
                    .child(tr_or(tr, "download", "Download")),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.enqueue_primary_download(false, cx);
            }))
    }

    fn render_more_options_button(&self, id: &'static str, cx: &Context<Self>) -> Button {
        let tr = &self.state.read(cx).translations;
        let theme = cx.theme();

        let bg = if self.advanced_open {
            theme.secondary_active
        } else {
            theme.secondary
        };
        Button::new(id)
            .cursor_pointer()
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(bg)
                    .foreground(theme.secondary_foreground)
                    .hover(bg.blend(theme.secondary_hover.opacity(0.45)))
                    .active(bg.blend(theme.secondary_active.opacity(0.55))),
            )
            .border_1()
            .border_color(theme.border)
            .bg(bg)
            .h(px(50.))
            .px_4()
            .rounded(px(10.))
            .font_family(if frosted_surface_style(cx) {
                theme.font_family.clone()
            } else {
                "Ubuntu".into()
            })
            .aria_expanded(self.advanced_open)
            .accessibility_label(tr_or(tr, "moreOptions", "More options"))
            .child(
                h_flex_dir(cx)
                    .gap_1p5()
                    .text_lg()
                    .child(tr_or(tr, "moreOptions", "More options"))
                    .child(
                        Icon::new(if self.advanced_open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronLeft
                        })
                        .size(px(20.)),
                    ),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.advanced_open = !this.advanced_open;
                cx.notify();
            }))
    }

    fn render_extract_audio_section(
        &self,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let blue = hsla(palette.blue_btn);
        let blue_hover = hsla(palette.blue_btn_bottom);

        v_flex()
            .w_full()
            .items_center()
            .gap_2()
            .pt_2()
            .child(div().mb_1().text_2xl().font_bold().child(tr_or(
                tr,
                "extractAudio",
                "Extract Audio",
            )))
            .child(media_format_row(
                tr_or(tr, "selectFormat", "Select Format"),
                px(180.),
                Select::new(&self.extract_format_select)
                    .cursor_pointer()
                    .font_family("JetBrains Mono")
                    .text_lg(),
                palette,
                cx,
            ))
            .child(media_format_row(
                tr_or(tr, "selectQuality", "Select Quality"),
                px(180.),
                Select::new(&self.extract_quality_select)
                    .cursor_pointer()
                    .font_family("JetBrains Mono")
                    .text_lg(),
                palette,
                cx,
            ))
            .child(
                media_action_button("extract-audio-btn", blue, blue_hover, cx)
                    .mt_7()
                    .w(px(150.))
                    .accessibility_label(tr_or(tr, "extract", "Extract"))
                    .child(
                        div()
                            .text_lg()
                            .font_bold()
                            .child(tr_or(tr, "extract", "Extract")),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.enqueue_primary_download(true, cx);
                    })),
            )
    }

    fn render_advanced_panel(
        &self,
        meta: &VideoMetadata,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .id("home-more-options")
            .test_support()
            .w_full()
            .px(px(22.))
            .py_5()
            .gap_4()
            .rounded(px(16.))
            .border_1()
            .border_color(palette.surface_border())
            .bg(palette.surface_color(palette.item_bg))
            .shadow_sm()
            .when(!meta.chapters.is_empty(), |panel| {
                panel.child(self.render_chapters_card(meta, palette, cx))
            })
            .child(self.render_time_range_card(meta, palette, cx))
            .child(self.render_subtitles_card(palette, cx))
            .child(self.render_finish_options(palette, cx))
            .when(self.active_tab == MediaTab::Video, |panel| {
                panel.child(self.render_output_format_card(palette, cx))
            })
            .when(!self.preview_origin.is_browser(), |panel| {
                panel.child(self.render_custom_args_card(palette, cx))
            })
    }

    fn render_chapters_card(
        &self,
        meta: &VideoMetadata,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let fg = hsla(palette.text);
        let blue = hsla(palette.blue_btn);
        let chapters_count = meta.chapters.len();
        let selected_count = self.selected_chapters.len();

        let selection_buttons = h_flex()
            .items_center()
            .gap_2()
            .child(
                Button::new("ch-select-all")
                    .cursor_pointer()
                    .ghost()
                    .with_size(Size::XSmall)
                    .label(tr_or(tr, "selectAll", "Select All"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_chapters = (0..chapters_count).collect();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("ch-deselect-all")
                    .cursor_pointer()
                    .ghost()
                    .with_size(Size::XSmall)
                    .label(tr_or(tr, "deselectAll", "Deselect All"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected_chapters.clear();
                        cx.notify();
                    })),
            );

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(card_title(tr_or(tr, "chapters", "Chapters"), fg))
                    .child(count_badge(chapters_count, blue.opacity(0.2), blue)),
            )
            .child(selection_buttons);

        let download_selected = h_flex().justify_end().child(
            Button::new("download-chapters-btn")
                .cursor_pointer()
                .primary()
                .with_size(Size::Small)
                .when(selected_count == 0, |control| {
                    control.disabled(true).cursor_default()
                })
                .label(format!(
                    "{} ({selected_count})",
                    tr_or(tr, "downloadSelectedChapters", "Download Selected Chapters")
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.download_selected_chapters(cx);
                })),
        );

        advanced_card(palette)
            .child(header)
            .child(self.render_chapter_list(meta, palette, cx))
            .child(download_selected)
    }

    fn render_chapter_list(
        &self,
        meta: &VideoMetadata,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let muted = hsla(palette.text).opacity(0.68);
        let blue = hsla(palette.blue_btn);

        v_flex()
            .w_full()
            .max_h(px(180.))
            .gap_1()
            .smooth_y_scrollbar()
            .children(meta.chapters.iter().enumerate().map(|(index, chapter)| {
                let checked = self.selected_chapters.contains(&index);
                let title = chapter
                    .title
                    .as_deref()
                    .filter(|title| !title.trim().is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("Chapter {}", index + 1));
                let start = format_time(Some(chapter.start_time.unwrap_or(0.0)));
                let end = format_time(chapter.end_time.or(meta.duration).or(Some(0.0)));

                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(px(8.))
                    .bg(if checked {
                        blue.opacity(0.14)
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .child(
                        Checkbox::new(("ch-cb", index))
                            .cursor_pointer()
                            .checked(checked)
                            .label(title)
                            .on_click(cx.listener(move |this, val: &bool, _, cx| {
                                if *val {
                                    this.selected_chapters.insert(index);
                                } else {
                                    this.selected_chapters.remove(&index);
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{start} - {end}")),
                    )
            }))
    }

    fn render_time_range_card(
        &self,
        meta: &VideoMetadata,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let fg = hsla(palette.text);
        let has_duration = meta.duration.is_some_and(|duration| duration >= 1.0);

        advanced_card(palette)
            .child(card_title(
                tr_or(tr, "downloadTimeRange", "Download particular time-range"),
                fg,
            ))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(90.)).child(Input::new(&self.start_time_input)))
                    .child(
                        div().flex_1().child(
                            Slider::new(&self.range_slider)
                                .disabled(!has_duration)
                                .when(has_duration, |slider| slider.cursor_pointer()),
                        ),
                    )
                    .child(div().w(px(90.)).child(Input::new(&self.end_time_input))),
            )
    }

    fn render_subtitles_card(
        &self,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let fg = hsla(palette.text);
        let blue = hsla(palette.blue_btn);
        let has_subs = !self.subtitle_options.is_empty();

        let download_alongside = Switch::new("sub-alongside-switch")
            .cursor_pointer()
            .checked(self.download_subs_alongside)
            .when(!has_subs, |control| control.disabled(true).cursor_default())
            .label(tr_or(
                tr,
                "downloadSubtitlesAvailable",
                "Download with video",
            ))
            .on_click(cx.listener(|this, val: &bool, _, cx| {
                this.download_subs_alongside = *val;
                cx.notify();
            }));

        let download_subtitles = Button::new("download-subs-btn")
            .cursor_pointer()
            .outline()
            .with_size(Size::Small)
            .when(!has_subs, |control| control.disabled(true).cursor_default())
            .label(tr_or(tr, "download", "Download"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.download_subtitles_only(cx);
            }));

        let title = h_flex()
            .items_center()
            .gap_2()
            .child(card_title(tr_or(tr, "subtitles", "Subtitles"), fg))
            .when(self.subtitles_badge > 0, |row| {
                row.child(count_badge(self.subtitles_badge, blue.opacity(0.2), blue))
            });
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(title)
            .child(download_alongside);
        let language = home_select(&self.sub_lang_select, cx)
            .cursor_pointer()
            .when(!has_subs, |control| control.disabled(true).cursor_default())
            .placeholder("No subtitles available");
        let format = home_select(&self.sub_format_select, cx).cursor_pointer();
        let subtitle_controls = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(div().flex_1().child(language))
            .child(div().w(px(130.)).child(format))
            .child(download_subtitles);

        advanced_card(palette)
            .child(header)
            .child(subtitle_controls)
    }

    fn render_finish_options(
        &self,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let border = palette.surface_border();
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);

        let finish_card = || {
            h_flex()
                .flex_1()
                .min_w(px(240.))
                .min_h(px(60.))
                .px_5()
                .py_4()
                .items_center()
                .justify_between()
                .rounded(px(12.))
                .border_1()
                .border_color(border)
                .bg(palette.surface_color(palette.box_main))
        };
        let close_on_finish = finish_card()
            .child(card_title_small(
                tr_or(tr, "closeAppOnFinish", "Close app when download finishes"),
                fg,
            ))
            .child(
                Switch::new("quit-on-finish-switch")
                    .cursor_pointer()
                    .checked(self.close_on_finish)
                    .on_click(cx.listener(|this, val: &bool, _, cx| {
                        this.close_on_finish = *val;
                        if !*val {
                            this.close_after_success = false;
                        }
                        cx.notify();
                    })),
            );
        let compatible_mode = finish_card()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(card_title_small(
                        tr_or(tr, "compatibleMode", "Compatible mode (H.264 + AAC)"),
                        fg,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child("Re-encode for maximum compatibility"),
                    ),
            )
            .child(
                Switch::new("compat-mode-switch")
                    .cursor_pointer()
                    .checked(self.compatible_mode)
                    .on_click(cx.listener(|this, val: &bool, _, cx| {
                        this.compatible_mode = *val;
                        cx.notify();
                    })),
            );

        h_flex()
            .w_full()
            .flex_wrap()
            .items_stretch()
            .gap_4()
            .child(close_on_finish)
            .child(compatible_mode)
    }

    fn render_output_format_card(
        &self,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let border = palette.surface_border();
        let fg = hsla(palette.text);

        h_flex()
            .w_full()
            .px_5()
            .py_4()
            .items_center()
            .justify_between()
            .gap_3()
            .rounded(px(12.))
            .border_1()
            .border_color(border)
            .bg(palette.surface_color(palette.box_main))
            .child(card_title_small(
                tr_or(tr, "outputFormat", "Output Format"),
                fg,
            ))
            .child(
                div()
                    .w(px(180.))
                    .child(home_select(&self.output_format_select, cx).cursor_pointer()),
            )
    }

    fn render_custom_args_card(
        &self,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let fg = hsla(palette.text);

        advanced_card(palette)
            .id("home-custom-arguments")
            .test_support()
            .child(card_title_small(
                tr_or(tr, "customArgsTxt", "Custom yt-dlp arguments"),
                fg,
            ))
            .child(Textarea::new(&self.custom_args_input))
    }

    fn remove_downloads(
        &mut self,
        matches: impl Fn(&DownloadEntry) -> bool,
        cx: &mut Context<Self>,
    ) {
        let started_at = cx.background_executor().now();
        let ids: HashSet<_> = self
            .downloads
            .iter_mut()
            .filter(|entry| entry.exit_started_at.is_none() && matches(entry))
            .map(|entry| {
                if let Some(grant) = entry.embedded_cookies.take() { grant.revoke(); }
                entry.exit_started_at = Some(started_at);
                entry.id
            })
            .collect();
        if ids.is_empty() {
            return;
        }

        self.queued_ids.retain(|id| !ids.contains(id));
        if cx.reduce_motion() {
            self.downloads.retain(|entry| !ids.contains(&entry.id));
        } else {
            cx.spawn(async move |view, cx| {
                let remaining =
                    DOWNLOAD_EXIT.saturating_sub(cx.background_executor().now() - started_at);
                cx.background_executor().timer(remaining).await;
                let _ = view.update(cx, |this, cx| {
                    this.downloads.retain(|entry| !ids.contains(&entry.id));
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn open_download_details(
        &mut self,
        text: String,
        download_title: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.download_details.is_some() {
            return;
        }
        self.download_details = Some(DownloadDetails {
            text,
            download_title,
            copied: false,
            closing: false,
        });
        self.details_focus.focus(window, cx);
        cx.notify();
    }

    fn close_download_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.download_details else {
            return;
        };
        if cx.reduce_motion() {
            self.download_details = None;
            self.focus_handle.focus(window, cx);
        } else {
            if dialog.closing {
                return;
            }
            dialog.closing = true;
            cx.spawn_in(window, async move |view, cx| {
                cx.background_executor().timer(DETAILS_DIALOG_EXIT).await;
                let _ = view.update_in(cx, |this, window, cx| {
                    this.download_details = None;
                    if this.details_focus.contains_focused(window, cx) {
                        this.focus_handle.focus(window, cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn render_download_details(
        &self,
        dialog: &DownloadDetails,
        palette: &ThemePalette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let progress = SpringAnimation::new(SpringConfig::new(1200., 70., 1.))
            .to(if dialog.closing { 0. } else { 1. })
            .from(0.);
        let tr = &self.state.read(cx).translations;
        let is_error = dialog.download_title.is_some();
        let title = if is_error {
            tr_or(tr, "errorDetails", "Error Details")
        } else {
            "yt-dlp Command".into()
        };
        let code_height = (window.viewport_size().height - px(180.)).clamp(px(36.), px(220.));
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let view = cx.weak_entity();

        let backdrop = DialogBackdrop::new()
            .absolute()
            .inset_0()
            .bg(gpui_kit::black().opacity(0.65))
            .with_spring(
                "details-backdrop-animation",
                progress.clone(),
                |backdrop, opacity| backdrop.opacity(opacity),
            );

        let popup = DialogPopup::new()
            .flex()
            .flex_col()
            .w(gpui_kit::relative(0.9))
            .max_w(px(622.))
            .rounded(px(14.))
            .border_1()
            .border_color(border)
            .bg(hsla(palette.box_main))
            .text_color(fg)
            .shadow_xl()
            .overflow_hidden()
            .child(self.render_download_details_header(title.clone(), is_error, palette, cx))
            .child(self.render_download_details_body(dialog, code_height, palette))
            .child(self.render_download_details_footer(dialog, palette, cx))
            .relative()
            .with_spring("details-popup-animation", progress, |popup, opacity| {
                popup.opacity(opacity).top(px(8. * (1. - opacity)))
            });

        Dialog::new(cx)
            .accessibility_label(title)
            .focus_handle(self.details_focus.clone())
            .on_open_change(move |open, _, window, cx| {
                if !open {
                    let _ = view.update(cx, |this, cx| this.close_download_details(window, cx));
                }
            })
            .backdrop(backdrop)
            .popup(popup)
    }

    fn render_download_details_header(
        &self,
        title: String,
        is_error: bool,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let red = hsla(palette.red_btn);
        let icon = if is_error {
            gpui_kit::assets::IconName::CircleAlert
        } else {
            gpui_kit::assets::IconName::Terminal
        };
        let close = tr_or(tr, "close", "Close");

        h_flex_dir(cx)
            .justify_between()
            .items_center()
            .px(px(18.))
            .py(px(12.))
            .border_b_1()
            .border_color(border)
            .child(
                h_flex_dir(cx)
                    .gap_2()
                    .items_center()
                    .text_size(px(15.))
                    .font_semibold()
                    .child(Icon::new(icon).size(px(18.)).text_color(if is_error {
                        red
                    } else {
                        hsla(palette.blue_btn)
                    }))
                    .when(is_error, |header| header.text_color(red))
                    .child(title),
            )
            .child(
                Button::new("download-details-dismiss")
                    .cursor_pointer()
                    .ghost()
                    .with_size(Size::Small)
                    .icon(IconName::Close)
                    .accessibility_label(close)
                    .text_color(fg.opacity(0.65))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_download_details(window, cx);
                    })),
            )
    }

    fn render_download_details_body(
        &self,
        dialog: &DownloadDetails,
        code_height: Pixels,
        palette: &ThemePalette,
    ) -> impl IntoElement {
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let red = hsla(palette.red_btn);
        let is_error = dialog.download_title.is_some();
        let text = dialog.text.clone();

        v_flex()
            .id("download-details-text")
            .test_support()
            .px(px(18.))
            .py(px(28.))
            .when_some(dialog.download_title.clone(), |body, title| {
                body.gap_2()
                    .child(div().truncate().text_sm().font_semibold().child(title))
            })
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .max_h(code_height)
                    .smooth_y_scrollbar()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .bg(hsla(palette.background))
                    .px(px(14.))
                    .py(px(12.))
                    .font_family("JetBrains Mono")
                    .text_size(px(12.))
                    .line_height(px(19.))
                    .when(is_error, |details| {
                        details.text_color(fg.blend(red.opacity(0.25)))
                    })
                    .when(!is_error, |details| details.text_center())
                    .whitespace_normal()
                    .child(SelectableText::new("download-details-selection", text)),
            )
    }

    fn render_download_details_footer(
        &self,
        dialog: &DownloadDetails,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let border = hsla(palette.box_separation);
        let close = tr_or(tr, "close", "Close");
        let copy = if dialog.copied {
            tr_or(tr, "copiedText", "Copied!")
        } else {
            tr_or(tr, "clickToCopy", "Click to copy")
        };
        let closing = dialog.closing;
        let text = dialog.text.clone();

        h_flex_dir(cx)
            .justify_end()
            .items_center()
            .gap(px(10.))
            .px(px(18.))
            .py(px(12.))
            .border_t_1()
            .border_color(border)
            .child(
                Button::new("download-details-close")
                    .cursor_pointer()
                    .ghost()
                    .h(px(29.))
                    .text_size(px(13.))
                    .px(px(14.))
                    .rounded(px(8.))
                    .bg(border)
                    .label(close)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_download_details(window, cx);
                    })),
            )
            .child(
                Button::new("download-details-copy")
                    .cursor_pointer()
                    .when(closing, |control| control.disabled(true).cursor_default())
                    .primary()
                    .h(px(29.))
                    .text_size(px(13.))
                    .px(px(14.))
                    .rounded(px(8.))
                    .icon(Icon::new(IconName::Copy).size(px(14.)))
                    .label(copy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
                        if let Some(dialog) = &mut this.download_details {
                            dialog.copied = true;
                            cx.notify();
                        }
                    })),
            )
    }

    fn downloads_have_clearable(&self) -> bool {
        self.downloads.iter().any(|entry| !entry.is_active())
    }

    fn render_downloads(
        &self,
        palette: &ThemePalette,
        reveal: Option<usize>,
        preset_progress: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let layout = DownloadListLayout {
            has_clearable: self.downloads_have_clearable(),
            now: cx.background_executor().now(),
            row_gap: window.rem_size() * 0.75,
        };
        if !cx.reduce_motion()
            && self.downloads.iter().any(|entry| {
                entry
                    .exit_started_at
                    .is_some_and(|start| layout.now - start < DOWNLOAD_EXIT)
            })
        {
            window.request_animation_frame();
        }

        let show_empty_state =
            self.downloads.is_empty() && self.loaded_meta.is_none() && !self.is_fetching;
        let preset_compensation = preset_progress * self.preset_bar_height.get();

        v_flex()
            .w_full()
            .flex_1()
            .max_w(px(960.))
            .mx_auto()
            .px_6()
            .when(show_empty_state, |list| {
                // Equal spacers center the hint while the bar animates.
                // The top spacer absorbs the negative margin when space
                // is tight, keeping the hint below the controls.
                list.items_center()
                    .mt(-preset_compensation)
                    .child(div().flex_1().min_h(preset_compensation))
                    .child(self.render_empty_downloads(palette, cx))
                    .child(div().flex_1())
            })
            .when(!self.downloads.is_empty(), |list| {
                let list = if self.downloads.len() > PAGE_ROWS_THRESHOLD {
                    let rows = self.download_page_rows.visible(&self.scroll_handle,
                        self.downloads.iter().enumerate().map(|(index, entry)| {
                            let estimated_height = if entry.height.get() > px(0.) {
                                entry.height.get()
                            } else {
                                px(106.) + window.rem_size() * 2.
                            };
                            (estimated_height + self.download_row_gap(index, layout))
                                * download_row_remaining(entry, layout.now)
                        }));
                    let range = rows.range.clone();
                    list.child(div().flex_shrink_0().h(rows.before()))
                        .children(range.map(|index| {
                            self.render_download_row(&self.downloads[index], index, layout, palette, window, cx)
                        }))
                        .child(div().flex_shrink_0().h(rows.after()))
                        .on_children_prepainted(self.download_page_rows.prepaint(&self.scroll_handle, rows, reveal))
                } else {
                    list.when_some(reveal, |list, index| {
                        list.on_children_prepainted(reveal_child(&self.scroll_handle, index))
                    })
                    .children(self.downloads.iter().enumerate().map(|(index, entry)| {
                        self.render_download_row(entry, index, layout, palette, window, cx)
                    }))
                };
                list.when(layout.has_clearable, |list| {
                    list.child(self.render_clear_downloads(palette, window, cx))
                })
            })
    }

    fn render_empty_downloads(&self, palette: &ThemePalette, cx: &App) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let material = palette.uses_material_layout();
        let glass = glass_style(cx);
        let icon = if material || glass {
            muted
        } else {
            hsla(palette.blue_btn)
        };

        v_flex()
            .id("home-empty-state")
            .test_support()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .gap_3()
            .text_center()
            .opacity(0.45)
            .child(
                div()
                    .text_color(icon)
                    .child(
                        Icon::new(AppIcon::DownloadCloud).size(px(if material { 32. } else { 48. })),
                    ),
            )
            .child(div().text_lg().font_semibold().text_color(fg).child(tr_or(
                tr,
                "noDownloadsYet",
                "No downloads yet",
            )))
            .child(div().text_sm().text_color(muted).child(tr_or(
                tr,
                "noDownloadsHint",
                "Paste a video URL or add multiple links to start downloading.",
            )))
    }

    fn download_row_gap(&self, index: usize, layout: DownloadListLayout) -> Pixels {
        if index + 1 < self.downloads.len() || layout.has_clearable {
            layout.row_gap
        } else {
            px(0.)
        }
    }

    fn render_download_row(
        &self,
        entry: &DownloadEntry,
        index: usize,
        layout: DownloadListLayout,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let gap = self.download_row_gap(index, layout);
        let card = self.render_download_card(entry, palette, window, cx);
        let row = v_flex().w_full().flex_shrink_0();

        match entry.exit_started_at {
            Some(_) => {
                let remaining = download_row_remaining(entry, layout.now);
                row.h(entry.height.get() * remaining)
                    .mb(gap * remaining)
                    .overflow_hidden()
                    .child(card.opacity(remaining))
            }
            None => {
                let height = entry.height.clone();
                let windowed = self.downloads.len() > PAGE_ROWS_THRESHOLD;
                row.mb(gap)
                    .on_children_prepainted(move |bounds, window, _| {
                        if let Some(card) = bounds.first() {
                            let old = height.replace(card.size.height);
                            if windowed && (old - card.size.height).as_f32().abs() > 0.5 {
                                window.request_animation_frame();
                            }
                        }
                    })
                    .child(card)
            }
        }
    }

    fn render_download_card(
        &self,
        entry: &DownloadEntry,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + gpui_kit::Styled {
        let border = hsla(palette.box_separation);
        let blue = hsla(palette.blue_btn);
        let is_summary = entry.is_summary();
        let is_failed = entry.failure_message().is_some();

        h_flex_dir(cx)
            .id(("dl-card", entry.id))
            .test_support()
            .relative()
            .flex_shrink_0()
            .w_full()
            .max_w(px(900.))
            .mx_auto()
            .p_4()
            .when(is_summary, |card| card.py(px(14.)).px(px(18.)).pr(px(48.)))
            .gap_4()
            .items_center()
            .rounded(px(14.))
            .border_1()
            .border_color(if is_failed {
                border.blend(blue.opacity(0.35))
            } else {
                border
            })
            .bg(hsla(palette.box_main))
            .when(glass_style(cx), |card| {
                card.bg(cx.theme().secondary).border_color(if is_failed {
                    cx.theme().danger.opacity(0.60)
                } else {
                    border.opacity(0.30)
                })
            })
            .shadow_sm()
            .child(self.render_download_thumbnail(entry, is_summary, palette, cx))
            .child(self.render_download_body(entry, palette, window, cx))
            .when(is_summary, |card| {
                card.child(self.download_dismiss_button(entry, true, palette, window, cx))
            })
    }

    fn render_download_thumbnail(
        &self,
        entry: &DownloadEntry,
        is_summary: bool,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let border = hsla(palette.box_separation);
        let blue = hsla(palette.blue_btn);
        let blue_pressed = hsla(palette.blue_btn_bottom);
        let removing = entry.exit_started_at.is_some();
        let thumbnail = entry.thumbnail.clone();
        let open_url = thumbnail.clone();
        let tr = &self.state.read(cx).translations;
        let badge_label = download_badge_label(entry, tr);

        div()
            .id(("dl-thumb", entry.id))
            .test_support()
            .w(px(156.))
            .h(px(92.))
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .rounded(px(10.))
            .bg(hsla(palette.box_toggle))
            .child(thumbnail_img(&thumbnail).rounded(px(10.)))
            .when(is_http_url(&thumbnail), |thumb_box| {
                thumb_box.child(
                    download_action(("open-thumb", entry.id), blue)
                        .when(removing, |control| control.disabled(true).cursor_default())
                        .accessibility_label("Open thumbnail")
                        .absolute()
                        .top(px(6.))
                        .right(px(6.))
                        .size(px(24.))
                        .rounded(px(6.))
                        .border_color(border)
                        .bg(gpui_kit::black().opacity(0.72))
                        .text_color(gpui_kit::white())
                        .hover(move |style| {
                            style.bg(blue).border_color(gpui_kit::white().opacity(0.45))
                        })
                        .active(move |style| style.bg(blue_pressed))
                        .on_click(move |_, _, cx| {
                            cx.open_url(&open_url);
                        })
                        .child(Icon::new(IconName::ExternalLink).size(px(12.))),
                )
            })
            .child(download_badge(badge_label, is_summary, border))
    }

    fn render_download_body(
        &self,
        entry: &DownloadEntry,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_summary = entry.is_summary();
        let mut body = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(self.render_download_title_row(entry, palette, window, cx));

        if is_summary && let Some(channel) = entry.channel.clone() {
            body = body.child(self.render_download_channel(channel, entry.id, palette, cx));
        }

        if let Some(path) = entry.completed_path() {
            body = body.child(self.render_download_completed_actions(entry, path, palette, cx));
        }

        if !is_summary {
            body = body.child(self.render_download_status(entry, palette, cx));
        }

        if entry.is_running_or_paused() {
            body = body.child(
                div()
                    .id(("dl-progress", entry.id))
                    .test_support()
                    .w_full()
                    .child(ProgressBar::new(("prog", entry.id), entry.percent)),
            );
        }

        if let Some(message) = entry.failure_message() {
            body = body
                .child(self.render_download_failure_actions(entry, message, palette, cx))
                .child(self.render_download_failure_bar(entry, palette));
        }

        body
    }

    fn render_download_title_row(
        &self,
        entry: &DownloadEntry,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_summary = entry.is_summary();
        let fg = hsla(palette.text);

        h_flex_dir(cx)
            .w_full()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(is_summary, |title| {
                        title.whitespace_normal().line_clamp(2).overflow_hidden()
                    })
                    .when(!is_summary, |title| title.truncate())
                    .text_size(px(if is_summary { 16. } else { 14. }))
                    .font_semibold()
                    .text_color(fg)
                    .child(entry.title.clone()),
            )
            .when(!is_summary, |row| {
                row.child(self.download_command_button(entry, false, palette, cx))
                    .when(entry.is_active(), |row| {
                        row.child(self.download_pause_button(entry, cx))
                    })
                    .child(self.download_dismiss_button(entry, false, palette, window, cx))
            })
    }

    fn render_download_channel(
        &self,
        channel: String,
        entry_id: u64,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let muted = hsla(palette.text).opacity(0.68);

        h_flex_dir(cx)
            .gap_1p5()
            .min_w_0()
            .text_size(px(13.))
            .font_semibold()
            .text_color(muted)
            .child(
                Icon::new(gpui_kit::assets::IconName::User)
                    .size(px(12.))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .id(("dl-channel", entry_id))
                    .test_support()
                    .min_w_0()
                    .truncate()
                    .child(channel),
            )
    }

    fn render_download_completed_actions(
        &self,
        entry: &DownloadEntry,
        path: &Path,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let tr = &self.state.read(cx).translations;
        let open_file_label = tr_or(tr, "openFile", "Open file");
        let blue = hsla(palette.blue_btn);
        let blue_pressed = hsla(palette.blue_btn_bottom);

        h_flex_dir(cx)
            .gap_2()
            .flex_wrap()
            .items_center()
            .pt_1()
            .child(download_open_file_action(
                entry.id,
                path.to_path_buf(),
                open_file_label,
                blue,
                blue_pressed,
                entry.exit_started_at.is_some(),
            ))
            .child(self.download_command_button(entry, true, palette, cx))
    }

    fn render_download_status(
        &self,
        entry: &DownloadEntry,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> Div {
        let muted = hsla(palette.text).opacity(0.68);

        h_flex_dir(cx)
            .w_full()
            .items_center()
            .justify_between()
            .text_xs()
            .text_color(muted)
            .child(entry.status_text.clone())
            .when(!entry.speed_text.is_empty(), |row| {
                row.child(entry.speed_text.clone())
            })
    }

    fn render_download_failure_actions(
        &self,
        entry: &DownloadEntry,
        message: &str,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let tr = &self.state.read(cx).translations;
        let border = hsla(palette.box_separation);
        let red = hsla(palette.red_btn);
        let blue = hsla(palette.blue_btn);
        let details_label = tr_or(tr, "errorClickForDetails", "Error! Click for details");
        let retry_label = tr_or(tr, "retry", "Retry");
        let removing = entry.exit_started_at.is_some();
        let entry_id = entry.id;
        let message = message.to_string();
        let title = entry.title.clone();

        let retry = download_action(("dl-retry", entry_id), blue)
            .when(removing, |control| control.disabled(true).cursor_default())
            .h(px(24.))
            .px_1p5()
            .rounded(px(6.))
            .bg(border)
            .text_size(px(13.))
            .font_semibold()
            .text_color(red)
            .hover(move |style| style.bg(red.opacity(0.15)).border_color(red))
            .accessibility_label(retry_label.clone())
            .child(retry_label)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.retry_download(entry_id, cx);
            }));

        let details = download_action(("dl-error-details", entry_id), blue)
            .when(removing, |control| control.disabled(true).cursor_default())
            .text_size(px(12.))
            .font_semibold()
            .text_color(red)
            .underline()
            .hover(move |style| style.text_color(red.opacity(0.8)))
            .accessibility_label(details_label.clone())
            .child(details_label)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_download_details(message.clone(), Some(title.clone()), window, cx);
            }));

        h_flex_dir(cx)
            .justify_between()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(details)
            .child(
                h_flex_dir(cx)
                    .items_center()
                    .gap_2()
                    .child(retry)
                    .child(self.download_command_button(entry, false, palette, cx)),
            )
    }

    fn render_download_failure_bar(
        &self,
        entry: &DownloadEntry,
        palette: &ThemePalette,
    ) -> impl IntoElement {
        let border = hsla(palette.box_separation);
        let red = hsla(palette.red_btn);

        div()
            .id(("dl-error-progress", entry.id))
            .test_support()
            .w_full()
            .h(px(6.))
            .rounded_full()
            .bg(border)
            .child(
                div()
                    .h_full()
                    .rounded_full()
                    .bg(red)
                    .w(gpui_kit::relative((entry.percent / 100.).clamp(0., 1.))),
            )
    }

    fn download_command_button(
        &self,
        entry: &DownloadEntry,
        large: bool,
        palette: &ThemePalette,
        cx: &Context<Self>,
    ) -> BaseButton {
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let blue = hsla(palette.blue_btn);
        let removing = entry.exit_started_at.is_some();
        let command = entry.command_preview.clone();
        let entry_id = entry.id;
        let label = "View yt-dlp Command";

        download_action(("cmd-dl", entry_id), blue)
            .when(removing, |control| control.disabled(true).cursor_default())
            .w(px(if large { 37. } else { 27. }))
            .h(px(if large { 32. } else { 22. }))
            .rounded(px(if large { 8. } else { 6. }))
            .bg(border)
            .text_color(fg)
            .hover(move |style| style.bg(border.blend(fg.opacity(0.3))))
            .active(move |style| style.bg(border.blend(fg.opacity(0.15))))
            .accessibility_label(label)
            .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
            .child(
                Icon::new(gpui_kit::assets::IconName::Terminal).size(px(if large {
                    15.
                } else {
                    13.
                })),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_download_details(command.clone(), None, window, cx);
            }))
    }

    fn download_pause_button(&self, entry: &DownloadEntry, cx: &Context<Self>) -> Button {
        let entry_id = entry.id;
        let removing = entry.exit_started_at.is_some();

        Button::new(("pause-dl", entry_id))
            .cursor_pointer()
            .when(removing, |control| control.disabled(true).cursor_default())
            .ghost()
            .with_size(Size::XSmall)
            .icon(if entry.status == DownloadStatus::Paused {
                IconName::Play
            } else {
                IconName::Pause
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_pause_resume(entry_id, cx);
            }))
    }

    fn download_dismiss_button(
        &self,
        entry: &DownloadEntry,
        is_summary: bool,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> BaseButton {
        let tr = &self.state.read(cx).translations;
        let border = hsla(palette.box_separation);
        let red = hsla(palette.red_btn);
        let red_pressed = hsla(palette.red_btn_bottom);
        let blue = hsla(palette.blue_btn);
        let muted = hsla(palette.text).opacity(0.68);
        let removing = entry.exit_started_at.is_some();
        let entry_id = entry.id;
        let cancel = entry.cancel.clone();
        let label = if entry.is_active() {
            tr_or(tr, "cancel", "Cancel")
        } else {
            tr_or(tr, "close", "Dismiss")
        };

        let dismiss = download_action(("dismiss-dl", entry_id), blue)
            .when(removing, |control| control.disabled(true).cursor_default())
            .size(px(if is_summary { 28. } else { 20. }))
            .rounded_full()
            .bg(border)
            .text_color(muted)
            .hover(move |style| style.bg(red).text_color(gpui_kit::white()))
            .active(move |style| style.bg(red_pressed))
            .accessibility_label(label.clone())
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .when(is_summary, |button| {
                button.absolute().top(px(10.)).right(px(10.))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if this
                    .downloads
                    .iter()
                    .any(|d| d.id == entry_id && d.status == DownloadStatus::Running)
                {
                    cancel.cancel();
                } else {
                    this.remove_downloads(|entry| entry.id == entry_id, cx);
                }
            }));

        with_hover_rotation(
            dismiss,
            Icon::new(IconName::Close).size(px(14.)),
            ("dismiss-icon-hover", entry_id),
            90.,
            window,
            cx,
        )
    }

    fn render_clear_downloads(
        &self,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tr = &self.state.read(cx).translations;
        let clear_label = tr_or(tr, "clearDownloads", "Clear Downloads");
        let clear_red = hsla(0xef4444);
        let box_main = hsla(palette.box_main);
        let border = hsla(palette.box_separation);
        let muted = hsla(palette.text).opacity(0.68);
        let blue = hsla(palette.blue_btn);

        let clear_button = download_action("clear-downloads-btn", blue)
            .accessibility_label(clear_label.clone())
            .gap_2()
            .h(px(34.))
            .px(px(18.))
            .rounded(px(8.))
            .bg(box_main)
            .border_color(border)
            .text_color(muted)
            .text_size(px(13.))
            .font_semibold()
            .hover(move |style| {
                style
                    .bg(clear_red.opacity(0.1))
                    .border_color(clear_red.opacity(0.3))
                    .text_color(clear_red)
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(4.), clear_red.opacity(0.12))
                            .blur_radius(px(12.)),
                    ])
            })
            .active(move |style| {
                style
                    .bg(clear_red.opacity(0.18))
                    .border_color(clear_red.opacity(0.3))
                    .text_color(clear_red)
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.remove_downloads(|entry| !entry.is_active(), cx);
            }));

        let clear_button = with_hover_rotation(
            clear_button,
            Icon::new(AppIcon::Trash).size(px(15.)),
            "clear-icon-hover",
            -8.,
            window,
            cx,
        )
        .child(clear_label);

        h_flex()
            .justify_center()
            .pt(px(18.))
            .pb_6()
            .child(clear_button)
    }

    fn render_page_body(
        &self,
        palette: &ThemePalette,
        reveal: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let preset_progress = self.preset_bar_progress(window, cx);
        let controls = v_flex()
            .w_full()
            .max_w(px(960.))
            .mx_auto()
            .px_6()
            .gap_5()
            .child(self.render_top_bar(palette, window, cx))
            .child(self.render_input_area(palette, preset_progress, window, cx));

        v_flex()
            .w_full()
            .min_h_full()
            .py_6()
            .gap_5()
            .child(controls)
            .when_some(self.loaded_meta.as_ref(), |body, meta| {
                body.child(
                    div()
                        .w_full()
                        .px_3()
                        .child(self.render_video_panel(meta, palette, window, cx)),
                )
            })
            .child(self.render_downloads(palette, reveal, preset_progress, window, cx))
    }
}

impl Render for HomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let config = &self.state.read(cx).config;
        let palette = &active_palette_or(&config.theme, cx);
        let auto_scroll = config.auto_scroll_downloads && self.download_details.is_none();
        let reveal = self
            .pending_download_reveal
            .take()
            .filter(|_| auto_scroll)
            .and_then(|id| {
                self.downloads
                    .iter()
                    .position(|row| row.id == id && row.exit_started_at.is_none())
            });

        div()
            .id("home-root")
            .size_full()
            .text_color(hsla(palette.text))
            .smooth_y_scrollbar()
            .with_auto_scroll(&self.scroll_handle, auto_scroll)
            .track_focus(&self.focus_handle)
            .on_key_down(
                cx.listener(|this, ev: &gpui_kit::KeyDownEvent, window, cx| {
                    if (ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform)
                        && ev.keystroke.key.eq_ignore_ascii_case("v")
                        && this.mode == HomeMode::Single
                        && !this.is_fetching
                        && !this.any_input_focused(window, cx)
                    {
                        this.paste_from_keyboard(window, cx);
                    }
                }),
            )
            .child(self.render_page_body(palette, reveal, window, cx))
            .when_some(self.download_details.as_ref(), |this, dialog| {
                this.child(self.render_download_details(dialog, palette, window, cx))
            })
    }
}

fn loading_spinner(palette: &ThemePalette) -> impl IntoElement {
    div()
        .relative()
        .size(px(24.))
        .flex_shrink_0()
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(2.))
                .size(px(20.))
                .rounded_full()
                .border_2()
                .border_color(hsla(palette.box_separation)),
        )
        .child(
            Spinner::new()
                .icon(IconName::LoaderCircle)
                .with_size(px(24.))
                .color(hsla(palette.blue_btn)),
        )
}

fn advanced_card(palette: &ThemePalette) -> Div {
    v_flex()
        .w_full()
        .px_5()
        .py_4()
        .gap_3()
        .rounded(px(12.))
        .border_1()
        .border_color(palette.surface_border())
        .bg(palette.surface_color(palette.box_main))
}

fn card_title(label: String, color: Hsla) -> Div {
    div()
        .text_base()
        .font_semibold()
        .text_color(color)
        .child(label)
}

fn card_title_small(label: String, color: Hsla) -> Div {
    div()
        .text_sm()
        .font_semibold()
        .text_color(color)
        .child(label)
}

fn count_badge(count: usize, background: Hsla, color: Hsla) -> Div {
    div()
        .px_2()
        .py_0p5()
        .rounded(px(999.))
        .bg(background)
        .text_xs()
        .text_color(color)
        .child(count.to_string())
}

fn download_badge(label: String, emphasized: bool, border: Hsla) -> Div {
    div()
        .absolute()
        .bottom(px(6.))
        .left(px(6.))
        .px_1p5()
        .py_0p5()
        .rounded(px(5.))
        .bg(gpui_kit::black().opacity(0.75))
        .when(emphasized, |badge| badge.border_1().border_color(border))
        .text_size(px(11.))
        .font_semibold()
        .text_color(gpui_kit::white())
        .child(label)
}

fn download_badge_label(
    entry: &DownloadEntry,
    tr: &ytdownloader_core::i18n::Translations,
) -> String {
    if !entry.is_summary() {
        return entry.tag_label.clone();
    }
    let (key, fallback) = match &entry.spec.mode {
        DownloadMode::Video { .. } | DownloadMode::AutoPreset { is_video: true, .. } => {
            ("video", "Video")
        }
        DownloadMode::Subtitles { .. } => ("subtitles", "Subtitles"),
        _ => ("audio", "Audio"),
    };
    let mut label = tr_or(tr, key, fallback).to_uppercase();
    let detail = entry.spec.chapter_title.as_deref().or_else(|| {
        entry
            .spec
            .range_cmd
            .as_deref()
            .map(|range| range.trim_start_matches('*'))
    });
    if let Some(detail) = detail {
        label.push_str(" • ");
        label.push_str(detail);
    }
    label
}

fn download_open_file_action(
    entry_id: u64,
    path: PathBuf,
    label: String,
    blue: Hsla,
    blue_pressed: Hsla,
    disabled: bool,
) -> BaseButton {
    download_action(("open-file", entry_id), blue)
        .when(disabled, |control| control.disabled(true).cursor_default())
        .gap(px(6.))
        .bg(blue)
        .text_color(gpui_kit::white())
        .text_size(px(13.))
        .shadow(vec![
            BoxShadow::new(px(0.), px(2.), blue.opacity(0.3)).blur_radius(px(6.)),
        ])
        .hover(move |style| {
            style.shadow(vec![
                BoxShadow::new(px(0.), px(4.), blue.opacity(0.45)).blur_radius(px(12.)),
            ])
        })
        .active(move |style| style.bg(blue_pressed))
        .h(px(34.))
        .px(px(14.))
        .rounded(px(8.))
        .font_semibold()
        .child(Icon::new(AppIcon::Folder).size(px(18.)))
        .accessibility_label(label.clone())
        .child(label)
        .on_click(move |_, _, _| {
            let _ = reveal_in_file_manager(&path);
        })
}

fn download_action(id: impl Into<ElementId>, focus_color: Hsla) -> BaseButton {
    BaseButton::new(id)
        .cursor_pointer()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(move |style| style.border_color(focus_color))
}

fn with_hover_rotation(
    button: BaseButton,
    icon: Icon,
    id: impl Into<ElementId>,
    degrees: f32,
    window: &mut Window,
    cx: &mut App,
) -> BaseButton {
    let hovered = window.use_keyed_state(id, cx, |_, _| false);
    let angle = if *hovered.read(cx) {
        degrees.to_radians()
    } else {
        0.
    };
    button
        .on_hover(move |is_hovered, window, cx| {
            hovered.update(cx, |hovered, cx| {
                *hovered = *is_hovered;
                cx.notify();
            });
            window.refresh();
        })
        .child(icon.with_spring(
            "hover-rotation",
            SpringAnimation::new(SpringConfig::new(900., 60., 1.)).to(angle),
            |icon, angle| icon.rotate(radians(angle)),
        ))
}

fn opt(value: &str, label: &str) -> SelectOption {
    SelectOption {
        title: SharedString::from(label.to_string()),
        value: value.to_string(),
    }
}

fn video_preset_formats() -> Vec<SelectOption> {
    vec![opt("mp4", "MP4"), opt("mkv", "MKV"), opt("webm", "WEBM")]
}

fn audio_preset_formats() -> Vec<SelectOption> {
    vec![
        opt("mp3", "MP3"),
        opt("m4a", "M4A"),
        opt("opus", "OPUS"),
        opt("flac", "FLAC"),
        opt("wav", "WAV"),
    ]
}

fn make_select(
    items: Vec<SelectOption>,
    selected_value: &str,
    window: &mut Window,
    cx: &mut Context<HomeView>,
) -> Entity<SelectState<Vec<SelectOption>>> {
    let idx = items
        .iter()
        .position(|i| i.value == selected_value)
        .map(|i| IndexPath::default().row(i));
    cx.new(|cx| SelectState::new(items, idx, window, cx))
}

fn mode_pill(id: &'static str, label: String, foreground: Hsla) -> Stateful<Div> {
    div()
        .id(id)
        .cursor_pointer()
        .px(px(22.))
        .py_2()
        .rounded(px(8.))
        .text_size(px(14.))
        .font_semibold()
        .text_color(foreground)
        .child(label)
}

fn preset_field(
    label: String,
    label_color: Hsla,
    width: Pixels,
    state: &Entity<SelectState<Vec<SelectOption>>>,
    cx: &App,
) -> Div {
    let select = home_select(state, cx).cursor_pointer().with_size(Size::Small);

    h_flex()
        .items_center()
        .gap_2()
        .child(div().text_xs().text_color(label_color).child(label))
        .child(div().w(width).child(select))
}

fn home_select<D: SelectDelegate + 'static>(state: &Entity<SelectState<D>>, cx: &App) -> Select<D> {
    Select::new(state).when(frosted_surface_style(cx), |select| {
        select.border_color(cx.theme().border)
    })
}

#[allow(clippy::too_many_arguments)]
fn media_toggle_card(
    id: &'static str,
    label: String,
    icon: AppIcon,
    active_progress: f32,
    inactive_bg: Hsla,
    active_bg: Hsla,
    border: Hsla,
    fg: Hsla,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .flex_1()
        .cursor_pointer()
        .h(px(50.))
        .px_4()
        .rounded(px(10.))
        .border_1()
        .border_color(border.opacity(1. - active_progress))
        .bg(inactive_bg.blend(active_bg.opacity(active_progress)))
        .hover(|s| s.opacity(0.92))
        .on_click(on_click)
        .child(
            h_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .text_2xl()
                .font_bold()
                .text_color(fg)
                .child(Icon::new(icon).size(px(30.)).flex_shrink_0())
                .child(label),
        )
}

fn media_action_button(id: &'static str, bg: Hsla, hover_bg: Hsla, cx: &App) -> Button {
    let frosted = frosted_surface_style(cx);
    let theme = cx.theme();
    let (bg, hover_bg, active_bg) = if frosted {
        (
            theme.ring.alpha(0.16),
            theme.ring.alpha(0.23),
            theme.ring.alpha(0.11),
        )
    } else {
        (bg, hover_bg, hover_bg)
    };
    Button::new(id)
        .cursor_pointer()
        .custom(
            ButtonCustomVariant::new(cx)
                .color(bg)
                .foreground(gpui_kit::white())
                .hover(hover_bg)
                .active(active_bg),
        )
        .bg(bg)
        .h(px(50.))
        .px_4()
        .rounded(px(10.))
        .font_family("Ubuntu")
        .when(frosted, |button| {
            button
                .border_1()
                .border_color(theme.ring.opacity(0.34))
                .font_family(theme.font_family.clone())
        })
}

fn format_select<T: SelectItem + 'static>(
    items: Vec<T>,
    window: &mut Window,
    cx: &mut Context<SelectState<FormatItems<T>>>,
) -> SelectState<FormatItems<T>> {
    SelectState::new(FormatItems::new(items), None, window, cx).searchable(true)
}

fn media_format_row<D>(
    label: String,
    width: Pixels,
    select: Select<D>,
    palette: &ThemePalette,
    cx: &App,
) -> impl IntoElement
where
    D: SelectDelegate + 'static,
    D::Item: SelectItem<Value = String>,
{
    let border = if frosted_surface_style(cx) {
        cx.theme().border
    } else {
        gpui_kit::transparent_black()
    };
    crate::app_state::h_flex_dir(cx)
        .w_full()
        .justify_center()
        .gap_3()
        .child(div().text_lg().child(label.clone()))
        .child(
            div().w(width).min_w_0().child(
                select
                    .accessibility_label(label)
                    .h(px(50.))
                    .px_3()
                    .rounded(px(12.))
                    .border_color(border)
                    .bg(hsla(palette.select).alpha(if frosted_surface_style(cx) { 0.48 } else { 1.0 })),
            ),
        )
}

fn tr_or(tr: &ytdownloader_core::i18n::Translations, key: &str, fallback: &str) -> String {
    let val = tr.t(key);
    if val == key {
        fallback.to_string()
    } else {
        val.to_string()
    }
}

fn meta_url(meta: &VideoMetadata, fallback_input: &str, origin: RequestOrigin) -> String {
    if origin.is_browser() {
        // Use the URL the user actually handed off, not a redirected/signed
        // metadata URL or whatever page the webview is now displaying.
        return fallback_input.to_string();
    }
    meta.webpage_url
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_input.to_string())
}

fn effective_title(edited: &str, original: &str) -> String {
    let trimmed = edited.trim();
    if !trimmed.is_empty() {
        trimmed.to_string()
    } else if !original.trim().is_empty() {
        original.trim().to_string()
    } else {
        "Untitled Video".to_string()
    }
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

// yt-dlp diagnostics may echo a full signed URL into a copyable error.
fn localized_grant_message(tr: &ytdownloader_core::i18n::Translations, text: &str) -> String {
    match text {
        GRANT_REQUIRED => tr_or(tr, "browserGrantRequired", GRANT_REQUIRED),
        GRANT_PREPARE_FAILED => tr_or(tr, "browserGrantPrepareFailed", GRANT_PREPARE_FAILED),
        GRANT_CHAPTERS => tr_or(tr, "browserGrantChapters", GRANT_CHAPTERS),
        _ => text.to_string(),
    }
}

fn browser_error(err: &YtdlError) -> String {
    match err {
        YtdlError::ProcessFailed(raw) if raw == GRANT_REQUIRED || raw == GRANT_PREPARE_FAILED => raw.clone(),
        YtdlError::ProcessFailed(raw) => {
            let text = raw.to_ascii_lowercase();
            // Report the kind of failure, never an extractor-provided URL or header.
            let reason = if text.contains("unsupported url")
                || text.contains("no suitable extractor")
            {
                "This website or media URL is not supported by yt-dlp."
            } else if text.contains("sign in")
                || text.contains("login required")
                || text.contains("http error 401")
            {
                "This page requires a sign-in. If you have configured cookies in Preferences, select them in Browser and try again."
            } else if text.contains("http error 403") {
                "The website refused access (HTTP 403)."
            } else if text.contains("http error 404") {
                "The media was not found (HTTP 404)."
            } else if text.contains("http error 429") {
                "The website is limiting requests (HTTP 429). Try again later."
            } else if text.contains("timed out") {
                "The media request timed out. Check the connection and try again."
            } else {
                "yt-dlp could not process this page. Check that the link is supported and your download settings are valid."
            };
            reason.into()
        }
        YtdlError::Parse(_) => "yt-dlp returned unreadable metadata for this page.".into(),
        other => format_fetch_error(other),
    }
}

fn format_fetch_error(err: &YtdlError) -> String {
    match err {
        YtdlError::InvalidUrl => {
            "Invalid URL. Copy or enter a valid http:// or https:// link.".to_string()
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{MouseButton, TestAppContext, point, test::TestWindowExt as _};


    #[test]
    fn browser_handoff_limits_input_and_keeps_diagnostics_private() {
        for input in [
            "file:///etc/hosts",
            "javascript:void(0)",
            "https://x:pw@example.org/",
            "https://user@example.org/",
            "https://example.org/\nhidden",
        ] {
            assert!(browser_handoff_url(input).is_none());
        }
        assert_eq!(
            browser_handoff_url("https://example.org/watch?id=12#private"),
            Some("https://example.org/watch?id=12".into()),
        );
        let config = ytdownloader_core::config::AppConfig {
            cookie_source: "browser".into(),
            browser: "firefox".into(),
            ..Default::default()
        };
        let anonymous = RequestOrigin::Browser {
            use_configured_cookies: false,
        };
        let opted_in = RequestOrigin::Browser {
            use_configured_cookies: true,
        };
        assert_eq!(
            &*anonymous.cookie_args(&config).unwrap(),
            ["--ignore-config"]
        );
        assert_eq!(
            &*opted_in.cookie_args(&config).unwrap(),
            ["--ignore-config", "--cookies-from-browser", "firefox"]
        );
        assert_eq!(
            &*RequestOrigin::Regular.cookie_args(&config).unwrap(),
            ["--cookies-from-browser", "firefox"]
        );
        let mut changed = config.clone();
        changed.browser = "different-profile".into();
        assert_ne!(
            opted_in.cookie_scope(&config),
            opted_in.cookie_scope(&changed)
        );
        assert_eq!(
            anonymous.cookie_scope(&config),
            anonymous.cookie_scope(&changed)
        );
        let error = browser_error(&YtdlError::ProcessFailed("signed URL: private".into()));
        assert!(!error.contains("private"));
        let error = browser_error(&YtdlError::ProcessFailed("HTTP Error 429: private".into()));
        assert!(error.contains("429"));
        assert!(!error.contains("private"));
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn browser_handoff_cookie_write_failure_never_launches_yt_dlp(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("yt-dlp");
        let marker = dir.path().join("called");
        std::fs::write(&executable, "#!/bin/sh\ntouch \"${0%/*}/called\"\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let stale = dir.path().join("cookies.txt");
        std::fs::write(&stale, "old synthetic cookie").unwrap();
        let obstruction = dir.path().join("not-directory");
        std::fs::write(&obstruction, "synthetic").unwrap();
        cx.update(gpui_kit::init);
        let (win, home) = crate::ui_tests::open_test_window(
            cx, crate::ui_tests::DEFAULT_TEST_WINDOW_SIZE, |window, cx| {
                let state = cx.new(|_| {
                    let mut state = AppState::new_for_test();
                    state.config.cookie_source = "netscape".into();
                    state.config.netscape_cookies = "new synthetic cookie".into();
                    state.binaries.yt_dlp = Some(executable.clone());
                    state
                });
                cx.new(|cx| HomeView::new(state, window, cx))
            }
        );
        cx.update_window(*win, |_, window, cx| {
            home.update(cx, |home, cx| {
                let preparation = home.state.read(cx).config.cookie_args_at(&obstruction.join("inputs"));
                assert!(preparation.is_err());
                home.start_fetch_prepared(
                    "https://example.test/clip".into(),
                    RequestOrigin::Browser { use_configured_cookies: true },
                    preparation, window, cx);
                assert!(!home.is_fetching);
                assert_eq!(home.error_message.as_deref(), Some(ytdownloader_core::config::COOKIE_PREPARATION_ERROR));
            });
        }).unwrap();
        cx.run_until_parked();
        assert!(!marker.exists());
        assert_eq!(std::fs::read_to_string(stale).unwrap(), "old synthetic cookie");
    }

    #[gpui_kit::test]
    fn browser_handoff_rejects_busy_preview_without_overwriting_it(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (win, home) = crate::ui_tests::open_test_window(
            cx,
            crate::ui_tests::DEFAULT_TEST_WINDOW_SIZE,
            |window, cx| {
                let state = cx.new(|_| AppState::new_for_test());
                cx.new(|cx| HomeView::new(state, window, cx))
            },
        );
        cx.update_window(*win, |_, window, cx| {
            home.update(cx, |home, cx| {
                home.last_url = "https://first.example/".into();
                home.is_fetching = true;
                assert!(!home.open_browser_url(
                    "https://second.example/".into(),
                    false,
                    window,
                    cx
                ));
                assert_eq!(home.last_url, "https://first.example/");
                assert_eq!(home.preview_origin, RequestOrigin::Regular);
                home.is_fetching = false;
                home.is_batch_running = true;
                assert!(!home.open_browser_url(
                    "https://second.example/".into(),
                    false,
                    window,
                    cx
                ));
                home.is_batch_running = false;
                assert!(!home.open_browser_url("file:///home/test/".into(), true, window, cx));
                assert_eq!(home.last_url, "https://first.example/");
                assert!(home.open_browser_url(
                    "https://second.example/clip#frag".into(),
                    false,
                    window,
                    cx
                ));
                assert_eq!(home.last_url, "https://second.example/clip");
                assert!(home.is_fetching);
                assert_eq!(home.mode, HomeMode::Single);
                assert_eq!(
                    home.preview_origin,
                    RequestOrigin::Browser {
                        use_configured_cookies: false
                    }
                );
            });
        })
        .unwrap();
    }

    // Run the real Home metadata subprocess and completion callback with harmless
    // local fixtures, never using a network site or a real browser profile.
    #[cfg(unix)]
    #[gpui_kit::test]
    fn browser_handoff_previews_even_with_auto_enabled_and_keeps_scope_on_the_job(
        cx: &mut TestAppContext,
    ) {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let binary = tmp.path().join("yt-dlp");
        let captured = tmp.path().join("arguments");
        std::fs::write(&binary, r#"#!/bin/sh
printf '%s\n' "$@" > "${0%/*}/arguments"
printf '%s\n' '{"id":"demo","title":"Browser fixture","duration":5,"webpage_url":"https://other.invalid/private","thumbnail":"https://thumb.invalid/path?ticket=synthetic","formats":[{"format_id":"18","ext":"mp4","vcodec":"avc1","acodec":"aac","height":360}]}'
"#).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        cx.update(gpui_kit::init);
        let (win, home) = crate::ui_tests::open_test_window(
            cx,
            crate::ui_tests::DEFAULT_TEST_WINDOW_SIZE,
            |window, cx| {
                let state = cx.new(|_| {
                    let mut state = AppState::new_for_test();
                    state.config.auto_download_on_paste = true;
                    state.config.cookie_source = "browser".into();
                    state.config.browser = "fixture-profile".into();
                    state.config.custom_yt_dlp_args = "--cookies hidden.txt".into();
                    state.binaries.yt_dlp = Some(binary.clone());
                    state
                });
                cx.new(|cx| HomeView::new(state, window, cx))
            },
        );
        let url = "https://example.test/clip?ticket=synthetic";
        cx.update_window(*win, |_, window, cx| {
            home.update(cx, |home, cx| {
                assert!(home.open_browser_url(url.into(), false, window, cx))
            });
        })
        .unwrap();
        cx.run_until_parked();
        let argv = std::fs::read_to_string(captured).unwrap();
        assert!(argv.lines().any(|arg| arg == url));
        assert!(argv.lines().any(|arg| arg == "--ignore-config"));
        assert!(!argv.contains("--cookies"));
        cx.update_window(*win, |_, _, cx| {
            home.update(cx, |home, cx| {
                assert!(!home.is_fetching);
                assert!(
                    home.downloads.is_empty(),
                    "Browser action must not submit Auto on paste"
                );
                let meta = home
                    .loaded_meta
                    .as_ref()
                    .expect("format preview should remain open");
                assert_eq!(meta.title, "Browser fixture");
                assert!(meta.thumbnail.is_none());
                assert_eq!(meta_url(meta, &home.last_url, home.preview_origin), url);
                // Hold an updater gate so inspecting the confirmed job does not start yt-dlp.
                let _gate = home.state.read(cx).ytdlp_update.try_begin().unwrap();
                home.enqueue_primary_download(false, cx);
                let job = home
                    .downloads
                    .first()
                    .expect("confirming the preview should queue a job");
                assert!(job.browser_origin);
                assert_eq!(job.spec.url, url);
                assert_eq!(&*job.spec.cookie_args, ["--ignore-config"]);
                assert!(job.spec.custom_args.is_empty());
                assert!(!job.command_preview.contains("synthetic"));
                assert!(
                    home.state
                        .read(cx)
                        .logs
                        .snapshot()
                        .iter()
                        .all(|l| !l.message.contains("synthetic"))
                );
            });
        })
        .unwrap();
        // A later opt-in uses the chosen Preferences source, but a change after
        // preview must not substitute a different profile for the confirmed job.
        cx.update_window(*win, |_, window, cx| {
            home.update(cx, |home, cx| {
                assert!(home.open_browser_url(url.into(), true, window, cx));
            });
        }).unwrap();
        cx.run_until_parked();
        let argv = std::fs::read_to_string(tmp.path().join("arguments")).unwrap();
        assert!(argv.lines().any(|arg| arg == "--cookies-from-browser"));
        assert!(argv.lines().any(|arg| arg == "fixture-profile"));
        cx.update_window(*win, |_, _, cx| {
            home.update(cx, |home, cx| {
                assert!(home.loaded_meta.is_some());
                home.state.update(cx, |st, _| st.config.browser = "changed-profile".into());
                home.enqueue_primary_download(false, cx);
                let job = home.downloads.first().unwrap();
                assert!(matches!(&job.status, DownloadStatus::Failed(s) if s == BROWSER_COOKIE_SETTINGS_CHANGED));
                assert!(job.spec.cookie_args.iter().any(|arg| arg == "fixture-profile"));
                assert!(!job.spec.cookie_args.iter().any(|arg| arg == "changed-profile"));
            });
        }).unwrap();
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn embedded_cookie_handoff_previews_and_queues_without_storing_jar_path(
        cx: &mut TestAppContext,
    ) {
        use std::{fs, os::unix::fs::PermissionsExt};
        use crate::browser_session::SessionAuthority;
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("yt-dlp");
        let used_path = temp.path().join("used");
        fs::write(&executable, r#"#!/bin/sh
set -eu
while [ "$#" -gt 0 ]; do
  if [ "$1" = "--cookies" ]; then
    shift
    grep -q 'fixture.*synthetic' "$1"
    printf '%s' "$1" > "${0%/*}/used"
  fi
  shift
done
printf '%s\n' '{"id":"demo","title":"Browser fixture","duration":5,"formats":[{"format_id":"18","ext":"mp4","vcodec":"avc1","acodec":"aac","height":360}]}'
"#).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let authority = SessionAuthority::new();
        let url = "https://example.test/clip";
        let grant = authority.capture(url, vec![
            wry::cookie::Cookie::build(("fixture", "synthetic"))
                .domain("example.test").path("/").secure(true).http_only(true).build()
        ]).unwrap();
        grant.set_test_directory(temp.path().join("inputs"));
        cx.update(gpui_kit::init);
        let (win, home) = crate::ui_tests::open_test_window(
            cx, crate::ui_tests::DEFAULT_TEST_WINDOW_SIZE, |window, cx| {
                let state = cx.new(|_| {
                    let mut state = AppState::new_for_test();
                    state.config.auto_download_on_paste = true;
                    state.config.cookie_source = "browser".into();
                    state.config.browser = "unrelated-fixture".into();
                    state.binaries.yt_dlp = Some(executable.clone());
                    state
                });
                cx.new(|cx| HomeView::new(state, window, cx))
            },
        );
        cx.update_window(*win, |_, window, cx| {
            home.update(cx, |home, cx| assert!(home.open_browser_session_url(url.into(), &grant, window, cx)));
        }).unwrap();
        cx.run_until_parked();
        let path = fs::read_to_string(used_path).expect("fixture consumed a scoped jar");
        assert!(!Path::new(&path).exists(), "metadata jar deleted before showing formats");
        cx.update_window(*win, |_, _, cx| {
            home.update(cx, |home, cx| {
                assert!(home.loaded_meta.is_some());
                assert!(home.downloads.is_empty());
                let _gate = home.state.read(cx).ytdlp_update.try_begin().unwrap();
                home.enqueue_primary_download(false, cx);
                let job = home.downloads.first().expect("confirmed job");
                assert!(job.embedded_cookies.is_some());
                assert_eq!(&*job.spec.cookie_args, ["--ignore-config"]);
                assert!(!job.command_preview.contains("synthetic"));
                assert!(!job.command_preview.contains(&path));
                assert!(!grant.valid_preview(url), "the first confirmed job owns the permission");
                assert!(home.preview_embedded.is_none());
            });
        }).unwrap();
        authority.revoke();
        assert!(!grant.valid(url));
    }

    #[gpui_kit::test]
    fn old_home_batch_epoch_stays_invalid_after_a_new_run(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (win, home) = crate::ui_tests::open_test_window(
            cx,
            crate::ui_tests::DEFAULT_TEST_WINDOW_SIZE,
            |window, cx| {
                let state = cx.new(|_| AppState::new_for_test());
                cx.new(|cx| HomeView::new(state, window, cx))
            },
        );
        cx.update_window(*win, |_, _, cx| {
            home.update(cx, |home, cx| {
                let first = 41;
                home.is_batch_running = true;
                home.batch_epoch = first;
                let pending = CancelHandle::new();
                home.batch_metadata_cancel = Some(pending.clone());
                assert!(home.batch_is_current(first));
                home.stop_batch_downloads(cx);
                assert!(pending.is_cancelled());
                assert!(!home.batch_is_current(first));
                home.batch_epoch = home.batch_epoch.wrapping_add(1);
                home.is_batch_running = true;
                assert!(!home.batch_is_current(first));
                assert!(home.batch_is_current(home.batch_epoch));
            });
        }).unwrap();
    }

    #[gpui_kit::test]
    fn large_home_queue_renders_visible_cards_not_all_cards(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (win, home) = crate::ui_tests::open_test_window(
            cx,
            crate::ui_tests::DEFAULT_TEST_WINDOW_SIZE,
            |window, cx| {
                let state = cx.new(|_| AppState::new_for_test());
                cx.new(|cx| HomeView::new(state, window, cx))
            },
        );
        cx.update_window(*win, |_, window, cx| {
            home.update(cx, |home, cx| {
                for index in 0..250 {
                    home.push_test_download(&format!("Example {index}"), "", true, cx);
                }
            });
            window.render_frame(cx);
            let first = 9999_u64 + 249;
            let last = 9999_u64;
            assert!(window.try_find(("dl-card", first)).is_some());
            assert!(window.try_find(("dl-card", last)).is_none());
            home.update(cx, |home, cx| {
                let scroll = home.scroll_handle.handle();
                let bottom = scroll.max_offset().y;
                assert!(bottom > px(1_000.));
                scroll.set_offset(gpui_kit::point(px(0.), -bottom));
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(("dl-card", first)).is_none());
            assert!(window.try_find(("dl-card", last)).is_some());
        }).unwrap();
    }

    #[gpui_kit::test]
    fn home_mode_highlight_slides_between_buttons(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let executor = cx.executor();
        let (home, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            HomeView::new(state, window, cx)
        });
        cx.simulate_resize(gpui_kit::size(px(800.), px(700.)));

        let highlight = |window: &Window| window.find("home-mode-highlight").bounds();
        let (single, multiple) = cx.update(|window, cx| {
            window.render_frame(cx);
            let single = window.find("mode-single-btn").bounds();
            let multiple = window.find("mode-multi-btn").bounds();
            assert_eq!(highlight(window), single);
            window.click("mode-multi-btn", cx);
            window.render_frame(cx);
            assert_eq!(home.read(cx).mode, HomeMode::Multiple);
            (single, multiple)
        });

        executor.advance_clock(Duration::from_millis(100));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(highlight(window).left() > single.left());
            assert!(highlight(window).left() < multiple.left());
        });

        executor.advance_clock(Duration::from_millis(120));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(highlight(window), multiple);
        });
    }

    #[gpui_kit::test]
    fn paste_button_animates_pointer_and_keyboard_feedback(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let executor = cx.executor();
        let (home, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            HomeView::new(state, window, cx)
        });
        let center = cx.update(|window, cx| {
            window.render_frame(cx);
            window.find("paste-url-hero").bounds().center()
        });
        let current_lift = |window: &Window| {
            window.find("paste-url-hero").bounds().top()
                - window.find("paste-url-face").bounds().top()
        };
        let modifiers = gpui_kit::Modifiers::default();
        cx.simulate_mouse_move(center, None, modifiers);
        cx.update(|window, cx| window.render_frame(cx));
        executor.advance_clock(Duration::from_millis(100));
        cx.update(|window, cx| {
            window.render_frame(cx);
            let lift = current_lift(window);
            assert!(lift > px(0.) && lift < px(2.), "{lift:?}");
        });
        executor.advance_clock(Duration::from_millis(150));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(current_lift(window), px(2.));
        });

        cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(home.read(cx).paste_mouse_down);
        });
        executor.advance_clock(Duration::from_millis(250));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(current_lift(window), px(0.));
        });
        let outside = point(px(0.), px(0.));
        cx.simulate_mouse_move(outside, MouseButton::Left, modifiers);
        cx.simulate_mouse_up(outside, MouseButton::Left, modifiers);
        cx.update(|window, cx| {
            assert!(!home.read(cx).paste_mouse_down);
            assert!(home.read(cx).error_message.is_none());
            assert!(!home.read(cx).is_fetching);

            let focus = home.read(cx).focus_handle.clone();
            focus.focus(window, cx);
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
            window.render_frame(cx);
            window.dispatch_keystroke(gpui_kit::Keystroke::parse("ctrl-v").unwrap(), cx);
            assert!(home.read(cx).paste_key_until.is_some());
        });
        cx.run_until_parked();
        executor.advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
        cx.update(|_, cx| assert!(home.read(cx).paste_key_until.is_none()));
    }

    #[gpui_kit::test]
    fn media_tab_switch_eases_panel_height_in_both_directions(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            let mut home = HomeView::new(state, window, cx);
            home.active_tab = MediaTab::Video;
            home.apply_loaded_metadata(VideoMetadata::default(), window, cx);
            home
        });
        cx.simulate_resize(gpui_kit::size(px(700.), px(900.)));
        cx.update(|window, cx| window.render_frame(cx));
        cx.executor().advance_clock(MEDIA_TAB_TRANSITION);

        let video_height = cx.update(|window, cx| {
            window.render_frame(cx);
            let height = window.find("home-media-panel").bounds().size.height;
            window.click("audio-toggle-card", cx);
            window.render_frame(cx);
            assert_eq!(window.find("home-media-panel").bounds().size.height, height);
            assert!(window.try_find("video-download-btn").is_none());
            height
        });

        cx.executor().advance_clock(MEDIA_TAB_TRANSITION / 2);
        let middle_height = cx.update(|window, cx| {
            window.render_frame(cx);
            let height = window.find("home-media-panel").bounds().size.height;
            assert_ne!(height, video_height);
            window.click("video-toggle-card", cx);
            window.render_frame(cx);
            assert_eq!(window.find("home-media-panel").bounds().size.height, height);
            assert!(window.try_find("audio-download-btn").is_none());
            height
        });

        cx.executor().advance_clock(MEDIA_TAB_TRANSITION / 2);
        cx.update(|window, cx| {
            window.render_frame(cx);
            let height = window.find("home-media-panel").bounds().size.height;
            assert!((height - video_height).abs() < (middle_height - video_height).abs());
        });
        cx.executor().advance_clock(MEDIA_TAB_TRANSITION / 2);
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("home-media-panel").bounds().size.height,
                video_height
            );
        });
    }

    #[gpui_kit::test]
    fn audio_menu_keeps_extraction_controls_compact(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let (home, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            let mut home = HomeView::new(state, window, cx);
            home.active_tab = MediaTab::Audio;
            home.apply_loaded_metadata(
                VideoMetadata {
                    title: "Test audio".into(),
                    formats: vec![ytdownloader_core::formats::MediaFormat {
                        format_id: "140".into(),
                        ext: "m4a".into(),
                        vcodec: Some("none".into()),
                        acodec: Some("mp4a.40.2".into()),
                        format_note: Some("English (US) original (default), medium".into()),
                        filesize: Some(3_650_000),
                        ..Default::default()
                    }],
                    ..VideoMetadata::default()
                },
                window,
                cx,
            );
            home
        });
        cx.simulate_resize(gpui_kit::size(px(500.), px(700.)));

        cx.update(|window, cx| {
            window.render_frame(cx);
            let panel = window.find("home-media-panel").bounds();
            assert_eq!(panel.size.width, px(476.));
            assert!(
                (px(580.)..=px(610.)).contains(&panel.size.height),
                "{panel:?}"
            );
            let extract = window.find("extract-audio-btn").bounds();
            let close = window.find("close-info-panel").bounds();
            let tabs = window.find("audio-toggle-card").bounds();
            let download = window.find("audio-download-btn").bounds();
            let mut extract_selects: Vec<_> = window
                .find_all("input")
                .into_iter()
                .map(|element| element.bounds())
                .filter(|bounds| bounds.size.width == px(180.))
                .collect();
            extract_selects.sort_by(|a, b| a.top().as_f32().total_cmp(&b.top().as_f32()));
            let [format, quality] = extract_selects.as_slice() else {
                panic!("expected two 180px extraction selectors, got {extract_selects:?}");
            };
            assert_eq!(tabs.size.height, px(50.));
            assert!(close.bottom() <= tabs.top() + px(4.));
            assert!(download.size.width >= px(140.));
            assert_eq!(quality.top() - format.bottom(), px(8.));
            assert!(quality.bottom() < extract.top());

            window.click("more-opts-audio-btn", cx);
            assert!(home.read(cx).advanced_open);
            window.render_frame(cx);
            let expanded_extract = window.find("extract-audio-btn").bounds();
            let options = window.find("home-more-options").bounds();
            let custom_args = window.find("home-custom-arguments").bounds();
            let closed_gap = extract.top() - download.bottom();
            let expanded_gap = expanded_extract.top() - options.bottom();
            assert!((expanded_gap - closed_gap).abs() <= px(1.));
            assert!(options.bottom() - custom_args.bottom() >= px(20.));
            assert!(custom_args.left() - options.left() >= px(22.));

            window.click("video-toggle-card", cx);
            assert_eq!(home.read(cx).active_tab, MediaTab::Video);
        });

        cx.simulate_resize(gpui_kit::size(px(1300.), px(700.)));
        cx.update(|window, cx| {
            window.render_frame(cx);
            let panel = window.find("home-media-panel").bounds();
            let options = window.find("home-more-options").bounds();
            assert_eq!(panel.size.width, px(1150.));
            assert_eq!(options.left() - panel.left(), px(25.));
            assert_eq!(panel.right() - options.right(), px(25.));

            let palette = crate::themes::palette_for("frappe");
            for color in [hsla(palette.green_btn), hsla(palette.blue_btn)] {
                let mut button = media_action_button("test-media-action", color, color, cx);
                assert_eq!(button.style().background, Some(color.into()));
            }
        });
    }

    #[gpui_kit::test]
    fn empty_home_centers_download_hint_below_the_controls(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            HomeView::new(state, window, cx)
        });
        cx.simulate_resize(gpui_kit::size(px(800.), px(700.)));
        cx.update(|window, cx| {
            // Second frame settles the preset bar's height measure: with
            // Auto off it is unmounted and adds no height to the controls.
            window.render_frame(cx);
            window.render_frame(cx);
            let empty = window.find("home-empty-state").bounds();
            assert!((empty.center().x - px(400.)).abs() <= px(2.));
            assert!(
                (px(350.)..px(460.)).contains(&empty.center().y),
                "{empty:?}"
            );
        });
    }

    #[gpui_kit::test]
    fn empty_home_hint_stays_below_expanded_error_with_auto_enabled(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| {
                let mut state = AppState::new_for_test();
                state.config.auto_download_on_paste = true;
                state
            });
            let mut home = HomeView::new(state, window, cx);
            home.error_message = Some("Download failed\n".repeat(40));
            home.show_error_details = true;
            home
        });
        cx.simulate_resize(gpui_kit::size(px(680.), px(500.)));
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let banner = window.find("home-error-banner").bounds();
            let hint = window.find("home-empty-state").bounds();
            assert!(hint.top() >= banner.bottom(), "{hint:?} overlaps {banner:?}");
        });
    }

    #[gpui_kit::test]
    fn auto_toggle_fades_preset_bar_without_moving_empty_state(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
        });
        let (home, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            HomeView::new(state, window, cx)
        });
        let executor = cx.executor();
        cx.simulate_resize(gpui_kit::size(px(800.), px(700.)));

        // Auto is off by default: the bar is unmounted at rest and adds
        // no height, so the empty state sits at its final spot.
        let empty_before = cx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.try_find("home-preset-bar").is_none());
            window.find("home-empty-state").bounds()
        });

        // Toggling Auto on expands the bar in flow; the empty state is
        // compensated by the same animated height, so it must not move
        // at any point of the transition.
        cx.update(|window, cx| {
            window.click("auto-mode-btn", cx);
            window.render_frame(cx);
            assert!(home.read(cx).state.read(cx).config.auto_download_on_paste);
            assert!(window.try_find("home-preset-bar").is_some());
            assert_eq!(window.find("home-empty-state").bounds(), empty_before);
        });
        executor.advance_clock(PRESET_BAR_TRANSITION / 2);
        let mid_height = cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("home-empty-state").bounds(), empty_before);
            window.find("home-preset-bar-slot").bounds().size.height
        });
        executor.advance_clock(PRESET_BAR_TRANSITION / 2);
        cx.update(|window, cx| {
            window.render_frame(cx);
            let full_height = window.find("home-preset-bar-slot").bounds().size.height;
            assert!(full_height > px(0.), "{full_height:?}");
            assert!(
                (mid_height * 2. - full_height).abs() <= px(1.),
                "{mid_height:?} vs {full_height:?}"
            );
            assert_eq!(window.find("home-empty-state").bounds(), empty_before);
        });

        // Toggling Auto off keeps the bar mounted while it collapses,
        // then unmounts it; the compensation leaves the empty state unmoved.
        cx.update(|window, cx| window.click("auto-mode-btn", cx));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("home-preset-bar").is_some());
            assert_eq!(window.find("home-empty-state").bounds(), empty_before);
        });
        executor.advance_clock(PRESET_BAR_TRANSITION);
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(!home.read(cx).state.read(cx).config.auto_download_on_paste);
            assert!(window.try_find("home-preset-bar").is_none());
            assert_eq!(window.find("home-empty-state").bounds(), empty_before);
        });
    }

    #[gpui_kit::test]
    fn fetching_notice_keeps_position_when_preset_bar_hidden(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            let mut home = HomeView::new(state, window, cx);
            home.is_fetching = true;
            home
        });
        let executor = cx.executor();
        cx.simulate_resize(gpui_kit::size(px(800.), px(700.)));

        // Auto off: bar unmounted at rest, Processing sits below the paste button.
        let fetching_off = cx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.try_find("home-preset-bar").is_none());
            window.find("home-fetching-notice").bounds()
        });

        // Toggle Auto on: at transition start (progress 0) Processing has
        // not moved; it then rides below the expanding bar and settles
        // exactly one bar-height lower, as it did before the animation.
        cx.update(|window, cx| window.click("auto-mode-btn", cx));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("home-preset-bar").is_some());
            assert_eq!(window.find("home-fetching-notice").bounds(), fetching_off);
        });
        executor.advance_clock(PRESET_BAR_TRANSITION);
        let (bar_height, fetching_on) = cx.update(|window, cx| {
            window.render_frame(cx);
            (
                window.find("home-preset-bar").bounds().size.height,
                window.find("home-fetching-notice").bounds(),
            )
        });
        assert!((fetching_on.top() - fetching_off.top() - bar_height).abs() <= px(1.));
        assert_eq!(fetching_on.left(), fetching_off.left());

        // Toggle Auto off and let it collapse fully: Processing returns
        // to exactly its hidden-bar position; no slot is left behind.
        cx.update(|window, cx| window.click("auto-mode-btn", cx));
        executor.advance_clock(PRESET_BAR_TRANSITION);
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.try_find("home-preset-bar").is_none());
            assert_eq!(window.find("home-fetching-notice").bounds(), fetching_off);
        });
    }

    #[gpui_kit::test]
    fn mode_switch_snaps_preset_bar_without_lingering(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|_| AppState::new_for_test());
            HomeView::new(state, window, cx)
        });
        cx.simulate_resize(gpui_kit::size(px(800.), px(700.)));

        // Single with Auto off: bar is unmounted at rest.
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.try_find("home-preset-bar").is_none());
        });

        // Switching to Multiple shows the bar immediately at full height
        // (no expand animation is needed for a mode switch).
        cx.update(|window, cx| window.click("mode-multi-btn", cx));
        cx.update(|window, cx| {
            window.render_frame(cx);
            let bar = window.find("home-preset-bar").bounds();
            let slot = window.find("home-preset-bar-slot").bounds();
            assert!(bar.size.height > px(0.), "{bar:?}");
            assert_eq!(slot.size.height, bar.size.height);
        });

        // Switching back to Single (Auto still off) removes the bar in the
        // same frame; it must not linger through a collapse animation.
        cx.update(|window, cx| window.click("mode-single-btn", cx));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("home-preset-bar").is_none());
            assert!(window.try_find("home-preset-bar-slot").is_none());
        });
    }

    #[gpui_kit::test]
    fn compact_video_format_size_uses_the_dropdown_width(cx: &mut TestAppContext) {
        struct VideoPicker(Entity<SelectState<FormatItems<VideoSelectOption>>>);

        impl Render for VideoPicker {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(440.)).child(Select::new(&self.0))
            }
        }

        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let option = VideoSelectOption::from_format_label(
                "1080p • mp4 • ~166.81 MB",
                "137".into(),
                false,
            );
            VideoPicker(cx.new(|cx| format_select(vec![option], window, cx)))
        });
        let row_edge = cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("input", cx);
            window.render_frame(cx);

            let input = window.find("input").bounds();
            let size = window.find("video-format-size").bounds();
            assert!(
                size.size.width >= px(100.),
                "file size column is too narrow: {size:?}"
            );
            assert!(
                size.right() > input.right() - px(108.),
                "file size column is too far from the right edge: {size:?}"
            );
            let cursor = window.find("select-option-cursor").bounds();
            gpui_kit::point(cursor.right() - px(2.), cursor.center().y)
        });
        cx.simulate_mouse_move(row_edge, None, gpui_kit::Modifiers::default());
        cx.update(|window, cx| window.render_frame(cx));
        cx.cx.update(|cx| {
            assert_eq!(
                cx.debug_state()["windows"][0]["cursor_style"],
                "PointingHand",
            );
        });
    }

    #[gpui_kit::test]
    fn video_format_search_filters_by_resolution_and_codec(cx: &mut TestAppContext) {
        struct VideoPicker(Entity<SelectState<FormatItems<VideoSelectOption>>>);

        impl Render for VideoPicker {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(540.)).child(Select::new(&self.0))
            }
        }

        cx.update(gpui_kit::init);
        let executor = cx.executor();
        let (picker, cx) = cx.add_window_view(|window, cx| {
            let options = [
                ("480p • mp4 • AV1 • 295 kbps • 27.81 MB", "1"),
                ("720p • mp4 • H.264 • ~117.43 MB", "2"),
                ("720p • mp4 • AV1 • 511 kbps • 48.26 MB", "3"),
            ]
            .into_iter()
            .map(|(label, value)| VideoSelectOption::from_format_label(label, value.into(), true))
            .collect();
            VideoPicker(cx.new(|cx| format_select(options, window, cx)))
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("input", cx);
            let sizes = window.find_all("video-format-size");
            assert_eq!(sizes.len(), 3);
            assert!(sizes.windows(2).all(|rows| {
                let first = rows[0].bounds();
                let next = rows[1].bounds();
                first.left() == next.left() && first.right() == next.right()
            }));
        });

        cx.simulate_input("720P av1");
        executor.advance_clock(Duration::from_millis(150));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find_all("video-format-size").len(), 1);
            window.click("video-format-size", cx);
        });
        cx.update(|window, cx| {
            assert_eq!(
                picker
                    .read(cx)
                    .0
                    .read(cx)
                    .selected_value()
                    .map(String::as_str),
                Some("3")
            );
            window.click("input", cx);
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find_all("video-format-size").len(), 3);
        });
    }

    #[gpui_kit::test]
    fn audio_format_rows_leave_room_for_long_track_labels(cx: &mut TestAppContext) {
        struct AudioPicker(Entity<SelectState<FormatItems<AudioSelectOption>>>);

        impl Render for AudioPicker {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(440.)).child(Select::new(&self.0))
            }
        }

        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let options = [
                ("Italiano (it) • m4a • 12.23 MB", "139"),
                (
                    "American English - original (default), medium (original) (en-US) • m4a • 12.23 MB",
                    "140",
                ),
                (
                    "Português (Brasil) - dubbed-auto (pt-BR), medium (original) • m4a • 4.61 MB",
                    "141",
                ),
            ]
            .into_iter()
            .map(|(label, value)| AudioSelectOption::from_format_label(label, value.into()))
            .collect();
            AudioPicker(cx.new(|cx| {
                format_select(options, window, cx)
            }))
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("input", cx);
            window.render_frame(cx);

            let input = window.find("input").bounds();
            let labels = window.find_all("audio-format-quality");
            let [short_quality, quality, next_quality] = labels.as_slice() else {
                panic!("expected three track names");
            };
            let quality = quality.bounds();
            let next_quality = next_quality.bounds();
            let size = window.find_all("audio-format-size")[1].bounds();
            assert!(quality.size.height > short_quality.bounds().size.height);
            assert!(
                quality.bottom() <= next_quality.top(),
                "adjacent track names overlap: {quality:?}, {next_quality:?}"
            );
            assert!(
                quality.size.width > input.size.width / 2.,
                "track name has less than half the picker width: {quality:?}"
            );
            assert!(
                size.right() > input.right() - px(64.),
                "file size column is too far from the right edge: {size:?}"
            );
        });
    }

    #[test]
    fn media_tab_maps_default_window_config_values() {
        assert_eq!(MediaTab::from_config("video"), MediaTab::Video);
        assert_eq!(MediaTab::from_config("audio"), MediaTab::Audio);
        assert_eq!(MediaTab::from_config("AUDIO"), MediaTab::Audio);
        assert_eq!(MediaTab::from_config("unknown"), MediaTab::Video);
        assert_eq!(MediaTab::Video.as_config_str(), "video");
        assert_eq!(MediaTab::Audio.as_config_str(), "audio");
    }

    #[gpui_kit::test]
    fn copy_home_error_button_copies_full_error_message(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (win, _home) = crate::ui_tests::open_test_window(
            cx,
            crate::ui_tests::DEFAULT_TEST_WINDOW_SIZE,
            |window, cx| {
                let state = cx.new(|_| AppState::new_for_test());
                cx.new(|cx| {
                    let mut home = HomeView::new(state, window, cx);
                    home.error_message = Some("ERROR: Video unavailable\ndetails line 2".into());
                    home
                })
            },
        );
        cx.update_window(*win, |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            window.render_frame(cx);
            window.click("copy-home-error", cx);
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("ERROR: Video unavailable\ndetails line 2")
            );
        })
        .unwrap();
    }
}
