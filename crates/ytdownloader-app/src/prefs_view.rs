//! Preferences view (`src/preferences.js` & `html/index.html` `#view-preferences` equivalent).
//!
//! Four tabs matching the original Electron app:
//!   General · Media Settings · Advanced Tools · Dependencies
//!
//! A search bar filters visible settings across all tabs.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::{Disableable as _, LogicalStyledExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    Enter, Input, InputEvent, InputState, Textarea, TextareaState, TextDecoration,
};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::select::{
    SearchableVec, Select, SelectDelegate, SelectEvent, SelectItem, SelectState,
};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, IndexPath, Sizable as _, Size, StyledExt as _, Theme,
    WindowExt as _, v_flex,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, AppContext as _, Context, Div, ElementId,
    Entity, FocusHandle, FontWeight, HighlightStyle, Hsla, Task,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, PathPromptOptions,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, Window, div, img, prelude::FluentBuilder as _, px, rems, rgb,
};
use ytdownloader_core::binaries::{
    auto_update_ytdlp, download_ytdlp_for_channel_with_proxy, validated_ytdlp_version,
    ytdlp_is_managed,
};
use ytdownloader_core::config::{
    AppConfig, CookieBlock, ParsedProxyUrl, build_proxy_url, config_file_path,
    extract_domains_from_netscape, parse_proxy_url,
};
use ytdownloader_core::i18n::{AVAILABLE_LOCALES, LocaleEntry, Translations, resolve_locale_code};

use crate::app_state::{AppState, AppStateEvent, h_flex_dir};
use crate::smooth_scroll::SmoothScrollElement as _;
use crate::themes::{
    AVAILABLE_THEMES, apply_zoom, frosted_surface_style, material_style, transition_theme,
};
use crate::updater::{self, Status as AppUpdateStatus};

const DEFAULT_VIDEO_TEMPLATE: &str = "%(title)s.%(ext)s";
const DEFAULT_AUDIO_TEMPLATE: &str = "%(title)s.%(ext)s";
const DEFAULT_PLAYLIST_FILENAME_TEMPLATE: &str = "%(playlist_index)s.%(title)s.%(ext)s";
const DEFAULT_PLAYLIST_FOLDER_TEMPLATE: &str = "%(playlist_title)s";
const TEMPLATE_LINE_CONTROLS: [char; 3] = ['\r', '\n', '\t'];

const URL_LEARN_MORE_OUTPUT_TEMPLATES: &str = "https://github.com/yt-dlp/yt-dlp#output-template";
const URL_LEARN_MORE_COOKIES: &str =
    "https://github.com/aandrew-me/ytDownloader/wiki/Cookies-Guide";
const URL_LEARN_MORE_YTDLP_ARGS: &str =
    "https://github.com/aandrew-me/ytDownloader/wiki/Custom-yt%E2%80%90dlp-options";
const URL_YTDLP_GITHUB: &str = "https://github.com/yt-dlp/yt-dlp";
const URL_FFMPEG_WEBSITE: &str = "https://ffmpeg.org";

const TEMPLATE_TAGS: &[(&str, &str)] = &[
    ("%(title)s", "Video/Audio Title"),
    ("%(ext)s", "File Extension"),
    ("%(uploader)s", "Uploader / Channel"),
    ("%(creator)s", "Creator"),
    ("%(upload_date)s", "Upload Date (YYYYMMDD)"),
    ("%(id)s", "Video ID"),
    ("%(resolution)s", "Resolution (e.g. 1080p)"),
    ("%(channel)s", "Channel Name"),
    ("%(chapter)s", "Chapter Title"),
    ("%(playlist_title)s", "Playlist Title"),
    ("%(playlist_index)s", "Playlist Item Index"),
];

const TEMPLATE_PRESETS: &[(&str, &str)] = &[
    ("Default", "%(title)s.%(ext)s"),
    ("Title + ID", "%(title)s [%(id)s].%(ext)s"),
    ("Uploader - Title", "%(uploader)s - %(title)s.%(ext)s"),
    ("Date - Title", "%(upload_date)s - %(title)s.%(ext)s"),
    ("Index - Title", "%(playlist_index)s - %(title)s.%(ext)s"),
];

const YTDLP_CHANNELS: &[(&str, &str, &str, &str, &str)] = &[
    (
        "nightly",
        "channelNightly",
        "Nightly",
        "channelNightlyDesc",
        "Newest features & quick fixes (Recommended)",
    ),
    (
        "stable",
        "channelStable",
        "Stable",
        "channelStableDesc",
        "Latest official stable release",
    ),
    (
        "master",
        "channelMaster",
        "Master",
        "channelMasterDesc",
        "Bleeding edge development build",
    ),
];

fn white() -> Hsla {
    rgb(0xffffff).into()
}

fn next_block_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("cb-{nanos}")
}

// ---------------------------------------------------------------------------
// Tab & template field enums
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrefsTab {
    General,
    Media,
    Advanced,
    Dependencies,
}

impl PrefsTab {
    const ALL: [PrefsTab; 4] = [
        PrefsTab::General,
        PrefsTab::Media,
        PrefsTab::Advanced,
        PrefsTab::Dependencies,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Media => "media",
            Self::Advanced => "advanced",
            Self::Dependencies => "dependencies",
        }
    }

    fn label(self, tr: &Translations) -> String {
        match self {
            Self::General => tr.t_or("general", "General").to_string(),
            Self::Media => tr.t_or("mediaSettings", "Media Settings").to_string(),
            Self::Advanced => tr.t_or("advancedTools", "Advanced Tools").to_string(),
            Self::Dependencies => tr.t_or("dependencies", "Dependencies").to_string(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TemplateField {
    Audio,
    Video,
    PlaylistFile,
    PlaylistFolder,
}

struct CookieBlockEntry {
    id: String,
    input: Entity<TextareaState>,
    _sub: Subscription,
}

// ---------------------------------------------------------------------------
// Select helpers
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ChoiceItem {
    title: SharedString,
    value: String,
}

impl SelectItem for ChoiceItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn render(&self, _: &mut Window, _: &mut gpui_kit::App) -> impl IntoElement {
        div()
            .child(self.title())
            .child(crate::app_state::select_option_cursor())
    }
}

#[derive(Clone)]
struct LocaleChoice(&'static LocaleEntry);

impl SelectItem for LocaleChoice {
    type Value = &'static str;

    fn title(&self) -> SharedString {
        self.0.label.into()
    }

    fn value(&self) -> &Self::Value {
        &self.0.code
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        self.0.label.to_lowercase().contains(&query)
            || self.0.code.to_ascii_lowercase().contains(&query)
            || self.0.english_name.is_some_and(|name| name.to_lowercase().contains(&query))
    }
}

struct LocaleChoices(SearchableVec<LocaleChoice>);

impl SelectDelegate for LocaleChoices {
    type Item = LocaleChoice;

    fn items_count(&self, section: usize) -> usize {
        self.0.items_count(section)
    }

    fn item(&self, index: IndexPath) -> Option<&Self::Item> {
        self.0.item(index)
    }

    fn position<V: PartialEq>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: SelectItem<Value = V>,
    {
        self.0.position(value)
    }

    fn perform_search(&mut self, query: &str, window: &mut Window, cx: &mut App) -> Task<()> {
        self.0.perform_search(query, window, cx)
    }

    fn render_item(
        &self,
        _: IndexPath,
        item: &Self::Item,
        checked: bool,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        Some(
            div()
                .flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .py_0p5()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(item.title()),
                )
                .when_some(item.0.english_name, |row, name| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_color(cx.theme().muted_foreground)
                            .child(name),
                    )
                })
                .when(checked, |row| {
                    row.child(
                        div()
                            .absolute()
                            .right_2()
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(Icon::new(IconName::Check).xsmall()),
                    )
                })
                .child(crate::app_state::select_option_cursor())
                .into_any_element(),
        )
    }
}

fn choice(value: &str, label: &str) -> ChoiceItem {
    ChoiceItem {
        title: SharedString::from(label.to_string()),
        value: value.to_string(),
    }
}

fn zoom_items() -> Vec<ChoiceItem> {
    vec![
        choice("0.75", "75%"),
        choice("0.8", "80%"),
        choice("0.9", "90%"),
        choice("1", "100%"),
        choice("1.1", "110%"),
        choice("1.25", "125%"),
        choice("1.5", "150%"),
        choice("1.75", "175%"),
        choice("2", "200%"),
    ]
}

fn update_channel_items(tr: &Translations) -> Vec<ChoiceItem> {
    vec![
        choice("stable", tr.t_or("channelStable", "Stable")),
        choice("beta", tr.t_or("channelBeta", "Beta / Pre-release")),
    ]
}

fn proxy_mode_items(tr: &Translations) -> Vec<ChoiceItem> {
    vec![
        choice("none", tr.t_or("none", "None")),
        choice("system", tr.t_or("proxySystem", "System")),
        choice("socks5", "SOCKS5"),
        choice("socks5h", "SOCKS5 (Remote DNS)"),
        choice("http", "HTTP"),
        choice("https", "HTTPS"),
    ]
}

fn cookie_items(tr: &Translations) -> Vec<ChoiceItem> {
    vec![
        choice("none", tr.t_or("none", "None")),
        choice("browser", tr.t_or("cookiesFromBrowser", "Browser")),
        choice("netscape", tr.t_or("cookiesFromFile", "File (Netscape format)")),
    ]
}

fn quality_items(tr: &Translations) -> Vec<ChoiceItem> {
    vec![
        choice("4320", "8K (4320p)"),
        choice("2160", "2160p (4K)"),
        choice("1440", "1440p (2K)"),
        choice("1080", "1080p (FHD)"),
        choice("720", "720p (HD)"),
        choice("480", "480p"),
        choice("360", &format!("360p ({})", tr.t_or("qualityLow", "low"))),
        choice("240", "240p"),
        choice("144", "144p"),
    ]
}

fn make_select(
    items: Vec<ChoiceItem>,
    selected_value: &str,
    window: &mut Window,
    cx: &mut Context<PrefsView>,
) -> Entity<SelectState<Vec<ChoiceItem>>> {
    let idx = items
        .iter()
        .position(|i| i.value == selected_value)
        .map(|i| IndexPath::default().row(i));
    cx.new(|cx| SelectState::new(items, idx, window, cx))
}

fn selected_proxy_choice(cfg: &AppConfig) -> String {
    match cfg.proxy_mode.as_str() {
        "none" | "" => "none".into(),
        "system" => "system".into(),
        "socks5" | "socks5h" | "http" | "https" => cfg.proxy_mode.clone(),
        _ => {
            if !cfg.proxy.trim().is_empty() {
                let proto = parse_proxy_url(&cfg.proxy).protocol;
                if matches!(proto.as_str(), "socks5" | "socks5h" | "http" | "https") {
                    return proto;
                }
            }
            if matches!(cfg.proxy_type.as_str(), "socks5" | "socks5h" | "http" | "https") {
                cfg.proxy_type.clone()
            } else {
                "socks5".into()
            }
        }
    }
}

fn is_custom_proxy_mode(mode: &str) -> bool {
    matches!(mode, "custom" | "socks5" | "socks5h" | "http" | "https")
}

// ---------------------------------------------------------------------------
// View
// ---------------------------------------------------------------------------

pub struct PrefsView {
    state: Entity<AppState>,
    active_tab: PrefsTab,
    tab_anim_epoch: u64,

    // Search
    search_input: Entity<InputState>,
    search_query: String,

    // Selects
    theme_select: Entity<SelectState<Vec<ChoiceItem>>>,
    locale_select: Entity<SelectState<LocaleChoices>>,
    zoom_select: Entity<SelectState<Vec<ChoiceItem>>>,
    update_channel_select: Entity<SelectState<Vec<ChoiceItem>>>,
    quality_select: Entity<SelectState<Vec<ChoiceItem>>>,
    codec_select: Entity<SelectState<Vec<ChoiceItem>>>,
    audio_format_select: Entity<SelectState<Vec<ChoiceItem>>>,
    proxy_mode_select: Entity<SelectState<Vec<ChoiceItem>>>,
    cookie_source_select: Entity<SelectState<Vec<ChoiceItem>>>,
    browser_select: Entity<SelectState<Vec<ChoiceItem>>>,

    // Inputs
    proxy_host_input: Entity<InputState>,
    proxy_port_input: Entity<InputState>,
    proxy_user_input: Entity<InputState>,
    proxy_pass_input: Entity<InputState>,
    custom_args_input: Entity<TextareaState>,
    fragments_input: Entity<InputState>,
    max_downloads_input: Entity<InputState>,
    video_filename_input: Entity<TextareaState>,
    audio_filename_input: Entity<TextareaState>,
    playlist_filename_input: Entity<TextareaState>,
    playlist_folder_input: Entity<TextareaState>,
    last_template_field: TemplateField,
    cookie_blocks: Vec<CookieBlockEntry>,

    // Global hotkey recorder
    hotkey_focus: FocusHandle,
    recording_hotkey: bool,

    // yt-dlp update / channel download & async binary probe
    updating_ytdlp: bool,
    picking_ytdlp: bool,
    ytdlp_update_status: Option<(String, bool)>,
    _subscriptions: Vec<Subscription>,
}

