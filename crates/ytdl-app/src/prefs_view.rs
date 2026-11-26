//! Preferences view (`src/preferences.js` & `html/index.html` `#view-preferences` equivalent).
//!
//! Four tabs matching the original Electron app:
//!   General · Media Settings · Advanced Tools · Dependencies
//!
//! A search bar filters visible settings across all tabs.

use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::base::LogicalStyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, IconName, IndexPath, Sizable as _, Size, StyledExt as _, v_flex,
};
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, PathPromptOptions, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div,
    img, prelude::FluentBuilder as _, px, rgb,
};
use ytdl_core::binaries::{
    AppUpdateStatus, check_app_update, download_ytdlp_for_channel, update_ytdlp,
};
use ytdl_core::config::{
    AppConfig, CookieBlock, ParsedProxyUrl, build_proxy_url, extract_domains_from_netscape,
    parse_proxy_url, user_data_dir,
};
use ytdl_core::i18n::{AVAILABLE_LOCALES, Translations, resolve_locale_code};
use ytdl_core::ytdlp::reveal_in_file_manager;

use crate::app_state::{AppState, AppStateEvent, h_flex_dir, probe_binaries};
use crate::smooth_scroll::SmoothScrollElement as _;
use crate::themes::{AVAILABLE_THEMES, apply_theme, apply_zoom};

const DEFAULT_VIDEO_TEMPLATE: &str = "%(title)s.%(ext)s";
const DEFAULT_AUDIO_TEMPLATE: &str = "%(title)s.%(ext)s";
const DEFAULT_PLAYLIST_FILENAME_TEMPLATE: &str = "%(playlist_index)s.%(title)s.%(ext)s";
const DEFAULT_PLAYLIST_FOLDER_TEMPLATE: &str = "%(playlist_title)s";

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

