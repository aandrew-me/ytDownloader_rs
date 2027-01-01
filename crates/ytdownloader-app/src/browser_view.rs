//! A single private native browser tab. The guest can report media but cannot issue app commands.
use crate::app_state::AppState;
use crate::browser_media::MediaCandidate;
use crate::browser_session::{EmbeddedCookieGrant, SessionAuthority};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, Focusable as _, Subscription, Window,
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use url::Url;
mod chrome;
mod frames;
mod native;
mod playback;
struct Shortcut {
    name: &'static str,
    url: &'static str,
    icon: &'static str,
    color: Option<u32>,
}
// Same destinations and recognizable artwork as the Electron browser start page.
static SITES: [Shortcut; 6] = [
    Shortcut {
        name: "YouTube",
        url: "https://www.youtube.com/",
        icon: "svg/browser-youtube.svg",
        color: Some(0xff3345),
    },
    Shortcut {
        name: "Instagram",
        url: "https://www.instagram.com/",
        icon: "svg/browser-instagram.svg",
        color: Some(0xea468f),
    },
    Shortcut {
        name: "TikTok",
        url: "https://www.tiktok.com/",
        icon: "svg/browser-tiktok.svg",
        color: None,
    },
    Shortcut {
        name: "SoundCloud",
        url: "https://soundcloud.com/",
        icon: "svg/browser-soundcloud.svg",
        color: Some(0xff7315),
    },
    Shortcut {
        name: "Twitch",
        url: "https://www.twitch.tv/",
        icon: "svg/browser-twitch.svg",
        color: Some(0x9857ff),
    },
    Shortcut {
        name: "Facebook",
        url: "https://www.facebook.com/",
        icon: "svg/browser-facebook.svg",
        color: Some(0x2879ed),
    },
];