impl PrefsView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (cfg, tr) = {
            let st = state.read(cx);
            (st.config.clone(), st.translations.clone())
        };

        // ----- item lists -----
        let theme_items: Vec<ChoiceItem> = AVAILABLE_THEMES
            .iter()
            .map(|t| ChoiceItem {
                title: SharedString::from(t.label),
                value: t.id.to_string(),
            })
            .collect();
        let locale_items = LocaleChoices(SearchableVec::new(
            AVAILABLE_LOCALES.iter().map(LocaleChoice).collect::<Vec<_>>(),
        ));
        let codec_items = vec![
            choice("avc1", "H.264 (AVC)"),
            choice("av01", "AV1"),
            choice("vp9", "VP9"),
            choice("mp4v", "MPEG-4"),
        ];
        let audio_items = vec![
            choice("mp3", "MP3"),
            choice("aac", "AAC"),
            choice("m4a", "M4A"),
            choice("opus", "Opus"),
            choice("wav", "WAV"),
            choice("alac", "ALAC"),
            choice("flac", "FLAC"),
        ];
        let browser_items = vec![
            choice("chrome", "Chrome"),
            choice("firefox", "Firefox"),
            choice("brave", "Brave"),
            choice("edge", "Edge"),
            choice("chromium", "Chromium"),
            choice("safari", "Safari"),
            choice("vivaldi", "Vivaldi"),
            choice("opera", "Opera"),
        ];

        // ----- selects -----
        let theme_select = make_select(theme_items, &cfg.theme, window, cx);
        let locale_index = locale_items.position(&resolve_locale_code(&cfg.locale));
        let locale_select = cx.new(|cx| {
            SelectState::new(locale_items, locale_index, window, cx).searchable(true)
        });
        let zoom_select = make_select(zoom_items(), cfg.zoom_level.trim(), window, cx);
        let update_channel_select =
            make_select(update_channel_items(&tr), &cfg.update_channel, window, cx);
        let quality_select = make_select(
            quality_items(&tr),
            &cfg.preferred_video_quality.to_string(),
            window,
            cx,
        );
        let codec_select = make_select(codec_items, &cfg.preferred_video_codec, window, cx);
        let audio_format_select = make_select(audio_items, &cfg.preferred_audio_format, window, cx);
        let proxy_choice = selected_proxy_choice(&cfg);
        let proxy_mode_select = make_select(proxy_mode_items(&tr), &proxy_choice, window, cx);
        let cookie_source_val = match cfg.cookie_source.as_str() {
            "browser" => "browser",
            "netscape" | "file" => "netscape",
            _ => "none",
        };
        let cookie_source_select =
            make_select(cookie_items(&tr), cookie_source_val, window, cx);
        let browser_select = make_select(browser_items, &cfg.browser, window, cx);

        // ----- text inputs -----
        let parsed_proxy = parse_proxy_url(&cfg.proxy);
        let proxy_host_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("127.0.0.1");
            if !parsed_proxy.host.is_empty() {
                s.set_value(parsed_proxy.host, window, cx);
            }
            s
        });
        let proxy_port_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("8080");
            if !parsed_proxy.port.is_empty() {
                s.set_value(parsed_proxy.port, window, cx);
            }
            s
        });
        let proxy_user_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("username");
            if !parsed_proxy.username.is_empty() {
                s.set_value(parsed_proxy.username, window, cx);
            }
            s
        });
        let proxy_pass_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("password").masked(true);
            if !parsed_proxy.password.is_empty() {
                s.set_value(parsed_proxy.password, window, cx);
            }
            s
        });
        let custom_args_input = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx)
                .auto_grow(4, usize::MAX)
                .placeholder("--sponsorblock-remove all");
            if !cfg.custom_yt_dlp_args.is_empty() {
                s.set_value(cfg.custom_yt_dlp_args.clone(), window, cx);
            }
            s
        });
        let fragments_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("1");
            s.set_value(cfg.concurrent_fragments.to_string(), window, cx);
            s
        });
        let max_downloads_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("5");
            s.set_value(cfg.max_active_downloads.to_string(), window, cx);
            s
        });
        let video_filename_input = cx.new(|cx| {
            template_input_state(&cfg.filename_template_video, DEFAULT_VIDEO_TEMPLATE, window, cx)
        });
        let audio_filename_input = cx.new(|cx| {
            template_input_state(&cfg.filename_template_audio, DEFAULT_AUDIO_TEMPLATE, window, cx)
        });
        let playlist_filename_input = cx.new(|cx| {
            template_input_state(
                &cfg.filename_format,
                DEFAULT_PLAYLIST_FILENAME_TEMPLATE,
                window,
                cx,
            )
        });
        let playlist_folder_input = cx.new(|cx| {
            template_input_state(
                &cfg.foldername_format,
                DEFAULT_PLAYLIST_FOLDER_TEMPLATE,
                window,
                cx,
            )
        });
        let search_placeholder = tr.t_or("searchSettings", "Search settings...").to_string();
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(search_placeholder));

        // ----- cookie blocks -----
        let initial_blocks: Vec<CookieBlock> = if !cfg.netscape_cookie_blocks.is_empty() {
            cfg.netscape_cookie_blocks.clone()
        } else {
            vec![CookieBlock {
                id: next_block_id(),
                content: cfg.netscape_cookies.clone(),
            }]
        };
        let cookie_ph = tr
            .t_or("cookieBlockPlaceholder", "# Paste Netscape formatted cookies here")
            .to_string();

        // ----- subscriptions -----
        let mut subs = Vec::new();

        subs.push(cx.subscribe(&search_input, |this, entity, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.search_query = entity.read(cx).value().trim().to_lowercase();
                cx.notify();
            }
        }));

        subs.push(cx.subscribe(&theme_select, |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
            if let SelectEvent::Confirm(Some(val)) = ev {
                transition_theme(val, cx);
                this.state.update(cx, |st, _| {
                    st.config.theme = val.clone();
                    st.save();
                });
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(
            &locale_select,
            window,
            |this, _, ev: &SelectEvent<LocaleChoices>, window, cx| {
                if let SelectEvent::Confirm(Some(val)) = ev {
                    let tr = this.state.update(cx, |st, cx| {
                        st.set_locale(val);
                        st.sync_layout_direction(cx);
                        cx.emit(AppStateEvent::SyncTray);
                        st.translations.clone()
                    });
                    this.refresh_localized_controls(&tr, window, cx);
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &zoom_select,
            window,
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
                if let SelectEvent::Confirm(Some(val)) = ev {
                    let factor = this.state.update(cx, |st, _| {
                        st.config.zoom_level = val.clone();
                        st.save();
                        st.config.zoom_factor()
                    });
                    apply_zoom(factor, cx);
                    window.set_rem_size(px(16.0 * factor));
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe(
            &update_channel_select,
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
                if let SelectEvent::Confirm(Some(val)) = ev {
                    this.state.update(cx, |st, cx| {
                        if st.config.update_channel != *val {
                            st.config.update_channel = val.clone();
                            st.app_update_epoch = st.app_update_epoch.wrapping_add(1);
                            st.app_update = AppUpdateStatus::Idle;
                            st.save();
                            cx.notify();
                        }
                    });
                }
            },
        ));
        subs.push(cx.subscribe(&quality_select, |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
            if let SelectEvent::Confirm(Some(val)) = ev
                && let Ok(q) = val.parse::<u32>()
            {
                this.state.update(cx, |st, _| {
                    st.config.preferred_video_quality = q;
                    st.save();
                });
                cx.notify();
            }
        }));
        subs.push(cx.subscribe(&codec_select, |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
            if let SelectEvent::Confirm(Some(val)) = ev {
                this.state.update(cx, |st, _| {
                    st.config.preferred_video_codec = val.clone();
                    st.save();
                });
                cx.notify();
            }
        }));
        subs.push(cx.subscribe(
            &audio_format_select,
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
                if let SelectEvent::Confirm(Some(val)) = ev {
                    this.state.update(cx, |st, _| {
                        st.config.preferred_audio_format = val.clone();
                        st.save();
                    });
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe(
            &proxy_mode_select,
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
                if let SelectEvent::Confirm(Some(val)) = ev {
                    match val.as_str() {
                        "none" => {
                            this.state.update(cx, |st, _| {
                                st.config.proxy_mode = "none".into();
                                st.save();
                            });
                        }
                        "system" => {
                            this.state.update(cx, |st, _| {
                                st.config.proxy_mode = "system".into();
                                st.save();
                            });
                        }
                        _ => {
                            let url = this.build_proxy_from_inputs(val, cx);
                            this.state.update(cx, |st, _| {
                                st.config.proxy_mode = "custom".into();
                                st.config.proxy_type = val.clone();
                                st.config.proxy = url;
                                st.save();
                            });
                        }
                    }
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe(
            &cookie_source_select,
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
                if let SelectEvent::Confirm(Some(val)) = ev {
                    this.state.update(cx, |st, _| {
                        st.config.cookie_source = val.clone();
                        st.save();
                    });
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe(&browser_select, |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
            if let SelectEvent::Confirm(Some(val)) = ev {
                this.state.update(cx, |st, _| {
                    st.config.browser = val.clone();
                    st.save();
                });
                cx.notify();
            }
        }));

        for proxy_field in [
            &proxy_host_input,
            &proxy_port_input,
            &proxy_user_input,
            &proxy_pass_input,
        ] {
            subs.push(cx.subscribe(proxy_field, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change | InputEvent::Blur) {
                    this.sync_proxy_from_inputs(cx);
                }
            }));
        }

        subs.push(cx.subscribe(
            &custom_args_input,
            |this, entity, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change | InputEvent::Blur) {
                    let val = entity.read(cx).value().trim().to_string();
                    this.state.update(cx, |st, _| {
                        st.config.custom_yt_dlp_args = val;
                        st.save();
                    });
                }
            },
        ));
        subs.push(cx.subscribe(&fragments_input, |this, entity, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change | InputEvent::Blur) {
                let val = entity
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<u32>()
                    .unwrap_or(1)
                    .clamp(1, 16);
                this.state.update(cx, |st, _| {
                    st.config.concurrent_fragments = val;
                    st.save();
                });
            }
        }));
        subs.push(cx.subscribe(
            &max_downloads_input,
            |this, entity, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change | InputEvent::Blur) {
                    let val = entity
                        .read(cx)
                        .value()
                        .trim()
                        .parse::<usize>()
                        .unwrap_or(5)
                        .clamp(1, 32);
                    this.state.update(cx, |st, _| {
                        st.config.max_active_downloads = val;
                        st.save();
                    });
                }
            },
        ));

        let template_bindings = [
            (&video_filename_input, TemplateField::Video),
            (&audio_filename_input, TemplateField::Audio),
            (&playlist_filename_input, TemplateField::PlaylistFile),
            (&playlist_folder_input, TemplateField::PlaylistFolder),
        ];
        for (input, field) in template_bindings {
            subs.push(cx.subscribe(input, move |this, entity, ev: &InputEvent, cx| {
                match ev {
                    InputEvent::Focus => {
                        this.last_template_field = field;
                    }
                    InputEvent::Change | InputEvent::Blur => {
                        let val = entity.read(cx).value();
                        this.save_template_field(field, &val, cx);
                    }
                    _ => {}
                }
            }));
        }

        let hotkey_focus = cx.focus_handle();
        subs.push(cx.on_blur(&hotkey_focus, window, |this, _, cx| {
            if this.recording_hotkey {
                this.recording_hotkey = false;
                this.state.update(cx, |_, cx| {
                    cx.emit(AppStateEvent::SetHotkeyPaused(false));
                });
                cx.notify();
            }
        }));

        subs.push(cx.observe(&state, |_, _, cx| cx.notify()));
        let mut view = Self {
            state,
            active_tab: PrefsTab::General,
            tab_anim_epoch: 0,
            search_input,
            search_query: String::new(),
            theme_select,
            locale_select,
            zoom_select,
            update_channel_select,
            quality_select,
            codec_select,
            audio_format_select,
            proxy_mode_select,
            cookie_source_select,
            browser_select,
            proxy_host_input,
            proxy_port_input,
            proxy_user_input,
            proxy_pass_input,
            custom_args_input,
            fragments_input,
            max_downloads_input,
            video_filename_input,
            audio_filename_input,
            playlist_filename_input,
            playlist_folder_input,
            last_template_field: TemplateField::Video,
            cookie_blocks: Vec::new(),
            hotkey_focus,
            recording_hotkey: false,
            updating_ytdlp: false,
            picking_ytdlp: false,
            ytdlp_update_status: None,
            _subscriptions: subs,
        };

        for block in initial_blocks {
            view.push_cookie_block(block.id, &block.content, &cookie_ph, window, cx);
        }

        view
    }

    fn build_proxy_from_inputs(&self, protocol: &str, cx: &gpui_kit::App) -> String {
        build_proxy_url(&ParsedProxyUrl {
            protocol: protocol.to_string(),
            host: self.proxy_host_input.read(cx).value().to_string(),
            port: self.proxy_port_input.read(cx).value().to_string(),
            username: self.proxy_user_input.read(cx).value().to_string(),
            password: self.proxy_pass_input.read(cx).value().to_string(),
        })
    }

    fn sync_proxy_from_inputs(&mut self, cx: &mut Context<Self>) {
        let proto = self
            .proxy_mode_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "socks5".into());
        if matches!(proto.as_str(), "none" | "system") {
            return;
        }
        let url = self.build_proxy_from_inputs(&proto, cx);
        self.state.update(cx, |st, _| {
            st.config.proxy_mode = "custom".into();
            st.config.proxy_type = proto;
            st.config.proxy = url;
            st.save();
        });
    }

    fn template_input(&self, field: TemplateField) -> &Entity<TextareaState> {
        match field {
            TemplateField::Audio => &self.audio_filename_input,
            TemplateField::Video => &self.video_filename_input,
            TemplateField::PlaylistFile => &self.playlist_filename_input,
            TemplateField::PlaylistFolder => &self.playlist_folder_input,
        }
    }

    fn default_template_value(field: TemplateField) -> &'static str {
        match field {
            TemplateField::Audio => DEFAULT_AUDIO_TEMPLATE,
            TemplateField::Video => DEFAULT_VIDEO_TEMPLATE,
            TemplateField::PlaylistFile => DEFAULT_PLAYLIST_FILENAME_TEMPLATE,
            TemplateField::PlaylistFolder => DEFAULT_PLAYLIST_FOLDER_TEMPLATE,
        }
    }

    fn save_template_field(&self, field: TemplateField, raw: &str, cx: &mut Context<Self>) {
        let single_line = raw.replace(TEMPLATE_LINE_CONTROLS, "");
        let trimmed = single_line.trim();
        let next = if trimmed.is_empty() {
            Self::default_template_value(field).to_string()
        } else {
            trimmed.to_string()
        };
        self.state.update(cx, |st, _| {
            match field {
                TemplateField::Audio => st.config.filename_template_audio = next,
                TemplateField::Video => st.config.filename_template_video = next,
                TemplateField::PlaylistFile => st.config.filename_format = next,
                TemplateField::PlaylistFolder => st.config.foldername_format = next,
            }
            st.save();
        });
    }

    fn insert_template_tag(
        &mut self,
        tag: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.last_template_field;
        let input = self.template_input(field).clone();
        let val = input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.insert(tag, window, cx);
            s.value().to_string()
        });
        self.save_template_field(field, &val, cx);
    }

    fn apply_template_preset(
        &mut self,
        preset: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.last_template_field;
        let input = self.template_input(field).clone();
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.set_value(preset, window, cx);
        });
        self.save_template_field(field, preset, cx);
    }

    fn reset_template_field(
        &mut self,
        field: TemplateField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let def = Self::default_template_value(field);
        self.template_input(field)
            .update(cx, |s, cx| s.set_value(def, window, cx));
        self.save_template_field(field, def, cx);
    }

    fn push_cookie_block(
        &mut self,
        id: String,
        content: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ph = placeholder.to_string();
        let val = content.to_string();
        let input = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder(ph);
            if !val.is_empty() {
                s.set_value(val, window, cx);
            }
            s
        });
        let sub = cx.subscribe(&input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change | InputEvent::Blur) {
                this.sync_cookie_blocks(cx);
                cx.notify();
            }
        });
        self.cookie_blocks.push(CookieBlockEntry {
            id,
            input,
            _sub: sub,
        });
    }

    fn sync_cookie_blocks(&self, cx: &mut Context<Self>) {
        let blocks: Vec<CookieBlock> = self
            .cookie_blocks
            .iter()
            .map(|b| CookieBlock {
                id: b.id.clone(),
                content: b.input.read(cx).value().to_string(),
            })
            .collect();
        let combined = blocks
            .iter()
            .map(|b| b.content.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        self.state.update(cx, |st, _| {
            st.config.netscape_cookie_blocks = blocks;
            st.config.netscape_cookies = combined;
            st.save();
        });
    }

    fn add_cookie_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ph = self
            .state
            .read(cx)
            .translations
            .t_or("cookieBlockPlaceholder", "# Paste Netscape formatted cookies here")
            .to_string();
        self.push_cookie_block(next_block_id(), "", &ph, window, cx);
        self.sync_cookie_blocks(cx);
        cx.notify();
    }

    fn remove_cookie_block(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.cookie_blocks.len() {
            return;
        }
        self.cookie_blocks.remove(index);
        if self.cookie_blocks.is_empty() {
            let ph = self
                .state
                .read(cx)
                .translations
                .t_or("cookieBlockPlaceholder", "# Paste Netscape formatted cookies here")
                .to_string();
            self.push_cookie_block(next_block_id(), "", &ph, window, cx);
        }
        self.sync_cookie_blocks(cx);
        cx.notify();
    }

    fn handle_hotkey_key_down(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        if !self.recording_hotkey {
            return;
        }
        let key = ev.keystroke.key.as_str();
        if key == "escape" {
            self.recording_hotkey = false;
            self.state.update(cx, |_, cx| {
                cx.emit(AppStateEvent::SetHotkeyPaused(false));
            });
            cx.notify();
            return;
        }
        if matches!(
            key,
            "control" | "alt" | "shift" | "platform" | "meta" | "super"
        ) {
            return;
        }

        let mods = &ev.keystroke.modifiers;
        let mut parts: Vec<String> = Vec::new();
        if mods.control {
            parts.push("Ctrl".into());
        }
        if mods.alt {
            parts.push("Alt".into());
        }
        if mods.shift {
            parts.push("Shift".into());
        }
        if mods.platform {
            parts.push(if cfg!(target_os = "macos") {
                "Cmd".into()
            } else {
                "Super".into()
            });
        }

        let mapped = match key {
            "space" => "Space".to_string(),
            "up" => "Up".to_string(),
            "down" => "Down".to_string(),
            "left" => "Left".to_string(),
            "right" => "Right".to_string(),
            "enter" => "Return".to_string(),
            "delete" => "Delete".to_string(),
            "backspace" => "Backspace".to_string(),
            "tab" => "Tab".to_string(),
            "home" => "Home".to_string(),
            "end" => "End".to_string(),
            "pageup" => "PageUp".to_string(),
            "pagedown" => "PageDown".to_string(),
            "insert" => "Insert".to_string(),
            "+" => "Plus".to_string(),
            other if other.len() == 1 => other.to_uppercase(),
            other if other.starts_with('f') && other[1..].chars().all(|c| c.is_ascii_digit()) => {
                other.to_uppercase()
            }
            other => other.to_string(),
        };
        let is_f_key =
            mapped.starts_with('F') && mapped.len() > 1 && mapped[1..].chars().all(|c| c.is_ascii_digit());
        if !is_f_key && parts.is_empty() {
            return;
        }
        parts.push(mapped);
        let accelerator = parts.join("+");
        self.recording_hotkey = false;
        self.state.update(cx, |st, cx| {
            st.config.global_hotkey_accelerator = accelerator;
            st.save();
            cx.emit(AppStateEvent::SetHotkeyPaused(false));
        });
        cx.notify();
    }

    fn app_update_row(&self, tr: &Translations, cx: &mut Context<Self>) -> gpui_kit::Div {
        let st = self.state.read(cx);
        let status = &st.app_update;
        let offer = status.offer();
        let phase = match status {
            AppUpdateStatus::Idle => String::new(),
            AppUpdateStatus::Checking => tr
                .t_or("checkingForUpdates", "Checking for updates…")
                .into(),
            AppUpdateStatus::UpToDate => tr.t_or("upToDate", "You're on the latest version").into(),
            AppUpdateStatus::Available(offer) => {
                format!(
                    "{} · v{}",
                    tr.t_or("updateAvailable", "Update available"),
                    offer.release.version
                )
            }
            AppUpdateStatus::Downloading(_, percent) => {
                format!(
                    "{} · {percent}%",
                    tr.t_or("downloadingUpdate", "Downloading update")
                )
            }
            AppUpdateStatus::Ready(_, _) => tr
                .t_or(
                    "updateDownloadedReady",
                    "Update downloaded and ready to install",
                )
                .into(),
            AppUpdateStatus::Error(error) => {
                format!(
                    "{} ({error})",
                    tr.t_or("appUpdateFailed", "App update failed")
                )
            }
        };
        let is_error = matches!(status, AppUpdateStatus::Error(_));
        let can_download =
            matches!(status, AppUpdateStatus::Available(offer) if offer.can_install());
        let ready = matches!(status, AppUpdateStatus::Ready(..));
        let busy = status.busy();
        let fallback = matches!(status, AppUpdateStatus::Available(offer) if !offer.can_install());
        let release_link = offer.map(|offer| offer.release.url());
        let notes = offer
            .and_then(|offer| offer.release.notes.as_deref())
            .filter(|notes| !notes.trim().is_empty());
        let theme = cx.theme();
        let phase_color = if is_error {
            theme.danger
        } else {
            theme.muted_foreground
        };
        let check_label = tr.t_or("checkForUpdates", "Check for updates");
        let fallback_message = if cfg!(target_os = "macos") {
            tr.t("appUpdateMacManual")
        } else {
            tr.t_or("appUpdateManual", "Use your package manager or download the update from GitHub.")
        };
        let details = v_flex()
            .gap_1()
            .when(!phase.is_empty(), |details| {
                details.child(
                    div()
                        .text_sm()
                        .text_color(phase_color)
                        .whitespace_normal()
                        .child(phase),
                )
            })
            .when(fallback, |details| {
                details.child(
                    div()
                        .text_sm()
                        .text_color(phase_color)
                        .whitespace_normal()
                    .child(fallback_message.to_owned()),
                )
            })
            .when_some(notes, |details, notes| {
                details.child(
                    updater::release_notes_markdown("pref-app-update-notes", notes)
                        .text_sm()
                        .text_color(phase_color)
                        .whitespace_normal()
                        .max_lines(5),
                )
            })
            .when_some(release_link, |details, url| {
                details.child(
                    Button::new("pref-open-app-release")
                        .cursor_pointer()
                        .link()
                        .with_size(Size::XSmall)
                        .icon(IconName::ExternalLink)
                        .label(if fallback {
                            tr.t_or("downloadInBrowser", "Download in Browser")
                                .to_owned()
                        } else {
                            tr.t_or("releaseNotes", "Release Notes").to_owned()
                        })
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            });
        let controls = h_flex_dir(cx)
            .flex_wrap()
            .gap_2()
            .id("pref-check-updates")
            .test_support()
            .child(
                Button::new("pref-check-updates-btn")
                    .cursor_pointer()
                    .outline()
                    .with_size(Size::Small)
                    .when(busy, |control| {
                        control.disabled(true).cursor_default()
                    })
                    .label(check_label.to_owned())
                    .on_click(cx.listener(|this, _, _, cx| updater::check(&this.state, cx))),
            )
            .when(can_download, |row| {
                row.child(
                    Button::new("pref-download-app-update")
                        .cursor_pointer()
                        .primary()
                        .with_size(Size::Small)
                        .label(tr.t_or("appDownloadUpdate", "Download update").to_owned())
                        .on_click(cx.listener(|this, _, _, cx| updater::download(&this.state, cx))),
                )
            })
            .when(ready, |row| {
                row.child(
                    Button::new("pref-install-app-update")
                        .cursor_pointer()
                        .primary()
                        .with_size(Size::Small)
                        .label(tr.t_or("restartAndInstall", "Restart & Install").to_owned())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state
                                .update(cx, |_, cx| cx.emit(AppStateEvent::InstallAppUpdate));
                        })),
                )
            });
        setting_row(check_label, details, controls, cx)
    }

    fn refresh_localized_controls(
        &self,
        tr: &Translations,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search_ph = tr.t_or("searchSettings", "Search settings...").to_string();
        self.search_input
            .update(cx, |s, cx| s.set_placeholder(search_ph, window, cx));

        let cookie_ph = tr
            .t_or("cookieBlockPlaceholder", "# Paste Netscape formatted cookies here")
            .to_string();
        for block in &self.cookie_blocks {
            let ph = cookie_ph.clone();
            block
                .input
                .update(cx, |s, cx| s.set_placeholder(ph, window, cx));
        }

        self.update_channel_select
            .update(cx, |s, cx| s.set_items(update_channel_items(tr), window, cx));
        self.quality_select
            .update(cx, |s, cx| s.set_items(quality_items(tr), window, cx));
        self.proxy_mode_select
            .update(cx, |s, cx| s.set_items(proxy_mode_items(tr), window, cx));
        self.cookie_source_select
            .update(cx, |s, cx| s.set_items(cookie_items(tr), window, cx));
    }

    fn pick_download_folder(&mut self, cx: &mut Context<Self>) {
        let prompt = self
            .state
            .read(cx)
            .translations
            .t_or("selectDownloadLocation", "Select Download Location")
            .to_string();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = this.update(cx, |view, cx| {
                    view.state.update(cx, |st, _| {
                        st.config.download_path = dir.to_string_lossy().into_owned();
                        st.save();
                    });
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn switch_ytdlp_channel(&mut self, channel: &str, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if self.updating_ytdlp
            || self.picking_ytdlp
            || state.probing_binaries
            || state.config.normalized_ytdlp_source() != "bundled"
            || std::env::var_os("YTDOWNLOADER_YTDLP_PATH").is_some()
        {
            return;
        }
        let Some(permit) = state.ytdlp_update.try_begin() else {
            return;
        };
        self.updating_ytdlp = true;
        let proxy = state.proxy_policy.clone();
        let msg = state
            .translations
            .t_or("downloadingNecessaryFiles", "Downloading necessary files")
            .to_string();
        self.ytdlp_update_status = Some((format!("{msg} ({channel})..."), false));
        cx.notify();

        let state = self.state.clone();
        state.update(cx, |_, cx| cx.notify());
        let channel = channel.to_string();
        let download_channel = channel.clone();
        let task = cx.background_executor().spawn(async move {
            let result = download_ytdlp_for_channel_with_proxy(&download_channel, &proxy, |_| {});
            (result, permit)
        });

        cx.spawn(async move |this, cx| {
            let (res, permit) = task.await;
            if let Ok(path) = &res {
                state.update(cx, |st, _| {
                    st.config.ytdlp_channel = channel;
                    st.config.ytdlp_path = path.to_string_lossy().into_owned();
                    st.save();
                });
                cx.update(|cx| AppState::probe_binaries_async(&state, None, cx));
            }
            let _ = this.update(cx, |view, cx| {
                view.updating_ytdlp = false;
                view.ytdlp_update_status = Some(match res {
                    Ok(path) => (path.display().to_string(), false),
                    Err(err) => (err, true),
                });
                cx.notify();
            });
            state.update(cx, |_, cx| permit.finish(cx));
        })
        .detach();
    }

    fn run_ytdlp_update(&mut self, cx: &mut Context<Self>) {
        let st = self.state.read(cx);
        if self.updating_ytdlp
            || self.picking_ytdlp
            || st.probing_binaries
            || st.ytdlp_update.is_running()
        {
            return;
        }
        if let Some(error) = st.missing_ytdlp_source_error() {
            self.ytdlp_update_status = Some((error, true));
            cx.notify();
            return;
        }
        let Some(permit) = st.ytdlp_update.try_begin() else {
            return;
        };
        self.updating_ytdlp = true;
        let (binaries, channel, proxy, status_msg, managed) = {
            let tr = &st.translations;
            let msg = if st.binaries.yt_dlp.is_some() {
                tr.t_or("updatingYtdlp", "Updating yt-dlp").to_string()
            } else {
                tr.t_or("downloadingNecessaryFiles", "Downloading necessary files")
                    .to_string()
            };
            let managed = st.binaries.yt_dlp.as_ref().is_some_and(|path| {
                ytdlp_is_managed(
                    path,
                    &st.config.ytdlp_source,
                    std::env::var_os("YTDOWNLOADER_YTDLP_PATH").is_some(),
                )
            });
            (
                st.binaries.clone(),
                st.config.ytdlp_channel.clone(),
                st.proxy_policy.clone(),
                msg,
                managed,
            )
        };
        self.ytdlp_update_status = Some((status_msg, false));
        cx.notify();

        let state = self.state.clone();
        state.update(cx, |_, cx| cx.notify());
        let task = cx.background_executor().spawn(async move {
            let result = if binaries.yt_dlp.is_some() {
                match auto_update_ytdlp(&binaries, &channel, managed, |_| {}) {
                    Ok(outcome) if outcome.succeeded => Ok(outcome.message),
                    Ok(outcome) => Err(outcome.message),
                    Err(err) => Err(err),
                }
            } else {
                download_ytdlp_for_channel_with_proxy(&channel, &proxy, |_| {})
                    .map(|p| p.display().to_string())
            };
            (result, permit)
        });

        cx.spawn(async move |this, cx| {
            let (res, permit) = task.await;
            if res.is_ok() {
                cx.update(|cx| AppState::probe_binaries_async(&state, None, cx));
            }
            let _ = this.update(cx, |view, cx| {
                view.updating_ytdlp = false;
                view.ytdlp_update_status = Some(match res {
                    Ok(msg) => (msg, false),
                    Err(err) => (err, true),
                });
                cx.notify();
            });
            state.update(cx, |_, cx| permit.finish(cx));
        })
        .detach();
    }

    fn pick_ytdlp_binary(&mut self, cx: &mut Context<Self>) {
        if self.picking_ytdlp || self.updating_ytdlp {
            return;
        }
        self.picking_ytdlp = true;
        cx.notify();
        let prompt = self
            .state
            .read(cx)
            .translations
            .t_or("locateBinary", "Browse for yt-dlp...")
            .to_string();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let Some(file) = picked else {
                let _ = this.update(cx, |view, cx| {
                    view.picking_ytdlp = false;
                    cx.notify();
                });
                return;
            };
            let check_path = file.clone();
            let valid = cx
                .background_executor()
                .spawn(async move { validated_ytdlp_version(&check_path).is_some() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.picking_ytdlp = false;
                if valid {
                    view.state.update(cx, |st, _| {
                        st.config.ytdlp_source = "custom".into();
                        st.config.ytdlp_custom_path = file.to_string_lossy().into_owned();
                        st.config.ytdlp_path = file.to_string_lossy().into_owned();
                        st.save();
                    });
                    view.ytdlp_update_status = None;
                    AppState::probe_binaries_async(&view.state, None, cx);
                    view.state.update(cx, |_, cx| {
                        cx.emit(AppStateEvent::YtDlpSourceChanged);
                    });
                } else {
                    let msg = view
                        .state
                        .read(cx)
                        .translations
                        .t_or(
                            "invalidBinarySelected",
                            "The selected file is not a valid yt-dlp binary. Please choose a valid yt-dlp executable.",
                        )
                        .to_string();
                    view.ytdlp_update_status = Some((msg, true));
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// Whether a setting with the given search tags or localized text should be visible.
    fn matches_search(&self, tags: &str, localized: &str) -> bool {
        if self.search_query.is_empty() {
            return true;
        }
        tags.to_lowercase().contains(&self.search_query)
            || localized.to_lowercase().contains(&self.search_query)
    }

    /// Whether a tab (or cross-tab search mode) should show the given tab's content.
    fn show_tab(&self, tab: PrefsTab) -> bool {
        if !self.search_query.is_empty() {
            return true;
        }
        self.active_tab == tab
    }
}

/// Snapshot of the detected dependency binaries used by the Dependencies tab.
struct DependencyInfo {
    yt_path: String,
    yt_ver: String,
    ff_path: String,
    ff_ver: String,
    fp_ver: String,
    js_runtime: Option<String>,
    js_ver: String,
    has_ytdlp: bool,
}

impl Render for PrefsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keep this select in sync when the theme changes in the sidebar picker.
        let cur_theme = self.state.read(cx).config.theme.clone();
        let selected = self.theme_select.read(cx).selected_value().cloned();
        let stale = selected
            .as_deref()
            .is_none_or(|v| !v.eq_ignore_ascii_case(&cur_theme));
        let pos = AVAILABLE_THEMES
            .iter()
            .position(|t| t.id.eq_ignore_ascii_case(&cur_theme));
        if let Some(pos) = pos.filter(|_| stale) {
            self.theme_select.update(cx, |sel, cx| {
                sel.set_selected_index(Some(IndexPath::default().row(pos)), window, cx);
            });
        }
        let theme = cx.theme().clone();
        let (cfg, detected_proxy, tr) = {
            let st = self.state.read(cx);
            (st.config.clone(), st.proxy_url(), st.translations.clone())
        };
        let searching = !self.search_query.is_empty();
        let animate_tab = !searching && self.tab_anim_epoch != 0;

        v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .text_color(theme.foreground)
            .text_start(cx)
            .child(self.render_header(&theme, searching, &tr, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .size_full()
                            .p_5()
                            .pt_8()
                            .items_center()
                            .gap_5()
                            .when(self.show_tab(PrefsTab::General), |root| {
                                self.render_general_tab(root, &cfg, &tr, &theme, cx)
                            })
                            .when(self.show_tab(PrefsTab::Media), |root| {
                                self.render_media_tab(root, &cfg, &tr, cx)
                            })
                            .when(self.show_tab(PrefsTab::Advanced), |root| {
                                self.render_advanced_tab(
                                    root,
                                    &cfg,
                                    &tr,
                                    &theme,
                                    detected_proxy.as_deref(),
                                    cx,
                                )
                            })
                            .when(self.show_tab(PrefsTab::Dependencies), |root| {
                                self.render_dependencies_tab(root, &cfg, &tr, &theme, cx)
                            })
                            .smooth_y_scrollbar()
                            .wheel_line_height(px(24.))
                            .with_animation(
                                ElementId::NamedInteger(
                                    "prefs-tab-fade".into(),
                                    self.tab_anim_epoch,
                                ),
                                Animation::new(Duration::from_millis(180))
                                    .with_easing(|t| 1.0 - (1.0 - t).powi(3)),
                                move |content, t| {
                                    content.when(animate_tab, |el| el.opacity(0.35 + 0.65 * t))
                                },
                            ),
                    ),
            )
    }
}

impl PrefsView {
    // ── Header ──────────────────────────────────────────────────────────────

    fn render_header(
        &self,
        theme: &Theme,
        searching: bool,
        tr: &Translations,
        cx: &mut Context<Self>,
    ) -> Div {
        let inactive_fg = theme.muted_foreground;
        let material = material_style(cx);
        let active_fg = if material { theme.ring } else { theme.primary };
        let border = theme.border;

        v_flex()
            .w_full()
            .p_4()
            .pb_0()
            .gap_3()
            .child(
                h_flex_dir(cx)
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w_full()
                            .max_w(rems(20.))
                            .min_w_0()
                            .child(
                                Input::new(&self.search_input)
                                    .when(!material, |input| input.rounded_full())
                                    .bg(theme.secondary)
                                    .cleanable(true)
                                    .prefix(IconName::Search),
                            ),
                    ),
            )
            .child(
                h_flex_dir(cx)
                    .w_full()
                    .gap_1()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(border)
                    .children(PrefsTab::ALL.map(|tab| {
                        let is_active = !searching && self.active_tab == tab;
                        div()
                            .id(SharedString::from(format!("prefs-tab-{}", tab.id())))
                            .test_support()
                            .cursor_pointer()
                            .px_3()
                            .py_2()
                            .border_b_2()
                            .border_color(border.opacity(0.))
                            .text_base()
                            .font_medium()
                            .when(is_active, |d| {
                                d.border_color(active_fg)
                                    .text_color(active_fg)
                                    .font_semibold()
                            })
                            .when(!is_active, |d| {
                                d.text_color(inactive_fg).hover(|s| s.bg(theme.secondary))
                            })
                            .when(searching, |d| d.opacity(0.5))
                            .child(tab.label(tr))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.active_tab != tab {
                                    this.active_tab = tab;
                                    this.tab_anim_epoch = this.tab_anim_epoch.wrapping_add(1);
                                    cx.notify();
                                }
                            }))
                    })),
            )
    }

    // ── General tab ─────────────────────────────────────────────────────────

    fn render_general_tab(
        &self,
        root: Div,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let searching = !self.search_query.is_empty();
        let mut rows: Vec<Div> = Vec::new();

        if let Some(row) = self.general_download_location_row(cfg, tr, theme, cx) {
            rows.push(row);
        }
        if let Some(row) = self.general_config_file_row(tr, theme, cx) {
            rows.push(row);
        }
        if let Some(row) = self.general_language_row(tr, cx) {
            rows.push(row);
        }
        if let Some(row) = self.general_theme_row(tr, cx) {
            rows.push(row);
        }
        if let Some(row) = self.general_zoom_row(tr, theme, cx) {
            rows.push(row);
        }
        if let Some(row) = self.general_max_downloads_row(tr, cx) {
            rows.push(row);
        }
        if let Some(row) = self.general_fragments_row(tr, theme, cx) {
            rows.push(row);
        }
        if let Some(row) = self.general_tray_row(cfg, tr, cx) {
            rows.push(row);
        }
        if let Some(row) = self.general_auto_scroll_row(cfg, tr, theme, cx) {
            rows.push(row);
        }
        if let Some(row) = self.general_hotkey_row(cfg, tr, theme, cx) {
            rows.push(row);
        }

        let mut out = root;
        if !rows.is_empty() {
            let title = if searching {
                PrefsTab::General.label(tr)
            } else {
                String::new()
            };
            out = out.child(setting_cards(&title, rows, cx));
        }
        if let Some(card) = self.render_updates_card(cfg, tr, theme, cx) {
            out = out.child(card);
        }
        out
    }

    fn general_download_location_row(
        &self,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or("downloadLocation", "Download location");
        if !self.matches_search("download location folder browse path", label) {
            return None;
        }
        let current = tr.t_or("currentDownloadLocation", "Current download location");
        let button = tr.t_or("selectDownloadLocation", "Select Download Location");
        Some(
            section_card(label, cx)
                .child(div().w_full().border_t_1().border_color(theme.border))
                .child(setting_row(
                    current.trim(),
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .font_family("JetBrains Mono")
                        .whitespace_normal()
                        .child(cfg.download_path.clone()),
                    Button::new("pref-pick-dir")
                        .cursor_pointer()
                        .icon(IconName::FolderOpen)
                        .label(button.to_string())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pick_download_folder(cx);
                        })),
                    cx,
                )),
        )
    }

    fn general_config_file_row(
        &self,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or("configLocation", "Config file location");
        if !self.matches_search(
            "open config file folder directory settings path userData ytdownloader.json",
            label,
        ) {
            return None;
        }
        let open_label = tr.t_or("openConfigFile", "Open Config File");
        let path = config_file_path();
        let path_display = path.display().to_string();
        Some(setting_row(
            label,
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .font_family("JetBrains Mono")
                .whitespace_normal()
                .child(path_display),
            div().id("pref-open-config-file").test_support().child(
                Button::new("pref-open-config-file-btn")
                    .cursor_pointer()
                    .outline()
                    .with_size(Size::Small)
                    .icon(LucideIcon::FileText)
                    .label(open_label.to_string())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let state = this.state.read(cx);
                        let config = state.config.clone();
                        let error_label = state
                            .translations
                            .t_or("openConfigFileError", "Could not open the config file")
                            .to_string();
                        let path = path.clone();
                        let task = cx.background_executor().spawn(async move {
                            config.ensure_file_at(&path)?;
                            if let Err(open_err) = open::that_detached(&path) {
                                ytdownloader_core::ytdlp::reveal_in_file_manager(&path)
                                    .map_err(|_| open_err)?;
                            }
                            Ok::<(), std::io::Error>(())
                        });
                        cx.spawn_in(window, async move |_, cx| {
                            if let Err(err) = task.await {
                                let _ = cx.update(|window, cx| {
                                    window.push_notification(
                                        Notification::new()
                                            .with_type(NotificationType::Error)
                                            .title(error_label)
                                            .message(err.to_string()),
                                        cx,
                                    );
                                });
                            }
                        })
                        .detach();
                    })),
            ),
            cx,
        ))
    }

    fn general_language_row(
        &self,
        tr: &Translations,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or("selectLanguage", "Select Language");
        if !self.matches_search("language locale translation ui", label) {
            return None;
        }
        Some(setting_row(
            label,
            div(),
            div().w(px(220.)).child(
                Select::new(&self.locale_select)
                    .accessibility_label(label.to_string())
                    .menu_width(rems(17.5))
                    .menu_max_h(rems(17.))
                    .cursor_pointer(),
            ),
            cx,
        ))
    }

    fn general_theme_row(
        &self,
        tr: &Translations,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or("theme", "Theme");
        if !self.matches_search(
            "theme color appearance dark light frappe onedark matrix github latte solarized gruvbox",
            label,
        ) {
            return None;
        }
        Some(setting_row(
            label,
            div(),
            div()
                .w(px(220.))
                .child(Select::new(&self.theme_select).cursor_pointer()),
            cx,
        ))
    }

    fn general_zoom_row(
        &self,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or("zoomLevel", "UI Zoom");
        let subtitle = tr.t_or("zoomLevelSubtitle", "Adjust the interface scale");
        if !self.matches_search(
            "zoom scale interface ui size font",
            &format!("{label} {subtitle}"),
        ) {
            return None;
        }
        Some(setting_row(
            label,
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(subtitle.to_string()),
            div()
                .id("pref-zoom-select")
                .test_support()
                .w(px(220.))
                .child(Select::new(&self.zoom_select).cursor_pointer()),
            cx,
        ))
    }

    fn general_max_downloads_row(
        &self,
        tr: &Translations,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or(
            "maxActiveDownloads",
            "Maximum number of active downloads",
        );
        if !self.matches_search(
            "max concurrent downloads parallel queue workers active",
            label,
        ) {
            return None;
        }
        Some(setting_row(
            label,
            div(),
            div()
                .w(px(120.))
                .child(Input::new(&self.max_downloads_input)),
            cx,
        ))
    }

    fn general_fragments_row(
        &self,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or(
            "concurrentFragments",
            "Concurrent fragments (download acceleration)",
        );
        let subtitle = tr.t_or(
            "concurrentFragmentsSubtitle",
            "Number of simultaneous connection streams per video (default: 1)",
        );
        if !self.matches_search(
            "concurrent fragments parallel dash hls streams",
            &format!("{label} {subtitle}"),
        ) {
            return None;
        }
        Some(setting_row(
            label,
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .whitespace_normal()
                .child(subtitle.to_string()),
            div()
                .w(px(120.))
                .child(Input::new(&self.fragments_input)),
            cx,
        ))
    }

    fn general_tray_row(
        &self,
        cfg: &AppConfig,
        tr: &Translations,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or("closeAppToTray", "Close app to system tray");
        if !self.matches_search("close system tray minimize", label) {
            return None;
        }
        Some(setting_row(
            label,
            div(),
            div().id("pref-close-tray").test_support().child(
                Switch::new("pref-close-tray-sw")
                    .cursor_pointer()
                    .checked(cfg.close_to_tray)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.state.update(cx, |st, cx| {
                            st.config.close_to_tray = *checked;
                            st.save();
                            cx.emit(AppStateEvent::SyncTray);
                        });
                        cx.notify();
                    })),
            ),
            cx,
        ))
    }

    fn general_auto_scroll_row(
        &self,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or("autoScrollDownloads", "Auto-scroll downloads");
        let subtitle = tr.t_or(
            "autoScrollSubtitle",
            "Automatically scroll to follow items currently downloading",
        );
        if !self.matches_search(
            "auto scroll downloads list follow",
            &format!("{label} {subtitle}"),
        ) {
            return None;
        }
        Some(setting_row(
            label,
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .whitespace_normal()
                .child(subtitle.to_string()),
            div().id("pref-auto-scroll").test_support().child(
                Switch::new("pref-auto-scroll-sw")
                    .cursor_pointer()
                    .checked(cfg.auto_scroll_downloads)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.state.update(cx, |st, _| {
                            st.config.auto_scroll_downloads = *checked;
                            st.save();
                        });
                        cx.notify();
                    })),
            ),
            cx,
        ))
    }

    fn general_hotkey_row(
        &self,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or("globalHotkeyEnabled", "Enable global hotkey");
        let subtitle = tr.t_or(
            "globalHotkeyDesc",
            "Brings the app to focus and pastes your clipboard URL",
        );
        if !self.matches_search(
            "global hotkey shortcut keyboard paste focus",
            &format!("{label} {subtitle}"),
        ) {
            return None;
        }
        let shortcut_label = tr.t_or("customizeHotkey", "Shortcut");
        let rec_text = if self.recording_hotkey {
            tr.t_or("hotkeyRecording", "Press keys...").to_string()
        } else if cfg.global_hotkey_accelerator.is_empty() {
            tr.t_or("hotkeyClickToRecord", "Click to record")
                .to_string()
        } else {
            cfg.global_hotkey_accelerator.clone()
        };
        let rec_border = if self.recording_hotkey {
            theme.primary
        } else {
            theme.border
        };
        Some(
            v_flex()
                .w_full()
                .rounded(theme.radius_lg)
                .gap_4()
                .child(
                    setting_row(
                        label,
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .whitespace_normal()
                            .child(subtitle.to_string()),
                        div().id("pref-global-hotkey").test_support().child(
                            Switch::new("pref-global-hotkey-sw")
                                .cursor_pointer()
                                .checked(cfg.global_hotkey_enabled)
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.state.update(cx, |st, cx| {
                                        st.config.global_hotkey_enabled = *checked;
                                        st.save();
                                        cx.emit(AppStateEvent::SyncHotkey);
                                    });
                                    cx.notify();
                                })),
                        ),
                        cx,
                    )
                    .p_0(),
                )
                .child(
                    setting_row(
                        shortcut_label,
                        div(),
                        div()
                            .id("pref-hotkey-recorder")
                            .test_support()
                            .track_focus(&self.hotkey_focus)
                            .cursor_pointer()
                            .px_3()
                            .py_1p5()
                            .min_w(px(150.))
                            .rounded(theme.radius)
                            .border_1()
                            .border_color(rec_border)
                            .text_sm()
                            .font_medium()
                            .text_center()
                            .child(rec_text)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.recording_hotkey = true;
                                this.hotkey_focus.focus(window, cx);
                                this.state.update(cx, |_, cx| {
                                    cx.emit(AppStateEvent::SetHotkeyPaused(true));
                                });
                                cx.notify();
                            }))
                            .on_key_down(cx.listener(
                                |this, ev: &KeyDownEvent, _, cx| {
                                    this.handle_hotkey_key_down(ev, cx);
                                },
                            )),
                        cx,
                    )
                    .p_0()
                    .pt_3()
                    .rounded_none()
                    .border_t_1()
                    .border_color(theme.border.opacity(0.4)),
                ),
        )
    }

    fn render_updates_card(
        &self,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let header = tr.t_or("updates", "Updates");
        let auto_update_label = tr.t_or("disableAutoUpdates", "Disable auto updates");
        let auto_update_sub = tr.t_or(
            "updatesSubtitle",
            "Automatically check for updates on startup",
        );
        let channel_label = tr.t_or("updateChannel", "Update channel");
        let channel_sub = tr.t_or(
            "updateChannelSubtitle",
            "Choose between tested stable releases or early beta builds",
        );
        let check_label = tr.t_or("checkForUpdates", "Check for updates");

        let mut rows: Vec<AnyElement> = Vec::new();
        if self.matches_search(
            "updates auto disable startup",
            &format!("{header} {auto_update_label} {auto_update_sub}"),
        ) {
            rows.push(
                setting_row(
                    auto_update_label,
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .whitespace_normal()
                        .child(auto_update_sub.to_string()),
                    div()
                        .id("pref-auto-update-disabled")
                        .test_support()
                        .child(
                            Switch::new("pref-auto-update-disabled-sw")
                                .cursor_pointer()
                                .checked(!cfg.auto_update)
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.state.update(cx, |st, _| {
                                        st.config.auto_update = !*checked;
                                        st.save();
                                    });
                                    cx.notify();
                                })),
                        ),
                    cx,
                )
                .into_any_element(),
            );
        }
        if self.matches_search(
            "updates channel stable beta prerelease",
            &format!("{header} {channel_label} {channel_sub}"),
        ) {
            rows.push(
                setting_row(
                    channel_label,
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .whitespace_normal()
                        .child(channel_sub.to_string()),
                    div()
                        .id("pref-update-channel")
                        .test_support()
                        .w(px(220.))
                        .child(Select::new(&self.update_channel_select).cursor_pointer()),
                    cx,
                )
                .into_any_element(),
            );
        }
        if self.matches_search(
            "updates check version release",
            &format!("{header} {check_label}"),
        ) {
            rows.push(self.app_update_row(tr, cx).into_any_element());
        }

        if rows.is_empty() {
            None
        } else {
            Some(section_card(header, cx).children(rows))
        }
    }

    // ── Media tab ───────────────────────────────────────────────────────────

    fn render_media_tab(
        &self,
        root: Div,
        cfg: &AppConfig,
        tr: &Translations,
        cx: &mut Context<Self>,
    ) -> Div {
        let searching = !self.search_query.is_empty();
        let mut rows: Vec<Div> = Vec::new();

        let quality_label = tr.t_or("preferredVideoQuality", "Preferred video quality");
        if self.matches_search(
            "preferred video quality resolution 144 240 360 480 720 1080 1440 4k 8k",
            quality_label,
        ) {
            rows.push(setting_row(
                quality_label,
                div(),
                div()
                    .w(px(220.))
                    .child(Select::new(&self.quality_select).cursor_pointer()),
                cx,
            ));
        }

        let codec_label = tr.t_or("preferredVideoCodec", "Preferred video codec");
        if self.matches_search("preferred video codec h264 vp9 av1 mpeg avc", codec_label) {
            rows.push(setting_row(
                codec_label,
                div(),
                div()
                    .w(px(220.))
                    .child(Select::new(&self.codec_select).cursor_pointer()),
                cx,
            ));
        }

        let audio_label = tr.t_or("preferredAudioFormat", "Preferred audio format");
        if self.matches_search(
            "preferred audio format mp3 aac m4a opus wav alac flac",
            audio_label,
        ) {
            rows.push(setting_row(
                audio_label,
                div(),
                div()
                    .w(px(220.))
                    .child(Select::new(&self.audio_format_select).cursor_pointer()),
                cx,
            ));
        }

        let more_label = tr.t_or("showMoreFormatOptions", "Show more format options");
        if self.matches_search("show more formats webm vp9 av1 bitrates", more_label) {
            rows.push(setting_row(
                more_label,
                div(),
                Switch::new("pref-show-more")
                    .cursor_pointer()
                    .checked(cfg.show_more_formats)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.state.update(cx, |st, _| {
                            st.config.show_more_formats = *checked;
                            st.save();
                        });
                        cx.notify();
                    })),
                cx,
            ));
        }

        let thumb_label = tr.t_or("embedThumbnail", "Embed thumbnail");
        if self.matches_search("embed thumbnail cover art audio", thumb_label) {
            rows.push(setting_row(
                thumb_label,
                div(),
                Switch::new("pref-embed-thumb")
                    .cursor_pointer()
                    .checked(cfg.embed_thumbnail)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.state.update(cx, |st, _| {
                            st.config.embed_thumbnail = *checked;
                            st.save();
                        });
                        cx.notify();
                    })),
                cx,
            ));
        }

        if rows.is_empty() {
            root
        } else {
            let title = if searching {
                PrefsTab::Media.label(tr)
            } else {
                String::new()
            };
            root.child(setting_cards(&title, rows, cx))
        }
    }

    // ── Advanced tab ────────────────────────────────────────────────────────

    fn render_advanced_tab(
        &self,
        root: Div,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        detected_proxy: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut out = root;
        if let Some(card) = self.render_output_templates_card(tr, theme, cx) {
            out = out.child(card);
        }
        if let Some(card) = self.render_cookies_card(cfg, tr, theme, cx) {
            out = out.child(card);
        }
        if let Some(card) = self.render_proxy_card(cfg, tr, theme, detected_proxy, cx) {
            out = out.child(card);
        }
        if let Some(card) = self.render_custom_args_card(tr, theme, cx) {
            out = out.child(card);
        }
        out
    }

    fn render_output_templates_card(
        &self,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let searching = !self.search_query.is_empty();
        let header = tr.t_or("outputTemplates", "Output templates.");
        let audio_label = tr.t_or("audioFilenameTemplate", "Audio filename template");
        let video_label = tr.t_or("videoFilenameTemplate", "Video filename template");
        let playlist_file_label = tr.t_or(
            "playlistFilenameFormat",
            "Filename template for playlists",
        );
        let playlist_folder_label = tr.t_or(
            "playlistFolderNameFormat",
            "Folder name template for playlists",
        );
        let reset_label = tr.t_or("resetToDefault", "Reset to default");
        let learn_more_label = tr.t_or("learnMore", "Learn more");

        let header_match = self.matches_search(
            "output templates filename format tags presets",
            header,
        );
        let show_audio = header_match
            || self.matches_search("audio filename template output", audio_label);
        let show_video = header_match
            || self.matches_search("video filename template output", video_label);
        let show_playlist_file = header_match
            || self.matches_search("playlist filename template format", playlist_file_label);
        let show_playlist_folder = header_match
            || self.matches_search(
                "playlist folder template format subfolder",
                playlist_folder_label,
            );
        if !(show_audio || show_video || show_playlist_file || show_playlist_folder) {
            return None;
        }

        let title = if searching {
            format!("{} — {header}", PrefsTab::Advanced.label(tr))
        } else {
            header.to_string()
        };
        let mut card = section_card("", cx).child(
            h_flex_dir(cx)
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(theme.foreground)
                        .child(title),
                )
                .child(learn_more_button(
                    "learn-more-output-templates",
                    learn_more_label,
                    URL_LEARN_MORE_OUTPUT_TEMPLATES,
                )),
        );

        let tags_label = tr.t_or("clickTagToInsert", "Quick insert tags:");
        let presets_label = tr.t_or("presetTemplates", "Preset templates:");
        card = card.child(
            v_flex()
                .w_full()
                .p_3()
                .gap_2()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .child(
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .text_color(theme.muted_foreground)
                                .child(tags_label.to_string()),
                        )
                        .child(
                            h_flex_dir(cx)
                                .flex_wrap()
                                .gap_1p5()
                                .children(TEMPLATE_TAGS.iter().map(|&(tag, _hint)| {
                                    div()
                                        .id(SharedString::from(format!("tpl-tag-{tag}")))
                                        .test_support()
                                        .cursor_pointer()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(theme.radius)
                                        .border_1()
                                        .border_color(theme.border)
                                        .hover(|s| s.bg(theme.accent).text_color(white()))
                                        .text_sm()
                                        .font_family("JetBrains Mono")
                                        .child(tag)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.insert_template_tag(tag, window, cx);
                                        }))
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .text_color(theme.muted_foreground)
                                .child(presets_label.to_string()),
                        )
                        .child(
                            h_flex_dir(cx)
                                .flex_wrap()
                                .gap_1p5()
                                .children(TEMPLATE_PRESETS.iter().map(|&(name, preset)| {
                                    Button::new(SharedString::from(format!("tpl-preset-{name}")))
                                        .cursor_pointer()
                                        .outline()
                                        .with_size(Size::XSmall)
                                        .label(name)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.apply_template_preset(preset, window, cx);
                                        }))
                                })),
                        ),
                ),
        );

        if show_audio {
            card = card.child(template_row(
                "audio-tpl",
                audio_label,
                &self.audio_filename_input,
                reset_label,
                TemplateField::Audio,
                cx,
            ));
        }
        if show_video {
            card = card.child(template_row(
                "video-tpl",
                video_label,
                &self.video_filename_input,
                reset_label,
                TemplateField::Video,
                cx,
            ));
        }
        if show_playlist_file {
            card = card.child(template_row(
                "playlist-file-tpl",
                playlist_file_label,
                &self.playlist_filename_input,
                reset_label,
                TemplateField::PlaylistFile,
                cx,
            ));
        }
        if show_playlist_folder {
            card = card.child(template_row(
                "playlist-dir-tpl",
                playlist_folder_label,
                &self.playlist_folder_input,
                reset_label,
                TemplateField::PlaylistFolder,
                cx,
            ));
        }

        Some(card)
    }

    fn render_cookies_card(
        &self,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let learn_more_label = tr.t_or("learnMore", "Learn more");
        let cookie_label = tr.t_or("selectCookieSource", "Select cookies source");
        let cookie_desc = tr.t_or(
            "cookiesWarning",
            "This option lets you download restricted content. You will get errors if cookies are not there",
        );
        let browser_label = tr.t_or(
            "selectBrowserForCookies",
            "Select browser to use cookies from",
        );
        let netscape_label = tr.t_or(
            "netscapeCookiesLabel",
            "Netscape Formatted Cookies",
        );
        let show_source = self.matches_search(
            "cookie source authenticate age restricted private browser netscape",
            &format!("{cookie_label} {cookie_desc}"),
        );
        let show_browser = cfg.cookie_source == "browser"
            && (show_source
                || self.matches_search(
                    "browser cookies profile chrome firefox edge brave safari chromium",
                    browser_label,
                ));
        let show_netscape = (cfg.cookie_source == "netscape" || cfg.cookie_source == "file")
            && (show_source
                || self.matches_search(
                    "netscape cookies txt file paste domain block",
                    netscape_label,
                ));
        if !(show_source || show_browser || show_netscape) {
            return None;
        }

        let mut card = section_card("", cx);
        if show_source {
            card = card.child(setting_row(
                cookie_label,
                h_flex_dir(cx)
                    .flex_wrap()
                    .items_center()
                    .gap_x_2()
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .whitespace_normal()
                            .child(cookie_desc.to_string()),
                    )
                    .child(learn_more_button(
                        "learn-more-cookies",
                        learn_more_label,
                        URL_LEARN_MORE_COOKIES,
                    )),
                div()
                    .w(px(220.))
                    .child(Select::new(&self.cookie_source_select).cursor_pointer()),
                cx,
            ));
        }
        if show_browser {
            card = card.child(setting_row(
                browser_label,
                div(),
                div()
                    .w(px(220.))
                    .child(Select::new(&self.browser_select).cursor_pointer()),
                cx,
            ));
        }
        if show_netscape {
            let add_label = tr.t_or("addCookieBlock", "+ Add Cookie Block");
            let remove_label = tr.t_or("remove", "Remove").to_string();
            let no_domain_label = tr
                .t_or("noDomainDetected", "No domain detected")
                .to_string();
            let blocks: Vec<Div> = self
                .cookie_blocks
                .iter()
                .enumerate()
                .map(|(index, block)| {
                    let content = block.input.read(cx).value();
                    let domains = extract_domains_from_netscape(&content);
                    let badge = if domains.is_empty() {
                        no_domain_label.clone()
                    } else {
                        domains.join(", ")
                    };
                    v_flex()
                        .w_full()
                        .p_3()
                        .gap_2()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            h_flex_dir(cx)
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_sm()
                                        .font_medium()
                                        .text_color(if domains.is_empty() {
                                            theme.muted_foreground
                                        } else {
                                            theme.foreground
                                        })
                                        .whitespace_normal()
                                        .child(badge),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "pref-rm-cookie-{index}"
                                    )))
                                    .cursor_pointer()
                                    .danger()
                                    .with_size(Size::XSmall)
                                    .label(remove_label.clone())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.remove_cookie_block(index, window, cx);
                                    })),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(110.))
                                .child(Textarea::new(&block.input)),
                        )
                })
                .collect();

            card = card.child(
                v_flex()
                    .w_full()
                    .pt_2()
                    .gap_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .child(netscape_label.to_string()),
                            )
                            .child(
                                div().id("pref-add-cookie-block").test_support().child(
                                    Button::new("pref-add-cookie-block-btn")
                                        .cursor_pointer()
                                        .outline()
                                        .with_size(Size::Small)
                                        .label(add_label.to_string())
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.add_cookie_block(window, cx);
                                        })),
                                ),
                            ),
                    )
                    .children(blocks),
            );
        }
        Some(card)
    }

    fn render_proxy_card(
        &self,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        detected_proxy: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or("networkProxy", "Network Proxy");
        let desc = tr.t_or("networkProxyDesc", "Route downloads through a proxy server");
        let type_label = tr.t_or("proxyType", "Proxy Type");
        let type_desc = tr.t_or("proxyTypeDesc", "HTTP or SOCKS5 proxy");
        let system_label = tr.t_or("systemProxy", "System Proxy");
        let none_label = tr.t_or("noSystemProxyDetected", "None (Direct connection)");

        if !self.matches_search(
            "proxy mode network system custom route socks5 http https host port username password",
            &format!("{label} {desc} {type_label}"),
        ) {
            return None;
        }

        let mut card = section_card(label, cx)
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(desc.to_string()),
            )
            .child(setting_row(
                type_label,
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(type_desc.to_string()),
                div()
                    .w(px(220.))
                    .child(Select::new(&self.proxy_mode_select).cursor_pointer()),
                cx,
            ));

        if cfg.proxy_mode == "system" {
            card = card.child(setting_row(
                system_label,
                div(),
                div()
                    .text_sm()
                    .font_family("JetBrains Mono")
                    .text_color(theme.muted_foreground)
                    .child(detected_proxy.unwrap_or(none_label).to_string()),
                cx,
            ));
        } else if is_custom_proxy_mode(&cfg.proxy_mode) {
            let host_label = tr.t_or("proxyHost", "Host").to_string();
            let port_label = tr.t_or("proxyPort", "Port").to_string();
            let user_label = tr
                .t_or("proxyUsername", "Username (optional)")
                .to_string();
            let pass_label = tr
                .t_or("proxyPassword", "Password (optional)")
                .to_string();
            card = card.child(
                v_flex()
                    .id("pref-custom-proxy-fields")
                    .test_support()
                    .w_full()
                    .p_3()
                    .gap_2()
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .gap_3()
                            .child(labeled_input(
                                host_label,
                                Input::new(&self.proxy_host_input),
                                cx,
                            ))
                            .child(
                                v_flex()
                                    .w(px(130.))
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(theme.muted_foreground)
                                            .child(port_label),
                                    )
                                    .child(Input::new(&self.proxy_port_input)),
                            ),
                    )
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .gap_3()
                            .child(labeled_input(
                                user_label,
                                Input::new(&self.proxy_user_input),
                                cx,
                            ))
                            .child(labeled_input(
                                pass_label,
                                Input::new(&self.proxy_pass_input).mask_toggle(),
                                cx,
                            )),
                    ),
            );
        }
        Some(card)
    }

    fn render_custom_args_card(
        &self,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let label = tr.t_or("customArgsTxt", "Set custom yt-dlp options.");
        if !self.matches_search(
            "custom yt-dlp args arguments sponsorblock options",
            label,
        ) {
            return None;
        }
        let learn_more_label = tr.t_or("learnMore", "Learn more");
        Some(section_card("", cx).child(
            v_flex()
                .p_3()
                .gap_2()
                .child(
                    h_flex_dir(cx)
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_base()
                                .font_semibold()
                                .text_color(theme.foreground)
                                .child(label.to_string()),
                        )
                        .child(learn_more_button(
                            "learn-more-ytdlp-args",
                            learn_more_label,
                            URL_LEARN_MORE_YTDLP_ARGS,
                        )),
                )
                .child(
                    div()
                        .id("pref-custom-ytdlp-args")
                        .test_support()
                        .w_full()
                        .child(Textarea::new(&self.custom_args_input)),
                ),
        ))
    }

    // ── Dependencies tab ────────────────────────────────────────────────────

    fn render_dependencies_tab(
        &self,
        root: Div,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let deps = self.dependency_info(cx);
        let mut out = root;
        if let Some(card) = self.render_ytdlp_card(cfg, tr, theme, &deps, cx) {
            out = out.child(card);
        }
        if let Some(card) = self.render_ffmpeg_card(cfg, tr, theme, &deps, cx) {
            out = out.child(card);
        }
        if let Some(card) = self.render_js_runtime_card(tr, theme, &deps, cx) {
            out = out.child(card);
        }
        out
    }

    fn dependency_info(&self, cx: &App) -> DependencyInfo {
        let st = self.state.read(cx);
        let tr = &st.translations;
        let not_found = tr.t_or("notFound", "Not found").to_string();
        let checking = tr.t_or("checking", "Checking...").to_string();
        let yt_path = st
            .binaries
            .yt_dlp
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| not_found.clone());
        let yt_ver = if st.probing_binaries {
            checking.clone()
        } else {
            st.ytdlp_version.clone().unwrap_or_else(|| not_found.clone())
        };
        let ff_path = st
            .binaries
            .ffmpeg
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| not_found.clone());
        let ff_ver = if st.probing_binaries {
            checking.clone()
        } else {
            st.ffmpeg_version.clone().unwrap_or_else(|| not_found.clone())
        };
        let fp_ver = if st.probing_binaries {
            checking.clone()
        } else {
            st.ffprobe_version.clone().unwrap_or_else(|| not_found.clone())
        };
        let js_runtime = st.binaries.js_runtime.clone();
        let js_ver = if st.probing_binaries {
            checking
        } else {
            st.js_runtime_version.clone().unwrap_or(not_found)
        };
        DependencyInfo {
            yt_path,
            yt_ver,
            ff_path,
            ff_ver,
            fp_ver,
            js_runtime,
            js_ver,
            has_ytdlp: st.binaries.yt_dlp.is_some(),
        }
    }

    fn render_ytdlp_card(
        &self,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        deps: &DependencyInfo,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let searching = !self.search_query.is_empty();
        let path_label = tr.t_or("path", "Path:");
        let active_label = tr.t_or("active", "Active");
        let subtitle = tr.t_or("ytdlpSubtitle", "Video & audio download engine");
        if !self.matches_search(
            "yt-dlp source channel nightly stable master version binary bundled system path update install download",
            subtitle,
        ) {
            return None;
        }
        let update_label = if self.updating_ytdlp {
            tr.t_or("checking", "Checking...")
        } else if deps.has_ytdlp {
            tr.t_or("update", "Update")
        } else {
            tr.t_or("download", "Download")
        };
        let title = if searching {
            PrefsTab::Dependencies.label(tr)
        } else {
            String::new()
        };
        let mut card = section_card(&title, cx)
            .p_6()
            .child(dep_card_header(
                Some("images/yt-dlp.png"),
                "yt-dlp",
                Some(&deps.yt_ver),
                subtitle,
                cx,
            ))
            .child(dep_binary_source(
                "ytdlp",
                &cfg.ytdlp_source,
                |cfg| &mut cfg.ytdlp_source,
                tr,
                cx,
            ));
        let st = self.state.read(cx);
        let update_disabled =
            self.picking_ytdlp || st.probing_binaries || st.ytdlp_update.is_running();
        if cfg.normalized_ytdlp_source() == "bundled"
            && std::env::var_os("YTDOWNLOADER_YTDLP_PATH").is_none()
        {
            card = card.child(
                v_flex()
                    .gap_2()
                    .child(dep_label(tr.t_or("ytDlpChannel", "Channel"), cx))
                    .children(YTDLP_CHANNELS.iter().map(
                        |&(id, label_key, label_fallback, desc_key, desc_fallback)| {
                            dep_choice(
                                tr.t_or(label_key, label_fallback),
                                tr.t_or(desc_key, desc_fallback),
                                (cfg.ytdlp_channel == id).then_some(active_label),
                                cx,
                            )
                            .id(SharedString::from(format!("pref-ytdlp-channel-{id}")))
                            .test_support()
                            .when(!update_disabled, |choice| {
                                choice
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.primary))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.switch_ytdlp_channel(id, cx);
                            }))
                        },
                    )),
            );
        }
        let status = self.ytdlp_update_status.as_ref().map(|(msg, is_err)| {
            div()
                .text_sm()
                .text_color(if *is_err { theme.danger } else { theme.success })
                .whitespace_normal()
                .child(msg.clone())
        });
        Some(
            card.child(
                h_flex_dir(cx)
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("pref-update-ytdlp")
                            .disabled(update_disabled)
                            .cursor_pointer()
                            .primary()
                            .with_size(Size::Small)
                            .label(update_label.to_string())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.run_ytdlp_update(cx);
                            })),
                    ),
            )
            .children(status)
            .child(dep_footer(
                path_label,
                &deps.yt_path,
                Some(("pref-link-ytdlp-github", "yt-dlp/yt-dlp", URL_YTDLP_GITHUB)),
                cx,
            )),
        )
    }

    fn render_ffmpeg_card(
        &self,
        cfg: &AppConfig,
        tr: &Translations,
        theme: &Theme,
        deps: &DependencyInfo,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let path_label = tr.t_or("path", "Path:");
        let subtitle = tr.t_or(
            "ffmpegSubtitle",
            "Media converter, multiplexer & stream prober",
        );
        if !self.matches_search(
            "ffmpeg ffprobe source binary bundled system path media converter version",
            subtitle,
        ) {
            return None;
        }
        Some(
            section_card("", cx)
                .p_6()
                .child(dep_card_header(
                    Some("images/ffmpeg.png"),
                    "ffmpeg & ffprobe",
                    None,
                    subtitle,
                    cx,
                ))
                .child(dep_binary_source(
                    "ffmpeg",
                    &cfg.ffmpeg_source,
                    |cfg| &mut cfg.ffmpeg_source,
                    tr,
                    cx,
                ))
                .child(
                    v_flex()
                        .rounded(theme.radius_lg)
                        .bg(theme.muted)
                        .p_4()
                        .gap_2()
                        .children(
                            [
                                (tr.t_or("ffmpegVersionLabel", "ffmpeg version"), &deps.ff_ver),
                                (tr.t_or("ffprobeVersionLabel", "ffprobe version"), &deps.fp_ver),
                            ]
                            .map(|(label, version)| {
                                h_flex_dir(cx)
                                    .justify_between()
                                    .flex_wrap()
                                    .gap_x_4()
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(theme.muted_foreground)
                                            .child(label.to_string()),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_sm()
                                            .font_family("JetBrains Mono")
                                            .font_semibold()
                                            .whitespace_normal()
                                            .child(version.clone()),
                                    )
                            }),
                        ),
                )
                .child(dep_footer(
                    path_label,
                    &deps.ff_path,
                    Some(("pref-link-ffmpeg-web", "ffmpeg.org", URL_FFMPEG_WEBSITE)),
                    cx,
                )),
        )
    }

    fn render_js_runtime_card(
        &self,
        tr: &Translations,
        theme: &Theme,
        deps: &DependencyInfo,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let header = tr.t_or("jsRuntime", "JS Runtime");
        let subtitle = tr.t_or(
            "jsRuntimeSubtitle",
            "JavaScript execution environment for extractors",
        );
        if !self.matches_search(
            "js runtime node deno javascript extractor",
            &format!("{header} {subtitle}"),
        ) {
            return None;
        }
        let path_label = tr.t_or("path", "Path:");
        let active_label = tr.t_or("active", "Active");
        let deno = deps
            .js_runtime
            .as_deref()
            .is_some_and(|s| s.starts_with("deno:"));
        let runtime = if deno { "Deno" } else { "Node.js" };
        let source = if deps.js_runtime.is_none() {
            tr.t_or("notFound", "Not found")
        } else if deno {
            runtime
        } else {
            tr.t_or("appBundledNode", "App bundled (Node.js)")
        };
        Some(
            section_card("", cx)
                .p_6()
                .id("pref-js-runtime-card")
                .test_support()
                .child(dep_card_header(
                    None,
                    header,
                    Some(&deps.js_ver),
                    subtitle,
                    cx,
                ))
                .child(
                    v_flex()
                        .gap_1()
                        .child(dep_label(tr.t_or("dependencySource", "Source"), cx))
                        .child(
                            h_flex_dir(cx)
                                .p_1()
                                .bg(theme.muted)
                                .rounded(theme.radius_lg)
                                .child(
                                    div()
                                        .w_full()
                                        .py_2()
                                        .text_center()
                                        .rounded(theme.radius)
                                        .border_1()
                                        .border_color(theme.primary.opacity(0.65))
                                        .bg(theme.primary.opacity(0.16))
                                        .text_color(theme.foreground)
                                        .font_semibold()
                                        .child(source.to_string()),
                                ),
                        ),
                )
                .child(dep_choice(
                    runtime,
                    tr.t_or("builtinRuntimeDesc", "Built-in runtime environment"),
                    deps.js_runtime.as_ref().map(|_| active_label),
                    cx,
                ))
                .children(
                    deps.js_runtime
                        .as_deref()
                        .map(|path| dep_footer(path_label, path, None, cx)),
                )
                .into_any_element(),
        )
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn learn_more_button(id: &'static str, label: &str, url: &'static str) -> impl IntoElement {
    div().id(id).test_support().child(
        Button::new(SharedString::from(format!("{id}-btn")))
            .cursor_pointer()
            .link()
            .with_size(Size::XSmall)
            .icon(IconName::ExternalLink)
            .label(label.to_string())
            .on_click(move |_, _, cx| {
                cx.open_url(url);
            }),
    )
}

fn section_card(title: &str, cx: &gpui_kit::App) -> gpui_kit::Div {
    let theme = cx.theme();
    let card = v_flex()
        .w_full()
        .max_w(rems(56.25))
        .p_4()
        .gap_4()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary);

    if title.is_empty() {
        card
    } else {
        card.child(
            div()
                .text_base()
                .font_semibold()
                .text_color(theme.foreground)
                .child(title.to_string()),
        )
    }
}

