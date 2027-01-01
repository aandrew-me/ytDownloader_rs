//! Original ytDownloader fonts, PNG images, and SVG icons (`../ytDownloader/assets/` & `html/index.html`).

use std::borrow::Cow;

use gpui_kit::assets::AllAssets;
use gpui_kit::component::IconNamed;
use gpui_kit::{
    App, AssetSource, Img, IntoElement as _, ObjectFit, Result, SharedString, Styled as _,
    StyledImage as _, img,
};

const INTER_TTF: &[u8] = include_bytes!("../assets/fonts/Inter.ttf");
const UBUNTU_TTF: &[u8] = include_bytes!("../assets/fonts/Ubuntu-Regular.ttf");
const JETBRAINS_MONO_TTF: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");
pub(crate) const APP_ICON_PNG: &[u8] = include_bytes!("../assets/images/icon.png");

/// Returns `true` if `url` is an `http://` or `https://` URL safe to fetch or open externally.
pub fn is_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.starts_with("http://") || trimmed.starts_with("https://")
}

/// Renders a remote thumbnail with `images/thumb.png` shown while loading or on failure.
pub fn thumbnail_img(url: &str) -> Img {
    let fallback = || {
        img("images/thumb.png")
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    };
    if is_http_url(url) {
        crate::thumbnail_cache::remote_image(url.trim())
            .size_full()
            .object_fit(ObjectFit::Cover)
            .with_loading(fallback)
            .with_fallback(fallback)
    } else {
        img("images/thumb.png")
            .size_full()
            .object_fit(ObjectFit::Cover)
    }
}

/// Registers original `Inter`, `Ubuntu`, and `JetBrains Mono` fonts with GPUI's text system.
pub fn register_app_fonts(cx: &App) {
    let _ = cx.text_system().add_fonts(vec![
        Cow::Borrowed(INTER_TTF),
        Cow::Borrowed(UBUNTU_TTF),
        Cow::Borrowed(JETBRAINS_MONO_TTF),
    ]);
}

/// App icon roles backed by embedded artwork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppIcon {
    NavHome,
    NavSearch,
    NavBrowser,
    NavPlaylist,
    NavSubscriptions,
    NavCompressor,
    NavHistory,
    NavPreferences,
    NavLogs,
    NavAbout,
    NavCollapseLeft,
    NavCollapseRight,
    NavTheme,
    Bolt,
    Folder,
    Video,
    Music,
    Sliders,
    DownloadCloud,
    Trash,
}

impl IconNamed for AppIcon {
    fn path(self) -> SharedString {
        match self {
            Self::NavHome => "svg/nav-home.svg",
            Self::NavBrowser => "svg/nav-browser.svg",
            Self::NavSearch => "svg/nav-search.svg",
            Self::NavPlaylist => "svg/nav-playlist.svg",
            Self::NavSubscriptions => "svg/nav-subscriptions.svg",
            Self::NavCompressor => "svg/nav-compressor.svg",
            Self::NavHistory => "svg/nav-history.svg",
            Self::NavPreferences => "svg/nav-preferences.svg",
            Self::NavLogs => "svg/nav-logs.svg",
            Self::NavAbout => "svg/nav-about.svg",
            Self::NavCollapseLeft => "svg/nav-collapse-left.svg",
            Self::NavCollapseRight => "svg/nav-collapse-right.svg",
            Self::NavTheme => "svg/nav-theme.svg",
            Self::Bolt => "svg/bolt.svg",
            Self::Folder => "svg/folder.svg",
            Self::Video => "svg/video.svg",
            Self::Music => "svg/music.svg",
            Self::Sliders => "svg/sliders.svg",
            Self::DownloadCloud => "svg/download-cloud.svg",
            Self::Trash => "svg/trash.svg",
        }
        .into()
    }
}

