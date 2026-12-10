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
        img(url.trim().to_string())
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

/// Custom icon paths sourced directly from `../ytDownloader/html/index.html`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppIcon {
    NavHome,
    NavSearch,
    NavPlaylist,
    NavCompressor,
    NavHistory,
    NavPreferences,
    NavLogs,
    NavAbout,
    SidebarClose,
    SidebarOpen,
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
            Self::NavSearch => "svg/nav-search.svg",
            Self::NavPlaylist => "svg/nav-playlist.svg",
            Self::NavCompressor => "svg/nav-compressor.svg",
            Self::NavHistory => "svg/nav-history.svg",
            Self::NavPreferences => "svg/nav-preferences.svg",
            Self::NavLogs => "svg/nav-logs.svg",
            Self::NavAbout => "svg/nav-about.svg",
            Self::SidebarClose => "svg/sidebar-close.svg",
            Self::SidebarOpen => "svg/sidebar-open.svg",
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
        "svg/nav-home.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m3 9 9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><polyline points="9 22 9 12 15 12 15 22"/></svg>"#,
    ),
    (
        "svg/nav-search.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>"#,
    ),
    (
        "svg/nav-playlist.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="8" y1="6" x2="21" y2="6"/><line x1="8" y1="12" x2="21" y2="12"/><line x1="8" y1="18" x2="21" y2="18"/><line x1="3" y1="6" x2="3.01" y2="6"/><line x1="3" y1="12" x2="3.01" y2="12"/><line x1="3" y1="18" x2="3.01" y2="18"/></svg>"#,
    ),
    (
        "svg/nav-compressor.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="4" width="16" height="16" rx="2"/><rect x="9" y="9" width="6" height="6"/><line x1="9" y1="1" x2="9" y2="4"/><line x1="15" y1="1" x2="15" y2="4"/><line x1="9" y1="20" x2="9" y2="23"/><line x1="15" y1="20" x2="15" y2="23"/><line x1="20" y1="9" x2="23" y2="9"/><line x1="20" y1="15" x2="23" y2="15"/><line x1="1" y1="9" x2="4" y2="9"/><line x1="1" y1="15" x2="4" y2="15"/></svg>"#,
    ),
    (
        "svg/nav-history.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/></svg>"#,
    ),
    (
        "svg/nav-preferences.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>"#,
    ),
    (
        "svg/nav-logs.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>"#,
    ),
    (
        "svg/nav-about.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="12" y1="16" x2="12" y2="12"/><line x1="12" y1="8" x2="12.01" y2="8"/></svg>"#,
    ),
    (
        "svg/sidebar-close.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2" ry="2"/><line x1="9" y1="3" x2="9" y2="21"/><polyline points="16 15 13 12 16 9"/></svg>"#,
    ),
    (
        "svg/sidebar-open.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2" ry="2"/><line x1="9" y1="3" x2="9" y2="21"/><polyline points="13 9 16 12 13 15"/></svg>"#,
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