fn setting_cards(title: &str, rows: Vec<gpui_kit::Div>, cx: &gpui_kit::App) -> gpui_kit::Div {
    let theme = cx.theme();
    let frosted = frosted_surface_style(cx);
    section_card(title, cx)
        .p_0()
        .border_0()
        .bg(gpui_kit::transparent_black())
        .gap_5()
        .children(rows.into_iter().map(|row| {
            row.bg(theme.secondary).p_5().when(frosted, |row| {
                row.border_1().border_color(theme.border)
            })
        }))
}

fn setting_row(
    label: &str,
    description: impl IntoElement,
    control: impl IntoElement,
    cx: &gpui_kit::App,
) -> gpui_kit::Div {
    let theme = cx.theme();
    h_flex_dir(cx)
        .w_full()
        .p_3()
        .rounded(theme.radius_lg)
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap_x_4()
        .gap_y_2()
        .child(
            v_flex()
                .w(rems(14.))
                .max_w_full()
                .flex_grow(1.)
                .min_w_0()
                .text_start(cx)
                .gap_0p5()
                .child(
                    div()
                        .text_base()
                        .whitespace_normal()
                        .child(label.to_string()),
                )
                .child(description),
        )
        .child(div().min_w_0().max_w_full().child(control))
}

fn template_input_state(
    value: &str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<TextareaState>,
) -> TextareaState {
    // The textarea supports decorations. Its auto-grow layout lets Tab move focus.
    let mut state = TextareaState::new(window, cx)
        .auto_grow(1, 1)
        .soft_wrap(false)
        .submit_on_enter(true)
        .placeholder(placeholder);
    state.set_value(value.replace(TEMPLATE_LINE_CONTROLS, ""), window, cx);
    state
}