fn binary_source_items(tr: &Translations) -> Vec<ChoiceItem> {
    vec![
        choice("bundled", tr.t_or("appBundled", "App bundled")),
        choice("system", tr.t_or("systemPath", "System (PATH)")),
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

    // Search
    search_input: Entity<InputState>,
    search_query: String,

    // Selects
    theme_select: Entity<SelectState<Vec<ChoiceItem>>>,
    locale_select: Entity<SelectState<Vec<ChoiceItem>>>,
    zoom_select: Entity<SelectState<Vec<ChoiceItem>>>,
    update_channel_select: Entity<SelectState<Vec<ChoiceItem>>>,
    quality_select: Entity<SelectState<Vec<ChoiceItem>>>,
    codec_select: Entity<SelectState<Vec<ChoiceItem>>>,
    audio_format_select: Entity<SelectState<Vec<ChoiceItem>>>,
    proxy_mode_select: Entity<SelectState<Vec<ChoiceItem>>>,
    cookie_source_select: Entity<SelectState<Vec<ChoiceItem>>>,
    browser_select: Entity<SelectState<Vec<ChoiceItem>>>,
    ytdlp_source_select: Entity<SelectState<Vec<ChoiceItem>>>,
    ffmpeg_source_select: Entity<SelectState<Vec<ChoiceItem>>>,

    // Inputs
    proxy_host_input: Entity<InputState>,
    proxy_port_input: Entity<InputState>,
    proxy_user_input: Entity<InputState>,
    proxy_pass_input: Entity<InputState>,
    custom_args_input: Entity<TextareaState>,
    fragments_input: Entity<InputState>,
    max_downloads_input: Entity<InputState>,
    video_filename_input: Entity<InputState>,
    audio_filename_input: Entity<InputState>,
    playlist_filename_input: Entity<InputState>,
    playlist_folder_input: Entity<InputState>,
    last_template_field: TemplateField,
    cookie_blocks: Vec<CookieBlockEntry>,

    // Global hotkey recorder (shortcut: recording UI persists accelerator; OS global-hotkey crate registration deferred per AGENTS.md)
    hotkey_focus: FocusHandle,
    recording_hotkey: bool,

    // App update check
    checking_app_update: bool,
    app_update_status: Option<(String, Option<String>, bool)>,

    // yt-dlp update / channel download & async binary probe
    updating_ytdlp: bool,
    reloading_binaries: bool,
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
        let locale_items: Vec<ChoiceItem> = AVAILABLE_LOCALES
            .iter()
            .map(|l| ChoiceItem {
                title: SharedString::from(l.label),
                value: l.code.to_string(),
            })
            .collect();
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
        let binary_source_items = binary_source_items(&tr);

        // ----- selects -----
        let theme_select = make_select(theme_items, &cfg.theme, window, cx);
        let locale_select = make_select(locale_items, resolve_locale_code(&cfg.locale), window, cx);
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
        let ytdlp_src_val = if cfg.ytdlp_source == "system" { "system" } else { "bundled" };
        let ffmpeg_src_val = if cfg.ffmpeg_source == "system" { "system" } else { "bundled" };
        let ytdlp_source_select =
            make_select(binary_source_items.clone(), ytdlp_src_val, window, cx);
        let ffmpeg_source_select =
            make_select(binary_source_items, ffmpeg_src_val, window, cx);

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
            let mut s = TextareaState::new(window, cx).placeholder("--sponsorblock-remove all");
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
            let mut s = InputState::new(window, cx).placeholder(DEFAULT_VIDEO_TEMPLATE);
            s.set_value(cfg.filename_template_video.clone(), window, cx);
            s
        });
        let audio_filename_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(DEFAULT_AUDIO_TEMPLATE);
            s.set_value(cfg.filename_template_audio.clone(), window, cx);
            s
        });
        let playlist_filename_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(DEFAULT_PLAYLIST_FILENAME_TEMPLATE);
            s.set_value(cfg.filename_format.clone(), window, cx);
            s
        });
        let playlist_folder_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(DEFAULT_PLAYLIST_FOLDER_TEMPLATE);
            s.set_value(cfg.foldername_format.clone(), window, cx);
            s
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
                apply_theme(val, cx);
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
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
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
                    this.state.update(cx, |st, _| {
                        st.config.update_channel = val.clone();
                        st.save();
                    });
                    cx.notify();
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
                            this.refresh_system_proxy_async(cx);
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
        subs.push(cx.subscribe(
            &ytdlp_source_select,
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
                if let SelectEvent::Confirm(Some(val)) = ev {
                    this.state.update(cx, |st, _| {
                        st.config.ytdlp_source = val.clone();
                        st.save();
                    });
                    this.reload_binaries_async(cx);
                }
            },
        ));
        subs.push(cx.subscribe(
            &ffmpeg_source_select,
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
                if let SelectEvent::Confirm(Some(val)) = ev {
                    this.state.update(cx, |st, _| {
                        st.config.ffmpeg_source = val.clone();
                        st.save();
                    });
                    this.reload_binaries_async(cx);
                }
            },
        ));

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
                        let val = entity.read(cx).value().trim().to_string();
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
                cx.notify();
            }
        }));

        let mut view = Self {
            state,
            active_tab: PrefsTab::General,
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
            ytdlp_source_select,
            ffmpeg_source_select,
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
            checking_app_update: false,
            app_update_status: None,
            updating_ytdlp: false,
            reloading_binaries: false,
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

    fn reload_binaries_async(&mut self, cx: &mut Context<Self>) {
        self.reloading_binaries = true;
        cx.notify();
        let (ytdlp_source, ytdlp_path, ffmpeg_source) = {
            let cfg = &self.state.read(cx).config;
            (
                cfg.ytdlp_source.clone(),
                cfg.ytdlp_path.clone(),
                cfg.ffmpeg_source.clone(),
            )
        };
        let task = cx
            .background_executor()
            .spawn(async move { probe_binaries(&ytdlp_source, &ytdlp_path, &ffmpeg_source) });
        cx.spawn(async move |this, cx| {
            let probed = task.await;
            let _ = this.update(cx, |view, cx| {
                view.reloading_binaries = false;
                view.state.update(cx, |st, _| {
                    st.apply_probed_binaries(probed);
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_system_proxy_async(&mut self, cx: &mut Context<Self>) {
        let cfg = self.state.read(cx).config.clone();
        let task = cx
            .background_executor()
            .spawn(async move { cfg.effective_proxy() });
        cx.spawn(async move |this, cx| {
            let detected = task.await;
            let _ = this.update(cx, |view, cx| {
                view.state.update(cx, |st, _| {
                    if st.config.proxy_mode == "system" {
                        st.apply_system_proxy(detected);
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn template_input(&self, field: TemplateField) -> &Entity<InputState> {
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
        let trimmed = raw.trim();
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
        self.state.update(cx, |st, _| {
            st.config.global_hotkey_accelerator = accelerator;
            st.save();
        });
        cx.notify();
    }

    fn check_for_app_updates(&mut self, cx: &mut Context<Self>) {
        if self.checking_app_update {
            return;
        }
        self.checking_app_update = true;
        let (channel, checking_lbl) = {
            let st = self.state.read(cx);
            (
                st.config.update_channel.clone(),
                st.translations
                    .t_or("checkingForUpdates", "Checking for updates...")
                    .to_string(),
            )
        };
        self.app_update_status = Some((checking_lbl, None, false));
        cx.notify();

        let current = env!("CARGO_PKG_VERSION").to_string();
        let task = cx
            .background_executor()
            .spawn(async move { check_app_update(&current, &channel) });

        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |view, cx| {
                view.checking_app_update = false;
                let tr = &view.state.read(cx).translations;
                view.app_update_status = Some(match res {
                    Ok(AppUpdateStatus::UpToDate) => (
                        tr.t_or("upToDate", "You're on the latest version").to_string(),
                        None,
                        false,
                    ),
                    Ok(AppUpdateStatus::Available { version, url }) => (
                        format!(
                            "{}: {version}",
                            tr.t_or("updateAvailable", "Update available")
                        ),
                        Some(url),
                        false,
                    ),
                    Err(err) => (
                        format!(
                            "{}: {err}",
                            tr.t_or("updateCheckFailed", "Failed to check for updates")
                        ),
                        None,
                        true,
                    ),
                });
                cx.notify();
            });
        })
        .detach();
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
        let bin_items = binary_source_items(tr);
        self.ytdlp_source_select
            .update(cx, |s, cx| s.set_items(bin_items.clone(), window, cx));
        self.ffmpeg_source_select
            .update(cx, |s, cx| s.set_items(bin_items, window, cx));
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
        if self.updating_ytdlp {
            return;
        }
        self.state.update(cx, |st, _| {
            st.config.ytdlp_channel = channel.to_string();
            st.save();
        });
        self.updating_ytdlp = true;
        let msg = self
            .state
            .read(cx)
            .translations
            .t_or("downloadingNecessaryFiles", "Downloading necessary files")
            .to_string();
        self.ytdlp_update_status = Some((format!("{msg} ({channel})..."), false));
        cx.notify();

        let ch = channel.to_string();
        let task = cx
            .background_executor()
            .spawn(async move { download_ytdlp_for_channel(&ch).map(|p| p.display().to_string()) });

        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |view, cx| {
                view.updating_ytdlp = false;
                match res {
                    Ok(path) => {
                        view.state.update(cx, |st, _| {
                            st.config.ytdlp_path = path.clone();
                            st.save();
                        });
                        view.ytdlp_update_status = Some((path, false));
                        view.reload_binaries_async(cx);
                    }
                    Err(err) => {
                        view.ytdlp_update_status = Some((err, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_ytdlp_update(&mut self, cx: &mut Context<Self>) {
        if self.updating_ytdlp {
            return;
        }
        self.updating_ytdlp = true;
        let (has_bin, channel, status_msg) = {
            let st = self.state.read(cx);
            let tr = &st.translations;
            let has_bin = st.binaries.yt_dlp.is_some();
            let msg = if has_bin {
                tr.t_or("updatingYtdlp", "Updating yt-dlp").to_string()
            } else {
                tr.t_or("downloadingNecessaryFiles", "Downloading necessary files")
                    .to_string()
            };
            (has_bin, st.config.ytdlp_channel.clone(), msg)
        };
        let _ = has_bin;
        self.ytdlp_update_status = Some((status_msg, false));
        cx.notify();

        let binaries = self.state.read(cx).binaries.clone();
        let task = cx.background_executor().spawn(async move {
            if binaries.yt_dlp.is_some() {
                update_ytdlp(&binaries)
            } else {
                download_ytdlp_for_channel(&channel).map(|p| p.display().to_string())
            }
        });

        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |view, cx| {
                view.updating_ytdlp = false;
                match res {
                    Ok(msg) => {
                        view.ytdlp_update_status = Some((msg, false));
                        view.reload_binaries_async(cx);
                    }
                    Err(err) => {
                        view.ytdlp_update_status = Some((err, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_ytdlp_binary(&mut self, cx: &mut Context<Self>) {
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
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(file) = paths.into_iter().next()
            {
                let _ = this.update(cx, |view, cx| {
                    view.state.update(cx, |st, _| {
                        st.config.ytdlp_path = file.to_string_lossy().into_owned();
                        st.save();
                    });
                    view.reload_binaries_async(cx);
                });
            }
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

impl Render for PrefsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (
            cfg,
            detected_proxy,
            yt_path,
            yt_ver,
            ff_path,
            ff_ver,
            fp_ver,
            js_runtime,
            js_ver,
            has_ytdlp,
            tr,
        ) = {
            let st = self.state.read(cx);
            let tr = st.translations.clone();
            let not_found = tr.t_or("notFound", "Not found").to_string();
            let checking_lbl = tr.t_or("checking", "Checking...").to_string();
            let yt_path = st
                .binaries
                .yt_dlp
                .as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| not_found.clone());
            let yt_ver = if self.reloading_binaries {
                checking_lbl.clone()
            } else {
                st.ytdlp_version.clone().unwrap_or_else(|| not_found.clone())
            };
            let ff_path = st
                .binaries
                .ffmpeg
                .as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| not_found.clone());
            let ff_ver = if self.reloading_binaries {
                checking_lbl.clone()
            } else {
                st.ffmpeg_version.clone().unwrap_or_else(|| not_found.clone())
            };
            let fp_ver = if self.reloading_binaries {
                checking_lbl
            } else {
                st.ffprobe_version
                    .clone()
                    .unwrap_or_else(|| not_found.clone())
            };
            let js_runtime = st.binaries.js_runtime.clone();
            let js_ver = st
                .js_runtime_version
                .clone()
                .unwrap_or_else(|| "Node.js".to_string());
            (
                st.config.clone(),
                st.resolved_proxy.clone(),
                yt_path,
                yt_ver,
                ff_path,
                ff_ver,
                fp_ver,
                js_runtime,
                js_ver,
                st.binaries.yt_dlp.is_some(),
                tr,
            )
        };

        let searching = !self.search_query.is_empty();
        let inactive_fg = theme.muted_foreground;
        let active_bg = theme.accent;
        let border = theme.border;

        let tab_general = PrefsTab::General.label(&tr);
        let tab_media = PrefsTab::Media.label(&tr);
        let tab_advanced = PrefsTab::Advanced.label(&tr);
        let tab_deps = PrefsTab::Dependencies.label(&tr);
        let learn_more_lbl = tr.t_or("learnMore", "Learn more").to_string();

        v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_start(cx)
            // ── Header: search + tabs ──
            .child(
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
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        Input::new(&self.search_input)
                                            .cleanable(true)
                                            .prefix(IconName::Search),
                                    ),
                            ),
                    )
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .gap_1()
                            .pb_3()
                            .border_b_1()
                            .border_color(border)
                            .children(PrefsTab::ALL.map(|tab| {
                                let is_active = !searching && self.active_tab == tab;
                                div()
                                    .id(SharedString::from(format!("prefs-tab-{}", tab.id())))
                                    .test_support()
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1p5()
                                    .rounded(theme.radius)
                                    .text_sm()
                                    .font_medium()
                                    .when(is_active, |d| d.bg(active_bg).text_color(white()))
                                    .when(!is_active, |d| {
                                        d.text_color(inactive_fg).hover(|s| s.bg(theme.secondary))
                                    })
                                    .when(searching, |d| d.opacity(0.5))
                                    .child(tab.label(&tr))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.active_tab = tab;
                                        cx.notify();
                                    }))
                            })),
                    ),
            )
            // ── Scrollable content ──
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
                            .pt_3()
                            .gap_4()
                            .smooth_y_scrollbar()
                            // ═══════════ General tab ═══════════
                            .when(self.show_tab(PrefsTab::General), |root| {
                                let mut rows = Vec::new();

                                let dl_label = tr.t_or("downloadLocation", "Download location");
                                let dl_cur = tr.t_or(
                                    "currentDownloadLocation",
                                    "Current download location",
                                );
                                let dl_btn = tr.t_or(
                                    "selectDownloadLocation",
                                    "Select Download Location",
                                );
                                if self.matches_search(
                                    "download location folder browse path",
                                    dl_label,
                                ) {
                                    rows.push(
                                        setting_row(
                                            dl_label,
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .whitespace_normal()
                                                .child(format!("{dl_cur} {}", cfg.download_path)),
                                            Button::new("pref-pick-dir")
                                                .outline()
                                                .with_size(Size::Small)
                                                .icon(IconName::FolderOpen)
                                                .label(dl_btn.to_string())
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.pick_download_folder(cx);
                                                })),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                let cfg_dir = user_data_dir();
                                let cfg_dir_label =
                                    tr.t_or("configLocation", "Config files location");
                                let cfg_dir_btn =
                                    tr.t_or("openConfigFolder", "Open Config Folder");
                                if self.matches_search(
                                    "config files folder directory settings path userData ytdownloader.json cookies",
                                    cfg_dir_label,
                                ) {
                                    let dir_str = cfg_dir.display().to_string();
                                    rows.push(
                                        setting_row(
                                            cfg_dir_label,
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .whitespace_normal()
                                                .child(dir_str),
                                            div().id("pref-open-config-dir").test_support().child(
                                                Button::new("pref-open-config-dir-btn")
                                                    .outline()
                                                    .with_size(Size::Small)
                                                    .icon(IconName::FolderOpen)
                                                    .label(cfg_dir_btn.to_string())
                                                    .on_click(move |_, _, _| {
                                                        let _ = std::fs::create_dir_all(&cfg_dir);
                                                        let _ = reveal_in_file_manager(&cfg_dir);
                                                    }),
                                            ),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                let lang_label = tr.t_or("selectLanguage", "Select Language");
                                if self.matches_search("language locale translation ui", lang_label)
                                {
                                    rows.push(
                                        setting_row(
                                            lang_label,
                                            div(),
                                            div().w(px(220.)).child(Select::new(&self.locale_select)),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                let theme_label = tr.t_or("theme", "Theme");
                                if self.matches_search(
                                    "theme color appearance dark light frappe onedark matrix github latte solarized gruvbox",
                                    theme_label,
                                ) {
                                    rows.push(
                                        setting_row(
                                            theme_label,
                                            div(),
                                            div().w(px(220.)).child(Select::new(&self.theme_select)),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                let zoom_label = tr.t_or("zoomLevel", "UI Zoom");
                                let zoom_sub = tr.t_or(
                                    "zoomLevelSubtitle",
                                    "Adjust the interface scale",
                                );
                                if self.matches_search(
                                    "zoom scale interface ui size font",
                                    &format!("{zoom_label} {zoom_sub}"),
                                ) {
                                    rows.push(
                                        setting_row(
                                            zoom_label,
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(zoom_sub.to_string()),
                                            div()
                                                .id("pref-zoom-select")
                                                .test_support()
                                                .w(px(220.))
                                                .child(Select::new(&self.zoom_select)),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                let md_label = tr.t_or(
                                    "maxActiveDownloads",
                                    "Maximum number of active downloads",
                                );
                                if self.matches_search(
                                    "max concurrent downloads parallel queue workers active",
                                    md_label,
                                ) {
                                    rows.push(
                                        setting_row(
                                            md_label,
                                            div(),
                                            div()
                                                .w(px(120.))
                                                .child(Input::new(&self.max_downloads_input)),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                let cf_label = tr.t_or(
                                    "concurrentFragments",
                                    "Concurrent fragments (download acceleration)",
                                );
                                let cf_desc = tr.t_or(
                                    "concurrentFragmentsSubtitle",
                                    "Number of simultaneous connection streams per video (default: 1)",
                                );
                                if self.matches_search(
                                    "concurrent fragments parallel dash hls streams",
                                    &format!("{cf_label} {cf_desc}"),
                                ) {
                                    rows.push(
                                        setting_row(
                                            cf_label,
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .whitespace_normal()
                                                .child(cf_desc.to_string()),
                                            div()
                                                .w(px(120.))
                                                .child(Input::new(&self.fragments_input)),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                let tray_label =
                                    tr.t_or("closeAppToTray", "Close app to system tray");
                                if self.matches_search("close system tray minimize", tray_label) {
                                    rows.push(
                                        setting_row(
                                            tray_label,
                                            div(),
                                            div().id("pref-close-tray").test_support().child(
                                                Switch::new("pref-close-tray-sw")
                                                    .checked(cfg.close_to_tray)
                                                    .on_click(cx.listener(
                                                        |this, checked: &bool, _, cx| {
                                                            this.state.update(cx, |st, cx| {
                                                                st.config.close_to_tray = *checked;
                                                                st.save();
                                                                cx.emit(AppStateEvent::SyncTray);
                                                            });
                                                            cx.notify();
                                                        },
                                                    )),
                                            ),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                let auto_scroll_label =
                                    tr.t_or("autoScrollDownloads", "Auto-scroll downloads");
                                let auto_scroll_desc = tr.t_or(
                                    "autoScrollSubtitle",
                                    "Automatically scroll to follow items currently downloading",
                                );
                                if self.matches_search(
                                    "auto scroll downloads list follow",
                                    &format!("{auto_scroll_label} {auto_scroll_desc}"),
                                ) {
                                    rows.push(
                                        setting_row(
                                            auto_scroll_label,
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .whitespace_normal()
                                                .child(auto_scroll_desc.to_string()),
                                            div().id("pref-auto-scroll").test_support().child(
                                                Switch::new("pref-auto-scroll-sw")
                                                    .checked(cfg.auto_scroll_downloads)
                                                    .on_click(cx.listener(
                                                        |this, checked: &bool, _, cx| {
                                                            this.state.update(cx, |st, _| {
                                                                st.config.auto_scroll_downloads =
                                                                    *checked;
                                                                st.save();
                                                            });
                                                            cx.notify();
                                                        },
                                                    )),
                                            ),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                let hk_label =
                                    tr.t_or("globalHotkeyEnabled", "Enable global hotkey");
                                let hk_desc = tr.t_or(
                                    "globalHotkeyDesc",
                                    "Brings the app to focus and pastes your clipboard URL",
                                );
                                if self.matches_search(
                                    "global hotkey shortcut keyboard paste focus",
                                    &format!("{hk_label} {hk_desc}"),
                                ) {
                                    rows.push(
                                        setting_row(
                                            hk_label,
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .whitespace_normal()
                                                .child(hk_desc.to_string()),
                                            div().id("pref-global-hotkey").test_support().child(
                                                Switch::new("pref-global-hotkey-sw")
                                                    .checked(cfg.global_hotkey_enabled)
                                                    .on_click(cx.listener(
                                                        |this, checked: &bool, _, cx| {
                                                            this.state.update(cx, |st, _| {
                                                                st.config.global_hotkey_enabled =
                                                                    *checked;
                                                                st.save();
                                                            });
                                                            cx.notify();
                                                        },
                                                    )),
                                            ),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );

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
                                    rows.push(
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
                                                .bg(theme.background)
                                                .text_xs()
                                                .font_medium()
                                                .text_center()
                                                .child(rec_text)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.recording_hotkey = true;
                                                    this.hotkey_focus.focus(window, cx);
                                                    cx.notify();
                                                }))
                                                .on_key_down(cx.listener(
                                                    |this, ev: &KeyDownEvent, _, cx| {
                                                        this.handle_hotkey_key_down(ev, cx);
                                                    },
                                                )),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                // Updates sub-card inside General
                                let updates_hdr = tr.t_or("updates", "Updates");
                                let auto_upd_label =
                                    tr.t_or("disableAutoUpdates", "Disable auto updates");
                                let auto_upd_sub = tr.t_or(
                                    "updatesSubtitle",
                                    "Automatically check for updates on startup",
                                );
                                let upd_ch_label = tr.t_or("updateChannel", "Update channel");
                                let upd_ch_sub = tr.t_or(
                                    "updateChannelSubtitle",
                                    "Choose between tested stable releases or early beta builds",
                                );
                                let check_upd_label =
                                    tr.t_or("checkForUpdates", "Check for updates");

                                let mut update_rows = Vec::new();
                                if self.matches_search(
                                    "updates auto disable startup",
                                    &format!("{updates_hdr} {auto_upd_label} {auto_upd_sub}"),
                                ) {
                                    update_rows.push(
                                        setting_row(
                                            auto_upd_label,
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .whitespace_normal()
                                                .child(auto_upd_sub.to_string()),
                                            div()
                                                .id("pref-auto-update-disabled")
                                                .test_support()
                                                .child(
                                                    Switch::new("pref-auto-update-disabled-sw")
                                                        .checked(!cfg.auto_update)
                                                        .on_click(cx.listener(
                                                            |this, checked: &bool, _, cx| {
                                                                this.state.update(cx, |st, _| {
                                                                    st.config.auto_update =
                                                                        !*checked;
                                                                    st.save();
                                                                });
                                                                cx.notify();
                                                            },
                                                        )),
                                                ),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }
                                if self.matches_search(
                                    "updates channel stable beta prerelease",
                                    &format!("{updates_hdr} {upd_ch_label} {upd_ch_sub}"),
                                ) {
                                    update_rows.push(
                                        setting_row(
                                            upd_ch_label,
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .whitespace_normal()
                                                .child(upd_ch_sub.to_string()),
                                            div()
                                                .id("pref-update-channel")
                                                .test_support()
                                                .w(px(220.))
                                                .child(Select::new(&self.update_channel_select)),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }
                                if self.matches_search(
                                    "updates check version release",
                                    &format!("{updates_hdr} {check_upd_label}"),
                                ) {
                                    let status_el = match &self.app_update_status {
                                        Some((msg, url_opt, is_err)) => h_flex_dir(cx)
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if *is_err {
                                                        theme.danger
                                                    } else {
                                                        theme.muted_foreground
                                                    })
                                                    .child(msg.clone()),
                                            )
                                            .when_some(url_opt.clone(), |row, url| {
                                                let dl_browser = tr
                                                    .t_or("downloadInBrowser", "Download in Browser")
                                                    .to_string();
                                                row.child(
                                                    Button::new("pref-open-app-release")
                                                        .link()
                                                        .with_size(Size::XSmall)
                                                        .icon(IconName::ExternalLink)
                                                        .label(dl_browser)
                                                        .on_click(move |_, _, cx| {
                                                            cx.open_url(&url);
                                                        }),
                                                )
                                            })
                                            .into_any_element(),
                                        None => div().into_any_element(),
                                    };
                                    update_rows.push(
                                        setting_row(
                                            check_upd_label,
                                            status_el,
                                            div().id("pref-check-updates").test_support().child(
                                                Button::new("pref-check-updates-btn")
                                                    .primary()
                                                    .with_size(Size::Small)
                                                    .label(check_upd_label.to_string())
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.check_for_app_updates(cx);
                                                    })),
                                            ),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                let mut out = root;
                                if !rows.is_empty() {
                                    let title = if searching { tab_general.as_str() } else { "" };
                                    out = out.child(section_card(title, cx).children(rows));
                                }
                                if !update_rows.is_empty() {
                                    out = out.child(
                                        section_card(updates_hdr, cx).children(update_rows),
                                    );
                                }
                                out
                            })
                            // ═══════════ Media tab ═══════════
                            .when(self.show_tab(PrefsTab::Media), |root| {
                                let mut rows = Vec::new();

                                let vq_label = tr.t_or(
                                    "preferredVideoQuality",
                                    "Preferred video quality",
                                );
                                if self.matches_search(
                                    "preferred video quality resolution 144 240 360 480 720 1080 1440 4k 8k",
                                    vq_label,
                                ) {
                                    rows.push(
                                        setting_row(
                                            vq_label,
                                            div(),
                                            div()
                                                .w(px(220.))
                                                .child(Select::new(&self.quality_select)),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }
                                let vc_label =
                                    tr.t_or("preferredVideoCodec", "Preferred video codec");
                                if self.matches_search(
                                    "preferred video codec h264 vp9 av1 mpeg avc",
                                    vc_label,
                                ) {
                                    rows.push(
                                        setting_row(
                                            vc_label,
                                            div(),
                                            div().w(px(220.)).child(Select::new(&self.codec_select)),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }
                                let af_label =
                                    tr.t_or("preferredAudioFormat", "Preferred audio format");
                                if self.matches_search(
                                    "preferred audio format mp3 aac m4a opus wav alac flac",
                                    af_label,
                                ) {
                                    rows.push(
                                        setting_row(
                                            af_label,
                                            div(),
                                            div()
                                                .w(px(220.))
                                                .child(Select::new(&self.audio_format_select)),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }
                                let smf_label = tr.t_or(
                                    "showMoreFormatOptions",
                                    "Show more format options",
                                );
                                if self.matches_search(
                                    "show more formats webm vp9 av1 bitrates",
                                    smf_label,
                                ) {
                                    rows.push(
                                        setting_row(
                                            smf_label,
                                            div(),
                                            Switch::new("pref-show-more")
                                                .checked(cfg.show_more_formats)
                                                .on_click(cx.listener(
                                                    |this, checked: &bool, _, cx| {
                                                        this.state.update(cx, |st, _| {
                                                            st.config.show_more_formats = *checked;
                                                            st.save();
                                                        });
                                                        cx.notify();
                                                    },
                                                )),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }
                                let et_label = tr.t_or("embedThumbnail", "Embed thumbnail");
                                if self.matches_search(
                                    "embed thumbnail cover art audio",
                                    et_label,
                                ) {
                                    rows.push(
                                        setting_row(
                                            et_label,
                                            div(),
                                            Switch::new("pref-embed-thumb")
                                                .checked(cfg.embed_thumbnail)
                                                .on_click(cx.listener(
                                                    |this, checked: &bool, _, cx| {
                                                        this.state.update(cx, |st, _| {
                                                            st.config.embed_thumbnail = *checked;
                                                            st.save();
                                                        });
                                                        cx.notify();
                                                    },
                                                )),
                                            cx,
                                        )
                                        .into_any_element(),
                                    );
                                }

                                if rows.is_empty() {
                                    root
                                } else {
                                    let title = if searching { tab_media.as_str() } else { "" };
                                    root.child(section_card(title, cx).children(rows))
                                }
                            })
                            // ═══════════ Advanced tab ═══════════
                            .when(self.show_tab(PrefsTab::Advanced), |root| {
                                let mut out = root;

                                // 1. Output Templates section (with Learn more + quick tags + presets + reset buttons)
                                let ot_hdr = tr.t_or("outputTemplates", "Output templates.");
                                let af_tmpl_label = tr.t_or(
                                    "audioFilenameTemplate",
                                    "Audio filename template",
                                );
                                let vf_label = tr.t_or(
                                    "videoFilenameTemplate",
                                    "Video filename template",
                                );
                                let pf_label = tr.t_or(
                                    "playlistFilenameFormat",
                                    "Filename template for playlists",
                                );
                                let pdir_label = tr.t_or(
                                    "playlistFolderNameFormat",
                                    "Folder name template for playlists",
                                );
                                let reset_lbl = tr.t_or("resetToDefault", "Reset to default");

                                let ot_header_match = self.matches_search(
                                    "output templates filename format tags presets",
                                    ot_hdr,
                                );
                                let show_audio_tpl = ot_header_match
                                    || self.matches_search(
                                        "audio filename template output",
                                        af_tmpl_label,
                                    );
                                let show_video_tpl = ot_header_match
                                    || self.matches_search(
                                        "video filename template output",
                                        vf_label,
                                    );
                                let show_pl_file_tpl = ot_header_match
                                    || self.matches_search(
                                        "playlist filename template format",
                                        pf_label,
                                    );
                                let show_pl_dir_tpl = ot_header_match
                                    || self.matches_search(
                                        "playlist folder template format subfolder",
                                        pdir_label,
                                    );

                                if show_audio_tpl
                                    || show_video_tpl
                                    || show_pl_file_tpl
                                    || show_pl_dir_tpl
                                {
                                    let title = if searching {
                                        format!("{tab_advanced} — {ot_hdr}")
                                    } else {
                                        ot_hdr.to_string()
                                    };
                                    let mut card = section_card("", cx).child(
                                        h_flex_dir(cx)
                                            .w_full()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(theme.foreground)
                                                    .child(title),
                                            )
                                            .child(learn_more_button(
                                                "learn-more-output-templates",
                                                &learn_more_lbl,
                                                URL_LEARN_MORE_OUTPUT_TEMPLATES,
                                            )),
                                    );

                                    // Quick Insert Tags + Presets
                                    let tags_lbl =
                                        tr.t_or("clickTagToInsert", "Quick insert tags:");
                                    let presets_lbl =
                                        tr.t_or("presetTemplates", "Preset templates:");
                                    card = card.child(
                                        v_flex()
                                            .w_full()
                                            .p_3()
                                            .gap_2()
                                            .rounded(theme.radius)
                                            .bg(theme.background)
                                            .border_1()
                                            .border_color(theme.border)
                                            .child(
                                                v_flex()
                                                    .w_full()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_medium()
                                                            .text_color(theme.muted_foreground)
                                                            .child(tags_lbl.to_string()),
                                                    )
                                                    .child(
                                                        h_flex_dir(cx)
                                                            .flex_wrap()
                                                            .gap_1p5()
                                                            .children(TEMPLATE_TAGS.iter().map(
                                                                |&(tag, _hint)| {
                                                                    div()
                                                                        .id(SharedString::from(
                                                                            format!(
                                                                                "tpl-tag-{tag}"
                                                                            ),
                                                                        ))
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded(theme.radius)
                                                                        .border_1()
                                                                        .border_color(theme.border)
                                                                        .bg(theme.secondary)
                                                                        .hover(|s| {
                                                                            s.bg(theme.accent)
                                                                                .text_color(white())
                                                                        })
                                                                        .text_xs()
                                                                        .font_family(
                                                                            "JetBrains Mono",
                                                                        )
                                                                        .child(tag)
                                                                        .on_click(cx.listener(
                                                                            move |this,
                                                                                  _,
                                                                                  window,
                                                                                  cx| {
                                                                                this.insert_template_tag(
                                                                                    tag, window, cx,
                                                                                );
                                                                            },
                                                                        ))
                                                                },
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                v_flex()
                                                    .w_full()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_medium()
                                                            .text_color(theme.muted_foreground)
                                                            .child(presets_lbl.to_string()),
                                                    )
                                                    .child(
                                                        h_flex_dir(cx)
                                                            .flex_wrap()
                                                            .gap_1p5()
                                                            .children(TEMPLATE_PRESETS.iter().map(
                                                                |&(name, preset)| {
                                                                    Button::new(SharedString::from(
                                                                        format!(
                                                                            "tpl-preset-{name}"
                                                                        ),
                                                                    ))
                                                                    .outline()
                                                                    .with_size(Size::XSmall)
                                                                    .label(name)
                                                                    .on_click(cx.listener(
                                                                        move |this,
                                                                              _,
                                                                              window,
                                                                              cx| {
                                                                            this.apply_template_preset(
                                                                                preset, window, cx,
                                                                            );
                                                                        },
                                                                    ))
                                                                },
                                                            )),
                                                    ),
                                            ),
                                    );

                                    if show_audio_tpl {
                                        card = card.child(template_row(
                                            "audio-tpl",
                                            af_tmpl_label,
                                            &self.audio_filename_input,
                                            reset_lbl,
                                            TemplateField::Audio,
                                            cx,
                                        ));
                                    }
                                    if show_video_tpl {
                                        card = card.child(template_row(
                                            "video-tpl",
                                            vf_label,
                                            &self.video_filename_input,
                                            reset_lbl,
                                            TemplateField::Video,
                                            cx,
                                        ));
                                    }
                                    if show_pl_file_tpl {
                                        card = card.child(template_row(
                                            "playlist-file-tpl",
                                            pf_label,
                                            &self.playlist_filename_input,
                                            reset_lbl,
                                            TemplateField::PlaylistFile,
                                            cx,
                                        ));
                                    }
                                    if show_pl_dir_tpl {
                                        card = card.child(template_row(
                                            "playlist-dir-tpl",
                                            pdir_label,
                                            &self.playlist_folder_input,
                                            reset_lbl,
                                            TemplateField::PlaylistFolder,
                                            cx,
                                        ));
                                    }

                                    out = out.child(card);
                                }

                                // 2. Cookies section (with Learn more + browser + multi-block Netscape)
                                let cookie_label =
                                    tr.t_or("selectCookieSource", "Select cookies source");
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
                                let show_cookie_src = self.matches_search(
                                    "cookie source authenticate age restricted private browser netscape",
                                    &format!("{cookie_label} {cookie_desc}"),
                                );
                                let show_browser = cfg.cookie_source == "browser"
                                    && (show_cookie_src
                                        || self.matches_search(
                                            "browser cookies profile chrome firefox edge brave safari chromium",
                                            browser_label,
                                        ));
                                let show_netscape = (cfg.cookie_source == "netscape"
                                    || cfg.cookie_source == "file")
                                    && (show_cookie_src
                                        || self.matches_search(
                                            "netscape cookies txt file paste domain block",
                                            netscape_label,
                                        ));

                                if show_cookie_src || show_browser || show_netscape {
                                    let mut card = section_card("", cx);
                                    if show_cookie_src {
                                        card = card.child(
                                            h_flex_dir(cx)
                                                .w_full()
                                                .items_center()
                                                .justify_between()
                                                .gap_4()
                                                .child(
                                                    v_flex()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_start(cx)
                                                        .gap_0p5()
                                                        .child(
                                                            h_flex_dir(cx)
                                                                .items_center()
                                                                .gap_2()
                                                                .flex_wrap()
                                                                .child(
                                                                    div()
                                                                        .text_sm()
                                                                        .text_color(theme.foreground)
                                                                        .child(
                                                                            cookie_label
                                                                                .to_string(),
                                                                        ),
                                                                )
                                                                .child(learn_more_button(
                                                                    "learn-more-cookies",
                                                                    &learn_more_lbl,
                                                                    URL_LEARN_MORE_COOKIES,
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(theme.muted_foreground)
                                                                .whitespace_normal()
                                                                .child(cookie_desc.to_string()),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .w(px(220.))
                                                        .child(Select::new(&self.cookie_source_select)),
                                                ),
                                        );
                                    }
                                    if show_browser {
                                        card = card.child(setting_row(
                                            browser_label,
                                            div(),
                                            div()
                                                .w(px(220.))
                                                .child(Select::new(&self.browser_select)),
                                            cx,
                                        ));
                                    }
                                    if show_netscape {
                                        let add_lbl =
                                            tr.t_or("addCookieBlock", "+ Add Cookie Block");
                                        let remove_lbl =
                                            tr.t_or("remove", "Remove").to_string();
                                        let no_dom_lbl = tr
                                            .t_or("noDomainDetected", "No domain detected")
                                            .to_string();
                                        let blocks_ui = self.cookie_blocks.iter().enumerate().map(
                                            |(idx, block)| {
                                                let content = block.input.read(cx).value();
                                                let domains = extract_domains_from_netscape(&content);
                                                let badge = if domains.is_empty() {
                                                    no_dom_lbl.clone()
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
                                                    .bg(theme.background)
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
                                                                    .text_xs()
                                                                    .font_medium()
                                                                    .text_color(
                                                                        if domains.is_empty() {
                                                                            theme.muted_foreground
                                                                        } else {
                                                                            theme.foreground
                                                                        },
                                                                    )
                                                                    .whitespace_normal()
                                                                    .child(badge),
                                                            )
                                                            .child(
                                                                Button::new(SharedString::from(
                                                                    format!(
                                                                        "pref-rm-cookie-{idx}"
                                                                    ),
                                                                ))
                                                                .danger()
                                                                .with_size(Size::XSmall)
                                                                .label(remove_lbl.clone())
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.remove_cookie_block(
                                                                            idx, window, cx,
                                                                        );
                                                                    },
                                                                )),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .w_full()
                                                            .h(px(110.))
                                                            .child(Textarea::new(&block.input)),
                                                    )
                                            },
                                        );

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
                                                                .text_sm()
                                                                .font_semibold()
                                                                .text_color(theme.foreground)
                                                                .child(netscape_label.to_string()),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("pref-add-cookie-block")
                                                                .test_support()
                                                                .child(
                                                                    Button::new(
                                                                        "pref-add-cookie-block-btn",
                                                                    )
                                                                    .outline()
                                                                    .with_size(Size::Small)
                                                                    .label(add_lbl.to_string())
                                                                    .on_click(cx.listener(
                                                                        |this, _, window, cx| {
                                                                            this.add_cookie_block(
                                                                                window, cx,
                                                                            );
                                                                        },
                                                                    )),
                                                                ),
                                                        ),
                                                )
                                                .children(blocks_ui),
                                        );
                                    }
                                    out = out.child(card);
                                }

                                // 3. Network Proxy section (Type + System status or Host/Port/User/Pass)
                                let proxy_label = tr.t_or("networkProxy", "Network Proxy");
                                let proxy_desc =
                                    tr.t_or("networkProxyDesc", "Route downloads through a proxy server");
                                let proxy_type_label = tr.t_or("proxyType", "Proxy Type");
                                let proxy_type_desc =
                                    tr.t_or("proxyTypeDesc", "HTTP or SOCKS5 proxy");
                                let sys_lbl = tr.t_or("systemProxy", "System Proxy");
                                let none_lbl =
                                    tr.t_or("noSystemProxyDetected", "None (Direct connection)");

                                if self.matches_search(
                                    "proxy mode network system custom route socks5 http https host port username password",
                                    &format!("{proxy_label} {proxy_desc} {proxy_type_label}"),
                                ) {
                                    let mut card = section_card(proxy_label, cx)
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(proxy_desc.to_string()),
                                        )
                                        .child(setting_row(
                                            proxy_type_label,
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(proxy_type_desc.to_string()),
                                            div()
                                                .w(px(220.))
                                                .child(Select::new(&self.proxy_mode_select)),
                                            cx,
                                        ));

                                    if cfg.proxy_mode == "system" {
                                        card = card.child(setting_row(
                                            sys_lbl,
                                            div(),
                                            div()
                                                .text_xs()
                                                .font_family("JetBrains Mono")
                                                .text_color(theme.muted_foreground)
                                                .child(
                                                    detected_proxy
                                                        .as_deref()
                                                        .unwrap_or(none_lbl)
                                                        .to_string(),
                                                ),
                                            cx,
                                        ));
                                    } else if is_custom_proxy_mode(&cfg.proxy_mode) {
                                        let host_lbl = tr.t_or("proxyHost", "Host").to_string();
                                        let port_lbl = tr.t_or("proxyPort", "Port").to_string();
                                        let user_lbl = tr
                                            .t_or("proxyUsername", "Username (optional)")
                                            .to_string();
                                        let pass_lbl = tr
                                            .t_or("proxyPassword", "Password (optional)")
                                            .to_string();
                                        card = card.child(
                                            v_flex()
                                                .id("pref-custom-proxy-fields")
                                                .test_support()
                                                .w_full()
                                                .pt_2()
                                                .gap_2()
                                                .border_t_1()
                                                .border_color(theme.border)
                                                .child(
                                                    h_flex_dir(cx)
                                                        .w_full()
                                                        .gap_3()
                                                        .child(labeled_input(
                                                            host_lbl,
                                                            Input::new(&self.proxy_host_input),
                                                            cx,
                                                        ))
                                                        .child(
                                                            v_flex()
                                                                .w(px(130.))
                                                                .gap_1()
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(
                                                                            theme.muted_foreground,
                                                                        )
                                                                        .child(port_lbl),
                                                                )
                                                                .child(Input::new(
                                                                    &self.proxy_port_input,
                                                                )),
                                                        ),
                                                )
                                                .child(
                                                    h_flex_dir(cx)
                                                        .w_full()
                                                        .gap_3()
                                                        .child(labeled_input(
                                                            user_lbl,
                                                            Input::new(&self.proxy_user_input),
                                                            cx,
                                                        ))
                                                        .child(labeled_input(
                                                            pass_lbl,
                                                            Input::new(&self.proxy_pass_input)
                                                                .mask_toggle(),
                                                            cx,
                                                        )),
                                                ),
                                        );
                                    }
                                    out = out.child(card);
                                }

                                // 4. Custom yt-dlp options (with Learn more)
                                let ca_label =
                                    tr.t_or("customArgsTxt", "Set custom yt-dlp options.");
                                if self.matches_search(
                                    "custom yt-dlp args arguments sponsorblock options",
                                    ca_label,
                                ) {
                                    out = out.child(
                                        section_card("", cx)
                                            .child(
                                                h_flex_dir(cx)
                                                    .w_full()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .text_color(theme.foreground)
                                                            .child(ca_label.to_string()),
                                                    )
                                                    .child(learn_more_button(
                                                        "learn-more-ytdlp-args",
                                                        &learn_more_lbl,
                                                        URL_LEARN_MORE_YTDLP_ARGS,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .h(px(84.))
                                                    .child(Textarea::new(&self.custom_args_input)),
                                            ),
                                    );
                                }

                                out
                            })
                            // ═══════════ Dependencies tab ═══════════
                            .when(self.show_tab(PrefsTab::Dependencies), |root| {
                                let mut out = root;
                                let dep_src_lbl = tr.t_or("dependencySource", "Source");
                                let path_lbl = tr.t_or("path", "Path:");

                                // 1. yt-dlp card
                                let ytdlp_sub =
                                    tr.t_or("ytdlpSubtitle", "Video & audio download engine");
                                if self.matches_search(
                                    "yt-dlp source channel nightly stable master version binary bundled system path update install download",
                                    ytdlp_sub,
                                ) {
                                    let locate_lbl = tr.t_or("locateBinary", "Browse for yt-dlp...");
                                    let update_lbl = if self.updating_ytdlp {
                                        tr.t_or("checking", "Checking...")
                                    } else if has_ytdlp {
                                        tr.t_or("update", "Update")
                                    } else {
                                        tr.t_or("download", "Download")
                                    };
                                    let channel_hdr = tr.t_or("ytDlpChannel", "Channel");
                                    let active_lbl = tr.t_or("active", "Active");

                                    let mut card = section_card(if searching { &tab_deps } else { "" }, cx)
                                        .child(dep_card_header(
                                            Some("images/yt-dlp.png"),
                                            "yt-dlp",
                                            &yt_ver,
                                            ytdlp_sub,
                                            cx,
                                        ))
                                        .child(setting_row(
                                            dep_src_lbl,
                                            div(),
                                            h_flex_dir(cx)
                                                .gap_2()
                                                .flex_wrap()
                                                .child(
                                                    div()
                                                        .w(px(200.))
                                                        .child(Select::new(&self.ytdlp_source_select)),
                                                )
                                                .child(
                                                    Button::new("pref-pick-ytdlp")
                                                        .outline()
                                                        .with_size(Size::Small)
                                                        .label(locate_lbl.to_string())
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.pick_ytdlp_binary(cx);
                                                        })),
                                                )
                                                .child(
                                                    Button::new("pref-update-ytdlp")
                                                        .outline()
                                                        .with_size(Size::Small)
                                                        .label(update_lbl.to_string())
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.run_ytdlp_update(cx);
                                                        })),
                                                ),
                                            cx,
                                        ));

                                    if cfg.ytdlp_source != "system" {
                                        card = card.child(
                                            v_flex()
                                                .w_full()
                                                .pt_2()
                                                .gap_1p5()
                                                .border_t_1()
                                                .border_color(theme.border)
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(theme.muted_foreground)
                                                        .child(channel_hdr.to_string()),
                                                )
                                                .children(YTDLP_CHANNELS.iter().map(
                                                    |&(id, lbl_k, lbl_fb, desc_k, desc_fb)| {
                                                        let selected = cfg.ytdlp_channel == id;
                                                        let lbl = tr.t_or(lbl_k, lbl_fb);
                                                        let desc = tr.t_or(desc_k, desc_fb);
                                                        h_flex_dir(cx)
                                                            .id(SharedString::from(format!(
                                                                "pref-ytdlp-channel-{id}"
                                                            )))
                                                            .test_support()
                                                            .cursor_pointer()
                                                            .w_full()
                                                            .p_2p5()
                                                            .items_center()
                                                            .justify_between()
                                                            .gap_3()
                                                            .rounded(theme.radius)
                                                            .border_1()
                                                            .border_color(if selected {
                                                                theme.primary
                                                            } else {
                                                                theme.border
                                                            })
                                                            .bg(if selected {
                                                                theme.accent.opacity(0.2)
                                                            } else {
                                                                theme.background
                                                            })
                                                            .hover(|s| s.bg(theme.background))
                                                            .child(
                                                                v_flex()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .text_start(cx)
                                                                    .gap_0p5()
                                                                    .child(
                                                                        div()
                                                                            .text_sm()
                                                                            .font_medium()
                                                                            .child(lbl.to_string()),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .text_xs()
                                                                            .text_color(
                                                                                theme
                                                                                    .muted_foreground,
                                                                            )
                                                                            .whitespace_normal()
                                                                            .child(
                                                                                desc.to_string(),
                                                                            ),
                                                                    ),
                                                            )
                                                            .when(selected, |row| {
                                                                row.child(
                                                                    div()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded(theme.radius)
                                                                        .bg(theme.primary)
                                                                        .text_color(white())
                                                                        .text_xs()
                                                                        .font_semibold()
                                                                        .child(
                                                                            active_lbl.to_string(),
                                                                        ),
                                                                )
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.switch_ytdlp_channel(
                                                                        id, cx,
                                                                    );
                                                                },
                                                            ))
                                                    },
                                                )),
                                        );
                                    }

                                    if let Some((msg, is_err)) = &self.ytdlp_update_status {
                                        card = card.child(
                                            div()
                                                .text_xs()
                                                .text_color(if *is_err {
                                                    theme.danger
                                                } else {
                                                    theme.success
                                                })
                                                .whitespace_normal()
                                                .child(msg.clone()),
                                        );
                                    }

                                    card = card.child(dep_card_footer(
                                        path_lbl,
                                        &yt_path,
                                        "pref-link-ytdlp-github",
                                        "yt-dlp/yt-dlp",
                                        URL_YTDLP_GITHUB,
                                        cx,
                                    ));
                                    out = out.child(card);
                                }

                                // 2. ffmpeg & ffprobe card
                                let ffmpeg_sub = tr.t_or(
                                    "ffmpegSubtitle",
                                    "Media converter, multiplexer & stream prober",
                                );
                                if self.matches_search(
                                    "ffmpeg ffprobe source binary bundled system path media converter version",
                                    ffmpeg_sub,
                                ) {
                                    let ff_ver_lbl =
                                        tr.t_or("ffmpegVersionLabel", "ffmpeg version");
                                    let fp_ver_lbl =
                                        tr.t_or("ffprobeVersionLabel", "ffprobe version");
                                    let card = section_card("", cx)
                                        .child(dep_card_header(
                                            Some("images/ffmpeg.png"),
                                            "ffmpeg & ffprobe",
                                            &ff_ver,
                                            ffmpeg_sub,
                                            cx,
                                        ))
                                        .child(setting_row(
                                            dep_src_lbl,
                                            div(),
                                            div()
                                                .w(px(220.))
                                                .child(Select::new(&self.ffmpeg_source_select)),
                                            cx,
                                        ))
                                        .child(setting_row(
                                            ff_ver_lbl,
                                            div(),
                                            div()
                                                .text_xs()
                                                .font_family("JetBrains Mono")
                                                .text_color(theme.muted_foreground)
                                                .child(ff_ver),
                                            cx,
                                        ))
                                        .child(setting_row(
                                            fp_ver_lbl,
                                            div(),
                                            div()
                                                .text_xs()
                                                .font_family("JetBrains Mono")
                                                .text_color(theme.muted_foreground)
                                                .child(fp_ver),
                                            cx,
                                        ))
                                        .child(dep_card_footer(
                                            path_lbl,
                                            &ff_path,
                                            "pref-link-ffmpeg-web",
                                            "ffmpeg.org",
                                            URL_FFMPEG_WEBSITE,
                                            cx,
                                        ));
                                    out = out.child(card);
                                }

                                // 3. JS Runtime card
                                let js_hdr = tr.t_or("jsRuntime", "JS Runtime");
                                let js_sub = tr.t_or(
                                    "jsRuntimeSubtitle",
                                    "JavaScript execution environment for extractors",
                                );
                                if self.matches_search(
                                    "js runtime node deno javascript extractor",
                                    &format!("{js_hdr} {js_sub}"),
                                ) {
                                    let js_src =
                                        tr.t_or("appBundledNode", "App bundled (Node.js)");
                                    let js_desc = tr.t_or(
                                        "builtinRuntimeDesc",
                                        "Built-in runtime environment",
                                    );
                                    let active_lbl = tr.t_or("active", "Active");
                                    let runtime_title = if js_runtime
                                        .as_deref()
                                        .is_some_and(|s| s.starts_with("deno:"))
                                    {
                                        "Deno"
                                    } else {
                                        "Node.js"
                                    };
                                    let mut card = section_card("", cx)
                                        .id("pref-js-runtime-card")
                                        .test_support()
                                        .child(dep_card_header(
                                            None,
                                            js_hdr,
                                            &js_ver,
                                            js_sub,
                                            cx,
                                        ))
                                        .child(setting_row(
                                            dep_src_lbl,
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(js_desc.to_string()),
                                            h_flex_dir(cx)
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_medium()
                                                        .child(format!("{runtime_title} • {js_src}")),
                                                )
                                                .child(
                                                    div()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded(theme.radius)
                                                        .bg(theme.primary)
                                                        .text_color(white())
                                                        .text_xs()
                                                        .font_semibold()
                                                        .child(active_lbl.to_string()),
                                                ),
                                            cx,
                                        ));
                                    if let Some(rt_path) = js_runtime {
                                        card = card.child(
                                            div()
                                                .pt_2()
                                                .border_t_1()
                                                .border_color(theme.border)
                                                .text_xs()
                                                .font_family("JetBrains Mono")
                                                .text_color(theme.muted_foreground)
                                                .whitespace_normal()
                                                .child(format!("{path_lbl} {rt_path}")),
                                        );
                                    }
                                    out = out.child(card);
                                }

                                out
                            }),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn learn_more_button(id: &'static str, label: &str, url: &'static str) -> impl IntoElement {
    div().id(id).test_support().child(
        Button::new(SharedString::from(format!("{id}-btn")))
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
        .p_4()
        .gap_3()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary);

    if title.is_empty() {
        card
    } else {
        card.child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(theme.foreground)
                .child(title.to_string()),
        )
    }
}

fn setting_row(
    label: &str,
    description: impl IntoElement,
    control: impl IntoElement,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let theme = cx.theme();
    h_flex_dir(cx)
        .w_full()
        .items_center()
        .justify_between()
        .gap_4()
        .pt_2()
        .border_t_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .text_start(cx)
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.foreground)
                        .whitespace_normal()
                        .child(label.to_string()),
                )
                .child(description),
        )
        .child(control)
}

fn template_row(
    id_prefix: &'static str,
    label: &str,
    input: &Entity<InputState>,
    reset_label: &str,
    field: TemplateField,
    cx: &mut Context<PrefsView>,
) -> impl IntoElement {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .pt_2()
        .gap_1p5()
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
                        .text_sm()
                        .text_color(theme.foreground)
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("pref-reset-{id_prefix}")))
                        .test_support()
                        .child(
                            Button::new(SharedString::from(format!("pref-reset-btn-{id_prefix}")))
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
                .child(Input::new(input)),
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
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(input)
}

fn dep_card_header(
    icon_asset: Option<&'static str>,
    title: &str,
    version: &str,
    subtitle: &str,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let theme = cx.theme();
    h_flex_dir(cx)
        .w_full()
        .items_center()
        .gap_3()
        .when_some(icon_asset, |row, asset| {
            row.child(img(asset).size(px(32.)).rounded(theme.radius))
        })
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .text_start(cx)
                .gap_0p5()
                .child(
                    h_flex_dir(cx)
                        .items_center()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(theme.foreground)
                                .child(title.to_string()),
                        )
                        .child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded(theme.radius)
                                .bg(theme.background)
                                .border_1()
                                .border_color(theme.border)
                                .text_xs()
                                .font_family("JetBrains Mono")
                                .text_color(theme.muted_foreground)
                                .child(version.to_string()),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .whitespace_normal()
                        .child(subtitle.to_string()),
                ),
        )
}

fn dep_card_footer(
    path_lbl: &str,
    path_val: &str,
    link_id: &'static str,
    link_label: &'static str,
    url: &'static str,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let theme = cx.theme();
    h_flex_dir(cx)
        .w_full()
        .pt_2()
        .items_center()
        .justify_between()
        .gap_3()
        .border_t_1()
        .border_color(theme.border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .font_family("JetBrains Mono")
                .text_color(theme.muted_foreground)
                .whitespace_normal()
                .child(format!("{path_lbl} {path_val}")),
        )
        .child(
            Button::new(link_id)
                .link()
                .with_size(Size::XSmall)
                .icon(IconName::ExternalLink)
                .label(link_label)
                .on_click(move |_, _, cx| {
                    cx.open_url(url);
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{Bounds, TestAppContext, WindowBounds, WindowOptions, point, size};

    use crate::assets::register_app_fonts;

    fn open_prefs(cx: &mut TestAppContext) -> (gpui_kit::WindowHandle<Root>, Entity<PrefsView>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            register_app_fonts(cx);
            let mut st = AppState::load();
            st.config = AppConfig::default();
            apply_theme(&st.config.theme, cx);
            st.sync_layout_direction(cx);
            let state = cx.new(|_| st);
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1020.), px(760.)));
            let (win, view) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| PrefsView::new(state, window, cx)),
            )
            .expect("open test PrefsView window");
            (win.downcast::<Root>().expect("Root window"), view)
        })
    }

    #[gpui_kit::test]
    fn renders_all_tabs_learn_more_buttons_and_new_controls(cx: &mut TestAppContext) {
        let (window, view) = open_prefs(cx);

        cx.update_window(window.into(), |_, window, cx| {
            // General tab
            window.render_frame(cx);
            assert!(window.try_find("pref-open-config-dir").is_some());
            assert!(window.try_find("pref-zoom-select").is_some());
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
            view.update(cx, |v, cx| {
                v.active_tab = PrefsTab::Dependencies;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("pref-ytdlp-channel-nightly").is_some());
            assert!(window.try_find("pref-ytdlp-channel-stable").is_some());
            assert!(window.try_find("pref-ytdlp-channel-master").is_some());
            assert!(window.try_find("pref-js-runtime-card").is_some());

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
}