const CUSTOM_ASSETS: &[(&str, &[u8])] = &[
    // Browser shortcut artwork ported from the Electron app.
    ("svg/browser-home.svg",br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M3 10 12 3l9 7v11h-7v-7h-4v7H3z"/></svg>"#),
    ("svg/browser-go.svg",br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M5 5v8h14m-5-5 5 5-5 5"/></svg>"#),
    ("svg/browser-privacy.svg",br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2 3 6v6q0 6 9 10 9-4 9-10V6z M8 12l3 3 5-6"/></svg>"#),
    ("svg/browser-media.svg",br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M5 4h14q3 0 3 3v10q0 3-3 3H5q-3 0-3-3V7q0-3 3-3z M10 9v6l5-3z"/></svg>"#),
    ("svg/browser-youtube.svg",br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><mask id="cut"><rect width="24" height="24" fill="white"/><path fill="black" d="M10 8v8l6-4z"/></mask></defs><g mask="url(#cut)"><rect x="1" y="4" width="22" height="16" rx="5"/></g></svg>"##),
    ("svg/browser-instagram.svg",br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="2.2"><rect x="2" y="2" width="20" height="20" rx="6"/><circle cx="12" cy="12" r="4.6"/></g><circle cx="18" cy="6" r="1.3"/></svg>"##),
    ("svg/browser-tiktok.svg",br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M13 2h3.5a5 5 0 0 0 5 5v3.6a9 9 0 0 1-5-1.6v6.6A6.6 6.6 0 1 1 10 9v3.6a3 3 0 1 0 3 3z"/></svg>"##),
    ("svg/browser-soundcloud.svg",br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M10 7a6.6 6.6 0 0 1 11 4 3.6 3.6 0 0 1-1 7H10z"/><path fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" d="M2 13v3m3-5v6m3-8v8"/></svg>"##),
    ("svg/browser-twitch.svg",br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill-rule="evenodd" d="M4 2h18v13l-6 6h-5l-3 3v-3H2V6zm2 2v13h4v3l3-3h4l3-3V4zm4 3h2v6h-2zm5 0h2v6h-2z"/></svg>"##),
    ("svg/browser-facebook.svg",br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><mask id="cut"><rect width="24" height="24" fill="white"/><path fill="black" d="M14 23v-9h3l.5-3.5H14V9q0-2 2-2h1.7V4H15q-5 0-5 5v1.5H7V14h3v9z"/></mask></defs><g mask="url(#cut)"><circle cx="12" cy="12" r="11"/></g></svg>"##),
    // Original PNGs
    ("images/icon.png", APP_ICON_PNG),
    ("images/yt-dlp.png", include_bytes!("../assets/images/yt-dlp.png")),
    ("images/ffmpeg.png", include_bytes!("../assets/images/ffmpeg.png")),
    ("images/thumb.png", include_bytes!("../assets/images/thumb.png")),
    ("images/close.png", include_bytes!("../assets/images/close.png")),
    ("images/external-link.png", include_bytes!("../assets/images/external-link.png")),
    ("images/up-arrow.png", include_bytes!("../assets/images/up-arrow.png")),
    (
        "svg/search-button-highlight.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 56 56"><defs><radialGradient id="highlight" cx="30%" cy="30%" r="99%"><stop stop-color="white"/><stop offset="1" stop-color="white" stop-opacity="0"/></radialGradient></defs><circle cx="28" cy="28" r="28" fill="url(#highlight)"/></svg>"#,
    ),
    (
        "svg/search-submit.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.2" stroke-linecap="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>"#,
    ),
    // Original inline SVGs from html/index.html
    (
        "svg/nav-collapse-left.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="m12 6-6 6 6 6m6-12-6 6 6 6"/></svg>"#,
    ),
    (
        "svg/nav-collapse-right.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(180 12 12)"><path d="m12 6-6 6 6 6m6-12-6 6 6 6"/></g></svg>"#,
    ),
    (
        "svg/nav-home.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12m-5-5 5 5 5-5M4 16v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3"/></svg>"#,
    ),
    (
        "svg/nav-browser.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75"><circle cx="12" cy="12" r="10"/><ellipse cx="12" cy="12" rx="4" ry="10"/><path d="M2 12h20"/></svg>"#,
    ),
    (
        "svg/nav-search.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>"#,
    ),
    (
        "svg/nav-playlist.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M3 5h18M3 11h9M3 17h6"/><path d="m15 12 6 4-6 4z"/></svg>"#,
    ),
    (
        "svg/nav-subscriptions.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M8 3h8M5 6h14"/><rect x="3" y="9" width="18" height="12" rx="2"/><path d="m10 12 5 3-5 3z"/></svg>"#,
    ),
    (
        "svg/nav-history.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M3 4v5h5M3.6 9a9 9 0 1 1 .8 8M12 7v5l3.5 2"/></svg>"#,
    ),
    (
        "svg/nav-compressor.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="m3 3 6 6M9 4v5H4m17-6-6 6m0-5v5h5M3 21l6-6m0 5v-5H4m17 6-6-6m0 5v-5h5"/></svg>"#,
    ),
    (
        "svg/nav-preferences.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7h3m6 0h9M3 17h9m6 0h3"/><circle cx="9" cy="7" r="3"/><circle cx="15" cy="17" r="3"/></svg>"#,
    ),
    (
        "svg/nav-logs.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="m7 9 3 3-3 3m6 0h4"/></svg>"#,
    ),
    (
        "svg/nav-about.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="12" y1="16" x2="12" y2="12"/><line x1="12" y1="8" x2="12.01" y2="8"/></svg>"#,
    ),
    (
        "svg/nav-theme.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2a10 10 0 1 0 0 20c2 0 2.8-1.7 1.8-3.2S13.5 15 16 15h2a4 4 0 0 0 4-4c0-5-4.5-9-10-9Z"/><path d="M6.5 12h.2M9 7.5h.2M14 6.5h.2M17.5 10h.2" stroke-width="2.8"/></svg>"#,
    ),
    (
        "svg/bolt.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>"#,
    ),
    (
        "svg/folder.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>"#,
    ),
    (
        "svg/trash.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 6h14"/><path d="M9 6V4h6v2"/><path d="m17 6-.8 14H7.8L7 6"/><path d="M10 11v5M14 11v5"/></svg>"#,
    ),
    (
        "svg/video.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m16 13 5.223 3.482a.5.5 0 0 0 .777-.416V7.87a.5.5 0 0 0-.752-.432L16 10.5"/><rect x="2" y="6" width="14" height="12" rx="2"/></svg>"#,
    ),
    (
        "svg/music.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>"#,
    ),
    (
        "svg/sliders.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="1" y1="14" x2="7" y2="14"/><line x1="9" y1="8" x2="15" y2="8"/><line x1="17" y1="16" x2="23" y2="16"/></svg>"#,
    ),
    (
        "svg/download-cloud.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>"#,
    ),
];

/// Composite asset source serving embedded original PNG/SVG icons plus `gpui_kit::assets::AllAssets`.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = CUSTOM_ASSETS.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items: Vec<SharedString> = CUSTOM_ASSETS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect();
        if let Ok(extra) = AllAssets.list(path) {
            items.extend(extra);
        }
        Ok(items)
    }
}