/// Byte ranges of the specifiers in a yt-dlp output template, e.g. `%(title)s`.
fn template_tag_ranges(value: &str) -> Vec<std::ops::Range<usize>> {
    const CONVERSIONS: &[u8] = b"diouxXeEfFgGcrsaljhqBUDS";
    let bytes = value.as_bytes();
    let mut ranges = Vec::new();
    let mut from = 0;
    while let Some(found) = value[from..].find('%') {
        let start = from + found;
        from = start + 1;
        match bytes.get(from) {
            Some(b'%') => {
                from += 1;
                continue;
            }
            Some(b'(') => {}
            _ => continue,
        }
        let Some(close) = value[start + 2..].find(')').map(|ix| start + 2 + ix) else {
            break;
        };
        let mut end = close + 1;
        from = end;
        // Optional flags/width/precision and conversion type, as in `%(id)05.2d`.
        while end < bytes.len() && matches!(bytes[end], b'-' | b'+' | b'0' | b' ' | b'#') {
            end += 1;
        }
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end + 1 < bytes.len() && bytes[end] == b'.' && bytes[end + 1].is_ascii_digit() {
            end += 2;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
        }
        if matches!(bytes.get(end), Some(b'h' | b'l' | b'L'))
            && bytes.get(end + 1).is_some_and(|byte| CONVERSIONS.contains(byte))
        {
            end += 1;
        }
        if bytes.get(end).is_some_and(|byte| CONVERSIONS.contains(byte)) {
            ranges.push(start..end + 1);
            from = end + 1;
        }
    }
    ranges
}