/// All guest navigation, external opens, and download handoffs pass this boundary.
/// Never interpret a site-supplied path, custom protocol, or credentials as an OS action.
pub(crate) fn web_url(value: &str) -> Option<Url> {
    if value.len() > 8192
        || value.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '\\' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    let (_, rest) = value.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let url = Url::parse(value).ok()?;
    (matches!(url.scheme(), "https" | "http")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn address_url(value: &str) -> Option<Url> {
    let value = value.trim();
    if value.len() > 8192 {
        return None;
    }
    if let Some(url) = web_url(value) {
        return Some(url);
    }
    // A bare host, optionally with a numeric port; never reinterpret an explicit protocol.
    if value.starts_with(['/', '?', '#', '.']) || value.contains("://") {
        return None;
    }
    let authority = value.split(['/', '?', '#']).next()?;
    if !authority.starts_with('[')
        && let Some((_, port)) = authority.split_once(':')
        && (port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    web_url(&format!("https://{value}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notice {
    InvalidAddress,
    NavigationFailed,
    ExternalFailed,
    Cleared,
    ScanFailed,
    PageChanged,
    Unsubmitted,
    Busy,
    CookieUnavailable,
}
impl Notice {
    fn message(self) -> (&'static str, &'static str) {
        match self {
            Self::InvalidAddress => (
                "browserInvalidAddress",
                "Enter an HTTP or HTTPS address without a username or password.",
            ),
            Self::NavigationFailed => (
                "browserNavigationFailed",
                "Navigation failed. Try reloading the page.",
            ),
            Self::ExternalFailed => ("browserOpenFailed", "Could not open the system browser."),
            Self::Cleared => ("browserPrivateCleared", "Private browsing session cleared."),
            Self::ScanFailed => ("browserScanFailed", "Could not inspect media on this page."),
            Self::PageChanged => (
                "browserPageChanged",
                "The page changed. Review the address and try again.",
            ),
            Self::Unsubmitted => (
                "browserSubmitDraft",
                "Press Go to open the address, or Escape to restore the current page.",
            ),
            Self::Busy => (
                "browserBusy",
                "Downloads is busy. Finish the current task and try again.",
            ),
            Self::CookieUnavailable => (
                "browserCookieUnavailable",
                "Could not obtain usable cookies for this site's download. Check that you are signed in, or turn off site sign-in and try again.",
            ),
        }
    }
}

pub(crate) enum BrowserEvent {
    Download {
        url: String,
        embedded_cookies: Option<EmbeddedCookieGrant>,
    },
    Media(crate::browser_media::Selection),
}

impl EventEmitter<BrowserEvent> for BrowserView {}

/// One explicit Download this page request, not the checkbox preference.
/// No page visit or checkbox change queries the native cookie manager.
#[derive(Clone, PartialEq, Eq)]
struct SiteConsent {
    page: String,
    guest_generation: u64,
    native_navigation: u64,
}

pub(crate) struct BrowserView {
    state: Entity<AppState>,
    address: Entity<InputState>,
    current: Option<String>,
    // Ignore a late completion from the old document after a new navigation request.
    departing: Option<String>,
    home: bool,
    active: bool,
    blocked: bool,
    unavailable: bool,
    loading: bool,
    // Timeout/failure is recoverable via a fresh navigation, but not a
    // signal that a possibly provisional URL is safe to hand off.
    navigation_failed: bool,
    load_started: std::time::Instant,
    // Native Back/Forward can traverse history within one document without a load event.
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    traversal: Option<native::HistoryTraversal>,
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    traversal_generation: u64,
    scan_started: std::time::Instant,
    can_back: bool,
    can_forward: bool,
    privacy: bool,
    confirm_clear: bool,
    capture: frames::Capture,
    recording: std::sync::Weak<playback::Reader>,
    hidden_sources: std::collections::HashSet<String>,
    media_count: usize,
    media_open: bool,
    scanning: bool,
    // Default-on for eligible embedded HTTPS pages. An explicit opt-out is
    // remembered for this browser session across reloads and navigation.
    share_site_sign_in: bool,
    site_consent: Option<SiteConsent>,
    capturing_site: bool,
    cookie_authority: SessionAuthority,
    // Native callbacks advance this before entering the async event queue, so
    // a queued reload/redirect cannot preserve stale consent during export.
    guest_navigation: Arc<AtomicU64>,
    media: Vec<MediaCandidate>,
    status: Option<Notice>,
    generation: u64,
    scan_cancel: ytdownloader_core::ytdlp::CancelHandle,
    scan_generation: u64,
    _input: Subscription,
    // URL changes via pushState/replaceState have no page-load event. Poll only while a
    // real page is visible; no polling or engine exists before Browser is opened.
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    url_watch: Option<gpui_kit::Task<()>>,
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    guest: Option<Entity<gpui_webview::WebView>>,
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    tx: async_channel::Sender<GuestEvent>,
    #[cfg(windows)]
    context: Option<wry::WebContext>,
    #[cfg(windows)]
    pending_guest: Option<u64>,
    #[cfg(windows)]
    idle_timer: Option<gpui_kit::Task<()>>,
    #[cfg(windows)]
    low_memory: bool,
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
enum GuestEvent {
    Retry(u64, usize, u64),
    Load(u64, bool, std::time::Instant),
    Media(u64, u64, String, String),
    Count(u64, u64, String, String),
    TraversalReady(u64, u64, String, String),
}

impl BrowserView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prompt = state
            .read(cx)
            .translations
            .t_or("browserAddress", "Enter a web address")
            .to_owned();
        let address = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(prompt);
            input.set_text_align(gpui_kit::TextAlign::Left, cx);
            input
        });
        let input = cx.subscribe_in(&address, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.submit(window, cx)
            }
        });
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        let (tx, rx) = async_channel::bounded(32);
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(event) = rx.recv().await {
                if view
                    .update_in(cx, |v, window, cx| v.guest_event(event, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            state,
            address,
            current: None,
            departing: None,
            home: true,
            active: true,
            blocked: false,
            unavailable: false,
            loading: false,
            navigation_failed: false,
            load_started: std::time::Instant::now(),
            #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
            traversal: None,
            #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
            traversal_generation: 0,
            scan_started: std::time::Instant::now(),
            can_back: false,
            can_forward: false,
            privacy: false,
            confirm_clear: false,
            capture: Default::default(),
            recording: Default::default(),
            hidden_sources: Default::default(),
            media_count: 0,
            media_open: false,
            scanning: false,
            share_site_sign_in: true,
            site_consent: None,
            capturing_site: false,
            cookie_authority: SessionAuthority::new(),
            guest_navigation: Arc::new(AtomicU64::new(0)),
            media: vec![],
            status: None,
            generation: 0,
            scan_cancel: ytdownloader_core::ytdlp::CancelHandle::new(),
            scan_generation: 0,
            _input: input,
            #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
            url_watch: None,
            #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
            guest: None,
            #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
            tx,
            #[cfg(windows)]
            context: None,
            #[cfg(windows)]
            pending_guest: None,
            #[cfg(windows)]
            idle_timer: None,
            #[cfg(windows)]
            low_memory: false,
        }
    }

    fn t(&self, cx: &App, key: &str, fallback: &str) -> String {
        self.state
            .read(cx)
            .translations
            .t_or(key, fallback)
            .to_owned()
    }
    fn cancel_site_consent(&mut self) {
        self.site_consent = None;
    }

    fn site_session_available(&self) -> bool {
        self.active
            && !self.home
            && !self.blocked
            && !self.loading
            && !self.creating_guest()
            && !self.navigation_failed
            && !self.confirm_clear
            && !self.media_open
            && self.has_guest()
            && self
                .current
                .as_deref()
                .and_then(web_url)
                .is_some_and(|url| url.scheme() == "https" && url.domain().is_some())
    }

    fn site_consent_for(&self, page: String) -> SiteConsent {
        SiteConsent {
            page,
            guest_generation: self.generation,
            native_navigation: self.guest_navigation.load(Ordering::Acquire),
        }
    }

    fn matches_site_consent(&self, consent: &SiteConsent, page: &str) -> bool {
        consent.page == page
            && consent.guest_generation == self.generation
            && consent.native_navigation == self.guest_navigation.load(Ordering::Acquire)
    }

    fn site_session_selected(&self) -> bool {
        self.share_site_sign_in && self.site_session_available()
    }

    fn choose_site_session(&mut self, yes: bool, _window: &mut Window, cx: &mut Context<Self>) {
        if self.capturing_site || (yes && !self.site_session_available()) {
            return;
        }
        // Turning it off is always a safe action. The preference authorizes
        // nothing on its own: a later explicit page download gets a fresh grant.
        self.share_site_sign_in = yes;
        self.cancel_site_consent();
        if self.status == Some(Notice::CookieUnavailable) {
            self.status = None;
        }
        cx.notify();
    }

    fn invalidate_media(&mut self) {
        self.scan_cancel.cancel();
        self.scan_generation = self.scan_generation.wrapping_add(1);
        self.media.clear();
        self.media_count = 0;
        self.media_open = false;
        self.scanning = false;
    }
    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active = true;
        self.start_url_watch(window, cx);
        self.address.focus_handle(cx).focus(window, cx);
        self.sync_guest_activity(cx);
        cx.notify();
    }
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        self.stop_url_watch();
        self.confirm_clear = false;
        self.cancel_site_consent();
        self.invalidate_media();
        self.sync_guest_activity(cx);
        cx.notify();
    }
    pub fn set_blocked(&mut self, blocked: bool, cx: &mut Context<Self>) {
        if self.blocked != blocked {
            self.blocked = blocked;
            if blocked {
                self.cancel_site_consent();
            }
            self.sync_visibility(cx);
            cx.notify();
        }
    }
    fn sync_visibility(&self, _cx: &App) {
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        if let Some(view) = &self.guest {
            let visible = self.active
                && !self.home
                && !self.confirm_clear
                && !self.media_open
                && !self.blocked
                && !gpui_kit::base::GlobalState::is_in_deferred_context(_cx);
            let guest = view.read(_cx);
            if guest.visible() != visible {
                let _ = guest.set_visible(visible);
            }
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.address.read(cx).value();
        if let Some(url) = address_url(value.as_str()) {
            self.navigate(url.as_str(), window, cx)
        } else {
            self.status = Some(Notice::InvalidAddress);
            cx.notify()
        }
    }

    fn navigate(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.creating_guest() {
            return;
        }
        let Some(url) = web_url(value) else {
            return;
        };
        self.cancel_traversal();
        self.departing = self
            .live_url(cx)
            .filter(|previous| previous != url.as_str());
        self.invalidate_media();
        self.confirm_clear = false;
        self.cancel_site_consent();
        self.status = None;
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        let result = if let Some(view) = &self.guest {
            view.read(cx).raw().load_url(url.as_str()).map_err(|_| ())
        } else {
            self.create_guest(url.as_str(), window, cx)
        };
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        let result: Result<(), ()> = Err(());
        self.home = false;
        if result.is_err() {
            self.departing = None;
        }
        if result.is_ok() || !self.has_guest() {
            self.current = Some(url.to_string());
            self.address
                .update(cx, |s, cx| s.set_value(url.to_string(), window, cx));
        }
        self.start_url_watch(window, cx);
        self.unavailable = result.is_err() && !self.has_guest();
        self.loading = result.is_ok();
        self.navigation_failed = result.is_err() && !self.unavailable;
        self.load_started = std::time::Instant::now();
        if self.navigation_failed {
            self.status = Some(Notice::NavigationFailed);
        }
        self.sync_guest_activity(cx);
        cx.notify();
    }

    fn show_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Keep one URL for Back, including same-document changes since the last poll.
        if !self.loading
            && !self.navigation_failed
            && let Some(url) = self.live_url(cx)
        {
            self.current = Some(url);
        }
        self.return_to_welcome(window, cx);
    }

    fn return_to_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home = true;
        self.capture = Default::default();
        self.stop_url_watch();
        self.cancel_traversal();
        self.invalidate_media();
        self.confirm_clear = false;
        self.status = None;
        self.cancel_site_consent();
        // Invalidate callbacks and any Windows creation still in flight before
        // releasing the private engine. Existing download grants survive Home.
        self.generation = self.generation.wrapping_add(1);
        self.guest_navigation = Arc::new(AtomicU64::new(0));
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        if let Some(guest) = self.guest.take() {
            let _ = guest.read(cx).set_visible(false);
        }
        #[cfg(windows)]
        {
            self.context = None;
            self.idle_timer = None;
            self.low_memory = false;
        }
        self.departing = None;
        self.can_back = false;
        self.can_forward = false;
        self.unavailable = false;
        self.loading = false;
        self.navigation_failed = false;
        self.address.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    fn history(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.home {
            if back && let Some(url) = self.current.clone() {
                self.navigate(&url, window, cx);
            }
            return;
        }
        // An in-flight traversal must finish before another history action; a
        // new typed navigation or Reload still explicitly supersedes it.
        if self.loading || self.creating_guest() {
            return;
        }
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        if let Some(view) = &self.guest {
            let w = view.read(cx).raw();
            let previous = w.url().ok().and_then(|u| web_url(&u)).map(String::from);
            let started = std::time::Instant::now();
            let result = if back { w.go_back() } else { w.go_forward() };
            self.traversal_generation = self.traversal_generation.wrapping_add(1);
            self.traversal = if result.is_ok() {
                previous.map(|url| native::HistoryTraversal::new(self.traversal_generation, url))
            } else {
                None
            };
            self.departing = None;
            self.loading = result.is_ok();
            self.navigation_failed = result.is_err();
            self.load_started = started;
            self.status = result.err().map(|_| Notice::NavigationFailed);
        }
        self.invalidate_media();
        self.cancel_site_consent();
        self.sync_guest_activity(cx);
        cx.notify();
    }
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.creating_guest() {
            return;
        }
        self.cancel_traversal();
        self.departing = None;
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        if let Some(view) = &self.guest {
            let result = view.read(cx).raw().reload();
            self.invalidate_media();
            self.cancel_site_consent();
            self.loading = result.is_ok();
            self.navigation_failed = result.is_err();
            self.load_started = std::time::Instant::now();
            self.status = result.err().map(|_| Notice::NavigationFailed);
            self.sync_visibility(cx);
            cx.notify();
            return;
        }
        if let Some(url) = self.current.clone() {
            self.navigate(&url, window, cx);
        }
    }
    /// The field, the native document, and the download/OS target must agree. In
    /// particular a page cannot keep a cookie opt-in after redirecting between a
    /// pointer-down and pointer-up. Never replace a draft as a side effect of Save.
    fn displayed_target(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        if self.loading
            || self.creating_guest()
            || self.navigation_failed
            || self.confirm_clear
            || !self.active
        {
            return None;
        }
        let actual = self.live_url(cx)?;
        self.validate_displayed_target(actual, window, cx)
    }

    /// Apply a redirected/SPA location without destroying an independent typed draft.
    /// A draft is not necessarily focused: pointer-down on a toolbar action can
    /// blur it before the action's handler validates the native URL.
    fn reconcile_location(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.current.as_deref() == Some(&url) {
            return false;
        }
        let draft = self.address.read(cx).value();
        let displayed_prior = match self.current.as_deref() {
            Some(prior) => address_url(&draft).as_ref().map(Url::as_str) == Some(prior),
            None => draft.is_empty(),
        };
        if !self.loading {
            self.capture.clear();
        }
        self.hidden_sources.clear();
        self.current = Some(url.clone());
        self.cancel_site_consent();
        self.invalidate_media();
        if !self.home && displayed_prior {
            self.address
                .update(cx, |a, cx| a.set_value(url, window, cx));
        }
        true
    }

    fn validate_displayed_target(
        &mut self,
        actual: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if self.reconcile_location(actual.clone(), window, cx) {
            self.status = Some(Notice::PageChanged);
            self.sync_visibility(cx);
            cx.notify();
            return None;
        }
        let draft = self.address.read(cx).value();
        if address_url(&draft).as_ref().map(Url::as_str) != Some(actual.as_str()) {
            self.status = Some(Notice::Unsubmitted);
            cx.notify();
            return None;
        }
        Some(actual)
    }

    fn external(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(url) = self.displayed_target(window, cx)
            && open::that_detached(url).is_err()
        {
            self.status = Some(Notice::ExternalFailed);
            cx.notify();
        }
    }
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Reset only this app's ephemeral WebView, never a user's desktop-browser
        // profile, saved Preferences, history, or downloaded files.
        self.hidden_sources.clear();
        self.cookie_authority.revoke();
        self.cookie_authority = SessionAuthority::new();
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        if let Some(guest) = &self.guest {
            let _ = guest.read(cx).raw().clear_all_browsing_data();
        }
        self.capture = Default::default();
        self.current = None;
        self.return_to_welcome(window, cx);
        self.status = Some(Notice::Cleared);
        cx.notify();
    }
    pub(crate) fn scan(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.confirm_clear || !self.active {
            return;
        }
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        if let Some(url) = self.displayed_target(_window, cx)
            && let Some(view) = &self.guest
        {
            let tx = self.tx.clone();
            let epoch = self.generation;
            self.scan_generation = self.scan_generation.wrapping_add(1);
            self.scan_cancel.cancel();
            self.scan_cancel = ytdownloader_core::ytdlp::CancelHandle::new();
            let scan = self.scan_generation;
            self.media.clear();
            self.site_consent = None;
            self.media_open = true;
            self.scanning = true;
            self.scan_started = std::time::Instant::now();
            self.confirm_clear = false;
            let (send, recv) = async_channel::bounded(1);
            // Give independently scheduled subframes a chance to answer this scan.
            cx.spawn(async move |_, cx| {
                if let Ok(json) = recv.recv().await {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(150))
                        .await;
                    let _ = tx.try_send(GuestEvent::Media(epoch, scan, url, json));
                }
            })
            .detach();
            if view
                .read(cx)
                .raw()
                .evaluate_script_with_callback(crate::browser_media::SNAPSHOT_JS, move |json| {
                    let _ = send.try_send(json);
                })
                .is_err()
            {
                self.scanning = false;
                self.status = Some(Notice::ScanFailed);
            }
        }
        self.sync_visibility(cx);
        cx.notify();
    }
    fn download(&mut self, media: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.capturing_site {
            return;
        }
        let Some(page) = self.displayed_target(window, cx) else {
            return;
        };
        if let Some(index) = media {
            if self
                .media
                .get(index)
                .is_some_and(|row| row.player.is_none())
            {
                self.start_media(index, None, cx);
            }
            return;
        }
        let url = page.clone();
        if self.site_session_selected() {
            // Only a deliberate page-download action creates this URL-bound
            // authorization. The checkbox alone never reads/exports cookies.
            let consent = self.site_consent_for(page.clone());
            self.site_consent = Some(consent.clone());
            if let Err(notice) = self.begin_site_session_download(consent, page, window, cx) {
                self.cancel_site_consent();
                if notice == Notice::PageChanged {
                    // Restore the live committed URL without replacing a draft.
                    let _ = self.displayed_target(window, cx);
                }
                self.status = Some(notice);
            }
            cx.notify();
            return;
        }
        // A disabled/absent guest, non-HTTPS and explicit opt-out
        // all use the ordinary anonymous browser handoff, never Preferences.
        self.cancel_site_consent();
        cx.emit(BrowserEvent::Download {
            url,
            embedded_cookies: None,
        });
        cx.notify();
    }
    fn filter_children(&mut self) {
        let candidates: std::collections::HashSet<_> =
            self.media.iter().map(|r| r.url.as_str()).collect();
        let hidden: std::collections::HashSet<_> = self
            .media
            .iter()
            .flat_map(|r| {
                r.media
                    .children()
                    .filter(|u| *u != r.url && candidates.contains(u))
            })
            .map(str::to_owned)
            .collect();
        for row in &mut self.media {
            row.hidden = row.player.is_none() && hidden.contains(&row.url);
        }
        self.hidden_sources = hidden;
        self.media_count = self.media.iter().filter(|r| !r.hidden).count();
    }

    fn load_qualities(&self, cx: &mut Context<Self>) {
        let scan = self.scan_generation;
        let policy = self.state.read(cx).proxy_policy.clone();
        let sources: Vec<_> = self
            .media
            .iter()
            .enumerate()
            .filter(|(_, m)| matches!(m.kind.as_str(), "HLS" | "DASH"))
            .map(|(i, m)| (i, m.media.clone()))
            .collect();
        let observed: Vec<_> = self
            .media
            .iter()
            .filter(|row| row.kind == "HLS")
            .map(|row| row.url.clone())
            .collect();
        for lane in 0..3 {
            let observed = observed.clone();
            let tasks: Vec<_> = sources.iter().skip(lane).step_by(3).cloned().collect();
            let proxy = policy.clone();
            let cancel = self.scan_cancel.clone();
            let tx = self.tx.clone();
            cx.spawn(async move |view, cx| {
                for (index, media) in tasks {
                    let policy = proxy.clone();
                    let cancel = cancel.clone();
                    let tx = tx.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            media.inspect_with_cancel(&policy, &cancel, |seconds| {
                                let _ = tx.try_send(GuestEvent::Retry(scan, index, seconds));
                            })
                        })
                        .await;
                    if !view
                        .update(cx, |v, cx| {
                            if scan != v.scan_generation {
                                return false;
                            }
                            let Some(row) = v.media.get_mut(index) else {
                                return false;
                            };
                            row.error = None;
                            match result {
                                Ok(meta) => {
                                    row.duration = meta.duration.unwrap_or(row.duration);
                                    let video = meta.formats.iter().any(|f| f.has_video());
                                    let mut choices: Vec<_> = meta
                                        .formats
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, f)| !video || f.has_video())
                                        .collect();
                                    choices.sort_by_key(|(_, f)| {
                                        std::cmp::Reverse((
                                            f.height,
                                            f.tbr.unwrap_or_default() as u64,
                                        ))
                                    });
                                    if let Some(quality) = row.media.playing_quality(&observed)
                                        && let Some(index) =
                                            choices.iter().position(|(id, _)| *id == quality)
                                    {
                                        row.selected = index;
                                    }
                                    row.qualities = choices
                                        .into_iter()
                                        .map(|(index, f)| {
                                            let mut label = f
                                                .height
                                                .map(|h| format!("{h}p"))
                                                .unwrap_or_else(|| row.kind.clone());
                                            if let Some(rate) = f.tbr {
                                                label.push_str(&format!(" · {rate:.0} kb/s"));
                                            }
                                            (index, label)
                                        })
                                        .collect();
                                }
                                Err(ytdownloader_core::ytdlp::YtdlError::MediaHttp {
                                    status,
                                    ..
                                }) => {
                                    let tr = &v.state.read(cx).translations;
                                    row.error = Some(format!(
                                        "{} · HTTP {status} · {}",
                                        row.kind,
                                        tr.t("browserScanAgain")
                                    ));
                                }
                                Err(err) => row.error = Some(err.to_string()),
                            }
                            v.filter_children();
                            cx.notify();
                            true
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    fn start_media(&mut self, index: usize, player: Option<(u32, u32)>, cx: &mut Context<Self>) {
        let Some(item) = self.media.get(index) else {
            return;
        };
        let quality = item.qualities.get(item.selected);
        let tag = if player.is_some() {
            self.t(cx, "saveAsPlayed", "Save as it plays")
        } else {
            quality
                .map(|(_, label)| label.clone())
                .unwrap_or_else(|| item.kind.clone())
        };
        let playback = player.map(|id| self.playback(id, item.kind == "HLS", cx));
        if let Some(reader) = &playback {
            self.recording = Arc::downgrade(reader);
        }
        let selection = crate::browser_media::Selection {
            url: item.url.clone(),
            title: item.title.clone(),
            duration: item.duration,
            tag,
            job: ytdownloader_core::media::MediaJob {
                media: item.media.clone(),
                quality: quality.map_or(0, |(i, _)| *i),
                audio: item.audio_selection(&self.media),
                template: None,
                playback: playback
                    .map(|reader| reader as Arc<dyn ytdownloader_core::media::Playback>),
            },
        };
        self.cancel_site_consent();
        self.invalidate_media();
        self.sync_visibility(cx);
        cx.emit(BrowserEvent::Media(selection));
        cx.notify();
    }

    pub fn download_busy(&mut self, cx: &mut Context<Self>) {
        self.status = Some(Notice::Busy);
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