fn template_tag_decorations(value: &str, theme: &Theme) -> Vec<TextDecoration> {
    let style = HighlightStyle {
        color: Some(theme.primary),
        background_color: Some(theme.primary.opacity(0.18)),
        ..Default::default()
    };
    template_tag_ranges(value)
        .into_iter()
        .map(|range| TextDecoration::new(range, style))
        .collect()
}

fn template_row(
    id_prefix: &'static str,
    label: &str,
    input: &Entity<TextareaState>,
    reset_label: &str,
    field: TemplateField,
    cx: &mut Context<PrefsView>,
) -> impl IntoElement {
    input.update(cx, |state, cx| {
        let value = state.value().to_string();
        let decorations = template_tag_decorations(&value, cx.theme());
        state.set_decorations(decorations, cx);
    });
    let editor = Textarea::new(input).on_paste({
        let input = input.clone();
        move |clipboard, window, cx| {
            let Some(text) = clipboard
                .text()
                .filter(|text| text.contains(TEMPLATE_LINE_CONTROLS))
            else {
                return false;
            };
            input.update(cx, |state, cx| {
                state.replace(text.replace(TEMPLATE_LINE_CONTROLS, ""), window, cx);
            });
            true
        }
    });
    let theme = cx.theme();
    v_flex()
        .w_full()
        .p_3()
        .gap_1p5()
        .child(
            h_flex_dir(cx)
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_base()
                        .text_color(theme.foreground)
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("pref-reset-{id_prefix}")))
                        .test_support()
                        .child(
                            Button::new(SharedString::from(format!("pref-reset-btn-{id_prefix}")))
                                .cursor_pointer()
                                .danger()
                                .with_size(Size::XSmall)
                                .label(reset_label.to_string())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.reset_template_field(field, window, cx);
                                })),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .capture_action(|enter: &Enter, _, cx| {
                    if enter.shift && !enter.secondary {
                        cx.stop_propagation();
                    }
                })
                .child(editor),
        )
}

fn labeled_input(label: String, input: Input, cx: &gpui_kit::App) -> impl IntoElement {
    let theme = cx.theme();
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(input)
}

fn dep_label(label: &str, cx: &gpui_kit::App) -> gpui_kit::Div {
    div()
        .text_sm()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(label.to_uppercase())
}

fn dep_binary_source(
    id: &'static str,
    current: &str,
    field: fn(&mut AppConfig) -> &mut String,
    tr: &Translations,
    cx: &mut Context<PrefsView>,
) -> gpui_kit::Div {
    let theme = cx.theme().clone();
    let selected = match current {
        "system" => "system",
        "custom" => "custom",
        _ => "bundled",
    };
    let mut options: Vec<(&str, &str)> = vec![
        ("bundled", tr.t_or("appBundled", "App bundled")),
        ("system", tr.t_or("systemPath", "System (PATH)")),
    ];
    if id == "ytdlp" {
        options.push(("custom", tr.t_or("proxyCustom", "Custom")));
    }
    v_flex()
        .gap_1()
        .child(dep_label(tr.t_or("dependencySource", "Source"), cx))
        .child(
            h_flex_dir(cx)
                .gap_1()
                .p_1()
                .rounded(theme.radius_lg)
                .bg(theme.muted)
                .children(
                    options.into_iter().map(|(source, label)| {
                        let active = selected == source;
                        let option_id = format!("pref-{id}-source-{source}");
                        div()
                            .id(SharedString::from(option_id.clone()))
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Button::new(SharedString::from(format!("{option_id}-btn")))
                                    .cursor_pointer()
                                    .ghost()
                                    .w_full()
                                    .label(label.to_string())
                                    .when(active, |button| {
                                        button
                                            .border_1()
                                            .border_color(theme.primary.opacity(0.65))
                                            .bg(theme.primary.opacity(0.16))
                                            .text_color(theme.foreground)
                                            .font_semibold()
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        // The yt-dlp source buttons stay inert while the file picker is open.
                                        if id == "ytdlp"
                                            && (this.picking_ytdlp || this.updating_ytdlp)
                                        {
                                            return;
                                        }
                                        if id == "ytdlp" && source == "custom" {
                                            this.pick_ytdlp_binary(cx);
                                            return;
                                        }
                                        if !active {
                                            this.state.update(cx, |st, _| {
                                                *field(&mut st.config) = source.into();
                                                st.save();
                                            });
                                            AppState::probe_binaries_async(&this.state, None, cx);
                                            if id == "ytdlp" {
                                                this.state.update(cx, |_, cx| {
                                                    cx.emit(AppStateEvent::YtDlpSourceChanged);
                                                });
                                            }
                                        }
                                    })),
                            )
                    }),
                ),
        )
}

fn dep_choice(
    title: &str,
    description: &str,
    active_label: Option<&str>,
    cx: &gpui_kit::App,
) -> gpui_kit::Div {
    let theme = cx.theme();
    let active = active_label.is_some();
    h_flex_dir(cx)
        .items_center()
        .gap_3()
        .p_4()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(if active {
            theme.primary.opacity(0.65)
        } else {
            theme.muted
        })
        .bg(if active {
            theme.primary.opacity(0.10)
        } else {
            theme.muted
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size_6()
                .flex_shrink_0()
                .rounded_full()
                .when(active, |dot| {
                    dot.bg(theme.primary)
                        .child(div().size_2().rounded_full().bg(white()))
                }),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .text_start(cx)
                .gap_0p5()
                .child(div().text_base().font_semibold().child(title.to_string()))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .whitespace_normal()
                        .child(description.to_string()),
                ),
        )
        .when_some(active_label, |row, label| {
            row.child(
                div()
                    .px_2()
                    .rounded_full()
                    .border_1()
                    .border_color(theme.primary.opacity(0.65))
                    .bg(theme.primary.opacity(0.14))
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(label.to_string()),
            )
        })
}

fn dep_card_header(
    icon_asset: Option<&'static str>,
    title: &str,
    version: Option<&str>,
    subtitle: &str,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let theme = cx.theme();
    h_flex_dir(cx)
        .items_center()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size_11()
                .flex_shrink_0()
                .rounded(theme.radius_lg)
                .map(|icon| match icon_asset {
                    Some(asset) => icon.child(img(asset).size_11().rounded(theme.radius_lg)),
                    None => icon
                        .bg(theme.success)
                        .text_color(white())
                        .child(Icon::new(IconName::SquareTerminal)),
                }),
        )
        .child(
            v_flex()
                .min_w_0()
                .text_start(cx)
                .gap_0p5()
                .child(
                    h_flex_dir(cx)
                        .items_center()
                        .gap_x_2()
                        .flex_wrap()
                        .child(div().text_lg().font_semibold().child(title.to_string()))
                        .when_some(version, |row, version| {
                            row.child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(theme.muted)
                                    .text_sm()
                                    .font_semibold()
                                    .font_family("JetBrains Mono")
                                    .whitespace_normal()
                                    .child(version.to_string()),
                            )
                        }),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .whitespace_normal()
                        .child(subtitle.to_string()),
                ),
        )
}

fn dep_footer(
    label: &str,
    path: &str,
    link: Option<(&'static str, &'static str, &'static str)>,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let theme = cx.theme();
    h_flex_dir(cx)
        .items_center()
        .gap_2()
        .pt_3()
        .border_t_1()
        .border_color(theme.border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_start(cx)
                .text_sm()
                .font_family("JetBrains Mono")
                .text_color(theme.muted_foreground)
                .whitespace_normal()
                .child(format!("{label} {path}")),
        )
        .when_some(link, |row, (id, label, url)| {
            row.child(learn_more_button(id, label, url))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{Focusable as _, TestAppContext, point, size};

    use crate::assets::register_app_fonts;
    use crate::themes::apply_theme;

    #[test]
    fn template_tag_ranges_cover_specifiers_only() {
        assert_eq!(template_tag_ranges("%(title)s.%(ext)s"), vec![0..9, 10..17]);
        assert_eq!(template_tag_ranges("x %(playlist_index)03d-y"), vec![2..22]);
        assert_eq!(template_tag_ranges("%(id)05.2d"), vec![0..10]);
        assert_eq!(template_tag_ranges("%%(title)s.%(ext)s"), vec![11..18]);
        assert_eq!(template_tag_ranges("%%%(title)s.%(ext)s"), vec![2..11, 12..19]);
        assert_eq!(template_tag_ranges("é%()j%(title)s"), vec![2..6, 6..15]);
        assert!(template_tag_ranges("100% done").is_empty());
        assert!(template_tag_ranges("%(title)z").is_empty());
        assert!(template_tag_ranges("%(title)").is_empty());
        assert!(template_tag_ranges("%(title").is_empty());
    }

    #[test]
    fn language_search_matches_native_and_english_names_and_locale_codes() {
        let german = LocaleChoice(
            AVAILABLE_LOCALES.iter().find(|locale| locale.code == "de-DE").unwrap(),
        );
        assert!(german.matches(" deutsch "));
        assert!(german.matches("GERMAN"));
        assert!(german.matches("de-de"));
        assert!(!german.matches("French"));
    }

    fn open_prefs(
        cx: &mut TestAppContext,
        width: f32,
    ) -> (gpui_kit::WindowHandle<Root>, Entity<PrefsView>) {
        let state = cx.update(|cx| {
            gpui_kit::init(cx);
            register_app_fonts(cx);
            let st = AppState::new_for_test();
            apply_theme(&st.config.theme, cx);
            st.sync_layout_direction(cx);
            cx.new(|_| st)
        });
        crate::ui_tests::open_test_window(cx, size(px(width), px(760.)), |window, cx| {
            cx.new(|cx| PrefsView::new(state, window, cx))
        })
    }

    #[gpui_kit::test]
    fn manual_yt_dlp_updates_respect_the_shared_slot(cx: &mut TestAppContext) {
        let (_, prefs) = open_prefs(cx, 1020.);
        cx.update(|cx| {
            let state = prefs.read(cx).state.clone();
            let permit = state.update(cx, |st, _| {
                st.config.ytdlp_source = "bundled".into();
                st.ytdlp_update.try_begin().expect("automatic update")
            });
            prefs.update(cx, |view, cx| {
                view.run_ytdlp_update(cx);
                view.switch_ytdlp_channel("master", cx);
                assert!(!view.updating_ytdlp);
                assert!(view.ytdlp_update_status.is_none());
            });
            assert_ne!(state.read(cx).config.ytdlp_channel, "master");
            drop(permit);
        });
    }

    #[gpui_kit::test]
    fn updating_a_missing_custom_binary_reports_the_missing_source(cx: &mut TestAppContext) {
        let (_, prefs) = open_prefs(cx, 1020.);
        cx.update(|cx| {
            let state = prefs.read(cx).state.clone();
            state.update(cx, |st, _| {
                st.binaries.yt_dlp = None;
                st.config.ytdlp_source = "custom".into();
                st.config.ytdlp_custom_path = "missing-test-yt-dlp".into();
            });
            let expected = state.read(cx).missing_ytdlp_source_error().expect("source error");
            prefs.update(cx, |view, cx| {
                view.run_ytdlp_update(cx);
                assert_eq!(view.ytdlp_update_status, Some((expected, true)));
                assert!(!view.updating_ytdlp);
            });
            assert!(!state.read(cx).ytdlp_update.is_running());
        });
    }

    #[gpui_kit::test]
    fn template_fields_decorate_their_tags(cx: &mut TestAppContext) {
        let (window, view) = open_prefs(cx, 1020.);

        cx.update_window(window.into(), |_, window, cx| {
            view.update(cx, |v, cx| {
                v.active_tab = PrefsTab::Advanced;
                cx.notify();
            });
            window.render_frame(cx);

            let input = view.read(cx).video_filename_input.clone();
            let video = input.read(cx).decorations().to_vec();
            assert_eq!(video.len(), 2, "{video:?}");
            assert_eq!(video[0].range, 0..9);
            assert_eq!(video[1].range, 10..17);
            assert_eq!(video[0].style.color, Some(cx.theme().primary));
            let bounds = input.read(cx).input_bounds();
            assert!(bounds.size.height > px(16.), "one-row field too short: {bounds:?}");
            assert!(bounds.size.height < px(60.), "one-row field too tall: {bounds:?}");

            input.update(cx, |state, cx| state.set_value("%(id)s", window, cx));
            window.render_frame(cx);
            let video = input.read(cx).decorations().to_vec();
            assert_eq!(video.len(), 1, "{video:?}");
            assert_eq!(video[0].range, 0..6);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn template_fields_preserve_single_line_editing(cx: &mut TestAppContext) {
        let (window, view) = open_prefs(cx, 1020.);
        let initial_value = DEFAULT_VIDEO_TEMPLATE;
        let pasted_value = "episode-%(title)s.%(ext)s";

        let input = cx.update_window(window.into(), |_, window, cx| {
            let input = view.update(cx, |v, cx| {
                v.active_tab = PrefsTab::Advanced;
                cx.notify();
                v.video_filename_input.clone()
            });
            window.render_frame(cx);

            let focus = input.read(cx).focus_handle(cx);
            focus.focus(window, cx);
            window.render_frame(cx);
            window.press("tab", cx);
            assert_ne!(window.focused(cx), Some(focus.clone()));
            assert_eq!(input.read(cx).value().as_ref(), initial_value);

            window.press("shift-tab", cx);
            assert_eq!(window.focused(cx), Some(focus));
            window.press("shift-enter", cx);
            assert_eq!(input.read(cx).value().as_ref(), initial_value);

            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                "episode-\r\n%(title)s\t.%(ext)s".to_string(),
            ));
            let shortcut_modifier = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
            window.press(&format!("{shortcut_modifier}-a"), cx);
            window.press(&format!("{shortcut_modifier}-v"), cx);
            assert_eq!(input.read(cx).value().as_ref(), pasted_value);
            input
        })
        .unwrap();

        cx.update_window(window.into(), |_, window, cx| {
            assert_eq!(
                view.read(cx).state.read(cx).config.filename_template_video,
                pasted_value
            );
            window.render_frame(cx);
            let decorations = input.read(cx).decorations();
            assert_eq!(decorations.len(), 2);
            assert_eq!(decorations[0].range, 8..17);
            assert_eq!(decorations[1].range, 18..25);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn wheel_scroll_eases_preferences_by_three_text_lines(cx: &mut TestAppContext) {
        let (window, _) = open_prefs(cx, 1020.);
        let starting_top = cx
            .update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                let top = window.find("pref-zoom-select").bounds().top();
                window.scroll(
                    "pref-zoom-select",
                    gpui_kit::ScrollDelta::Lines(point(0., -3.)),
                    cx,
                );
                let first_step = top - window.find("pref-zoom-select").bounds().top();
                assert!(first_step > px(0.) && first_step < px(20.), "first step: {first_step:?}");
                top
            })
            .unwrap();

        for _ in 0..15 {
            cx.executor().advance_clock(Duration::from_millis(32));
            cx.update_window(window.into(), |_, window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
            })
            .unwrap();
        }

        cx.update_window(window.into(), |_, window, _cx| {
            assert_eq!(starting_top - window.find("pref-zoom-select").bounds().top(), px(72.));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn wraps_wide_controls_on_narrow_windows(cx: &mut TestAppContext) {
        let (window, _) = open_prefs(cx, 420.);

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let zoom = window.find("pref-zoom-select").bounds();
            assert!(
                zoom.left() < px(420.) - zoom.right(),
                "wrapped zoom control should align to the left: {zoom:?}"
            );
            assert!(zoom.right() <= px(420.));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn custom_ytdlp_args_resize_with_wrapped_text(cx: &mut TestAppContext) {
        let (window, view) = open_prefs(cx, 1020.);

        cx.update_window(window.into(), |_, window, cx| {
            view.update(cx, |v, cx| {
                v.search_query = "sponsorblock".into();
                cx.notify();
            });
            window.render_frame(cx);
            let initial_height = window.find("pref-custom-ytdlp-args").bounds().size.height;
            let input = view.read(cx).custom_args_input.clone();
            input.update(cx, |s, cx| {
                s.set_value("--sponsorblock-remove all ".repeat(40), window, cx);
            });
            window.render_frame(cx);
            assert!(window.find("pref-custom-ytdlp-args").bounds().size.height > initial_height);

            input.update(cx, |s, cx| s.set_value("", window, cx));
            window.render_frame(cx);
            assert_eq!(
                window.find("pref-custom-ytdlp-args").bounds().size.height,
                initial_height
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn renders_all_tabs_learn_more_buttons_and_new_controls(cx: &mut TestAppContext) {
        let (window, view) = open_prefs(cx, 1020.);

        cx.update_window(window.into(), |_, window, cx| {
            // General tab
            window.render_frame(cx);
            let config_file = window.find("pref-open-config-file").bounds();
            let zoom = window.find("pref-zoom-select").bounds();
            assert_eq!(config_file.right(), zoom.right());
            assert!(zoom.right() < px(960.), "settings exceeded the centered column: {zoom:?}");
            assert!(window.try_find("pref-close-tray").is_some());
            assert!(window.try_find("pref-auto-scroll").is_some());
            assert!(window.try_find("pref-global-hotkey").is_some());
            assert!(window.try_find("pref-hotkey-recorder").is_some());
            assert!(window.try_find("pref-auto-update-disabled").is_some());
            assert!(window.try_find("pref-update-channel").is_some());
            assert!(window.try_find("pref-check-updates").is_some());

            // Advanced tab: Learn more buttons, template helpers, cookie blocks, custom proxy
            view.update(cx, |v, cx| {
                v.active_tab = PrefsTab::Advanced;
                v.state.update(cx, |st, _| {
                    st.config.cookie_source = "netscape".into();
                    st.config.proxy_mode = "custom".into();
                });
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("learn-more-output-templates").is_some());
            assert!(window.try_find("learn-more-cookies").is_some());
            assert!(window.try_find("learn-more-ytdlp-args").is_some());
            assert!(window.try_find("pref-add-cookie-block").is_some());
            assert!(window.try_find("pref-custom-proxy-fields").is_some());

            // Dependencies tab: channels + JS runtime card
            window.click("prefs-tab-dependencies", cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).tab_anim_epoch, 1);
            assert!(window.try_find("pref-ytdlp-channel-nightly").is_some());
            assert!(window.try_find("pref-ytdlp-channel-stable").is_some());
            assert!(window.try_find("pref-ytdlp-channel-master").is_some());
            assert!(window.try_find("pref-js-runtime-card").is_some());
            window.click("prefs-tab-dependencies", cx);
            assert_eq!(view.read(cx).tab_anim_epoch, 1);

            window.click("pref-ytdlp-source-system", cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).state.read(cx).config.ytdlp_source, "system");
            assert!(window.try_find("pref-ytdlp-channel-nightly").is_none());
            window.click("pref-ffmpeg-source-system", cx);
            assert_eq!(view.read(cx).state.read(cx).config.ffmpeg_source, "system");

            // Template tag insertion & reset
            view.update(cx, |v, cx| {
                v.last_template_field = TemplateField::Video;
                v.insert_template_tag("%(id)s", window, cx);
                assert!(v.state.read(cx).config.filename_template_video.contains("%(id)s"));
                v.reset_template_field(TemplateField::Video, window, cx);
                assert_eq!(
                    v.state.read(cx).config.filename_template_video,
                    DEFAULT_VIDEO_TEMPLATE
                );
            });

            // Cross-tab search shows Learn more buttons when query matches
            view.update(cx, |v, cx| {
                v.active_tab = PrefsTab::General;
                v.search_query = "cookies".into();
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("learn-more-cookies").is_some());
            assert!(window.try_find("learn-more-output-templates").is_none());

            // UI zoom updates Theme::font_size, survives theme changes, and sets window.rem_size()
            view.update(cx, |_, cx| {
                apply_zoom(1.5, cx);
                apply_theme("dark", cx);
            });
            window.render_frame(cx);
            assert_eq!(cx.theme().font_size, px(24.));
            assert_eq!(window.rem_size(), px(24.));

            // Default proxy/cookie are "none" and proxy_type is preserved even before host is set
            let def = AppConfig::default();
            assert_eq!(selected_proxy_choice(&def), "none");
            let custom_http = AppConfig {
                proxy_mode: "custom".into(),
                proxy_type: "http".into(),
                proxy: String::new(),
                ..Default::default()
            };
            assert_eq!(selected_proxy_choice(&custom_http), "http");
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn hotkey_recorder_captures_cancels_and_emits_sync_events(cx: &mut TestAppContext) {
        use std::cell::RefCell;
        use std::rc::Rc;

        let (window, view) = open_prefs(cx, 1020.);
        let events: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
        let events_sub = events.clone();

        cx.update(|cx| {
            let state = view.read(cx).state.clone();
            cx.subscribe(&state, move |_, ev: &AppStateEvent, _| {
                let tag = match ev {
                    AppStateEvent::SyncTray => "sync_tray",
                    AppStateEvent::SyncHotkey => "sync_hotkey",
                    AppStateEvent::SetHotkeyPaused(true) => "pause",
                    AppStateEvent::SetHotkeyPaused(false) => "unpause",
                    AppStateEvent::InstallAppUpdate => "install-update",
                    AppStateEvent::ShowAppUpdate => "show-update",
                    AppStateEvent::YtDlpSourceChanged => "ytdlp-source-changed",
                    AppStateEvent::YtDlpUpdateFinished => "ytdlp-update-finished",
                };
                events_sub.borrow_mut().push(tag);
            })
            .detach();
        });

        cx.update_window(window.into(), |_, window, cx| {
            // Narrow the list via search so the hotkey rows are visible inside the test viewport.
            view.update(cx, |v, cx| {
                v.search_query = "global hotkey".into();
                cx.notify();
            });
            window.render_frame(cx);
            let initial_accel = view
                .read(cx)
                .state
                .read(cx)
                .config
                .global_hotkey_accelerator
                .clone();

            // Click recorder -> pauses OS hotkey and enters recording mode.
            window.click("pref-hotkey-recorder", cx);
            window.render_frame(cx);
            assert!(view.read(cx).recording_hotkey);

            // Escape cancels without changing saved accelerator and unpauses.
            window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx);
            window.render_frame(cx);
            assert!(!view.read(cx).recording_hotkey);
            assert_eq!(
                view.read(cx).state.read(cx).config.global_hotkey_accelerator,
                initial_accel
            );

            // Record Ctrl+Shift+K -> saves new accelerator and unpauses.
            window.click("pref-hotkey-recorder", cx);
            window.render_frame(cx);
            window.dispatch_keystroke(gpui_kit::Keystroke::parse("ctrl-shift-k").unwrap(), cx);
            window.render_frame(cx);
            assert!(!view.read(cx).recording_hotkey);
            assert_eq!(
                view.read(cx).state.read(cx).config.global_hotkey_accelerator,
                "Ctrl+Shift+K"
            );

            // Toggle switch -> emits SyncHotkey.
            window.click("pref-global-hotkey-sw", cx);
            window.render_frame(cx);
            assert!(view.read(cx).state.read(cx).config.global_hotkey_enabled);
        })
        .unwrap();

        assert_eq!(
            *events.borrow(),
            vec!["pause", "unpause", "pause", "unpause", "sync_hotkey"]
        );
    }
}
