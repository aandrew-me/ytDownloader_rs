//! A single private native browser tab. The guest has no IPC or filesystem bridge.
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
mod native;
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
    ScanStale,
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
            Self::ScanStale => ("browserScanStale", "The page changed. Scan it again."),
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
        configured_cookies: bool,
        embedded_cookies: Option<EmbeddedCookieGrant>,
    },
}

impl EventEmitter<BrowserEvent> for BrowserView {}

/// The checkbox is only a consent record, never a cookie cache. Native cookies
/// are read when Download this page is clicked, after checking the actual URL.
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
    media_open: bool,
    scanning: bool,
    configured_cookies: bool,
    site_consent: Option<SiteConsent>,
    capturing_site: bool,
    cookie_authority: SessionAuthority,
    // Native callbacks advance this before entering the async event queue, so
    // a queued reload/redirect cannot preserve stale consent during export.
    guest_navigation: Arc<AtomicU64>,
    media: Vec<MediaCandidate>,
    status: Option<Notice>,
    generation: u64,
    scan_generation: u64,
    _input: Subscription,
    // URL changes via pushState/replaceState have no page-load event. Poll only while a
    // real page is visible; no polling or web engine exists on start or the empty page.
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
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
enum GuestEvent {
    Load(u64, bool, std::time::Instant),
    Media(u64, u64, String, String),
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
            media_open: false,
            scanning: false,
            configured_cookies: false,
            site_consent: None,
            capturing_site: false,
            cookie_authority: SessionAuthority::new(),
            guest_navigation: Arc::new(AtomicU64::new(0)),
            media: vec![],
            status: None,
            generation: 0,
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
        }
    }

    fn t(&self, cx: &App, key: &str, fallback: &str) -> String {
        self.state
            .read(cx)
            .translations
            .t_or(key, fallback)
            .to_owned()
    }
    fn reset_cookie_choices(&mut self) {
        self.configured_cookies = false;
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
                .is_some_and(|url| url.scheme() == "https")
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

    fn choose_site_session(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.capturing_site {
            return;
        }
        if !yes {
            self.site_consent = None;
            if self.status == Some(Notice::CookieUnavailable) {
                self.status = None;
            }
        } else if self.site_session_available()
            && let Some(page) = self.displayed_target(window, cx)
        {
            self.configured_cookies = false;
            self.site_consent = Some(self.site_consent_for(page));
            self.status = None;
        }
        cx.notify();
    }

    fn choose_configured_cookies(
        &mut self,
        yes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !yes {
            self.configured_cookies = false;
        } else if self.displayed_target(window, cx).is_some() {
            self.site_consent = None;
            self.configured_cookies = true;
            self.status = None;
        }
        cx.notify();
    }

    fn invalidate_media(&mut self) {
        self.scan_generation = self.scan_generation.wrapping_add(1);
        self.media.clear();
        self.media_open = false;
        self.scanning = false;
    }
    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active = true;
        self.start_url_watch(window, cx);
        self.address.focus_handle(cx).focus(window, cx);
        self.sync_visibility(cx);
        cx.notify();
    }
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        self.stop_url_watch();
        self.confirm_clear = false;
        self.reset_cookie_choices();
        self.invalidate_media();
        self.sync_visibility(cx);
        cx.notify();
    }
    pub fn set_blocked(&mut self, blocked: bool, cx: &mut Context<Self>) {
        if self.blocked != blocked {
            self.blocked = blocked;
            if blocked {
                self.reset_cookie_choices();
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
        self.reset_cookie_choices();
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
        self.sync_visibility(cx);
        cx.notify();
    }

    fn show_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home = true;
        self.stop_url_watch();
        self.invalidate_media();
        self.confirm_clear = false;
        self.status = None;
        self.reset_cookie_choices();
        self.address.update(cx, |s, cx| s.set_value("", window, cx));
        self.sync_visibility(cx);
        cx.notify();
    }
    fn history(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if back && self.home && self.current.is_some() {
            self.home = false;
            self.start_url_watch(window, cx);
            let url = self
                .live_url(cx)
                .or_else(|| self.current.clone())
                .unwrap_or_default();
            self.address
                .update(cx, |s, cx| s.set_value(url, window, cx));
            if self.navigation_failed {
                self.status = Some(Notice::NavigationFailed);
            }
        } else {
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
                    previous
                        .map(|url| native::HistoryTraversal::new(self.traversal_generation, url))
                } else {
                    None
                };
                self.departing = None;
                self.loading = result.is_ok();
                self.navigation_failed = result.is_err();
                self.load_started = started;
                self.status = result.err().map(|_| Notice::NavigationFailed);
            }
        }
        self.invalidate_media();
        self.reset_cookie_choices();
        self.sync_visibility(cx);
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
            self.reset_cookie_choices();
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
        self.current = Some(url.clone());
        self.reset_cookie_choices();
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
        self.cancel_traversal();
        // Clear revokes only grants made from this private browser session.
        self.cookie_authority.revoke();
        self.cookie_authority = SessionAuthority::new();
        self.guest_navigation = Arc::new(AtomicU64::new(0));
        self.generation = self.generation.wrapping_add(1);
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        if let Some(guest) = self.guest.take() {
            let guest = guest.read(cx);
            let _ = guest.set_visible(false);
            let _ = guest.raw().clear_all_browsing_data();
        }
        #[cfg(windows)]
        {
            self.context = None;
        }
        self.current = None;
        self.departing = None;
        self.can_back = false;
        self.can_forward = false;
        self.unavailable = false;
        self.loading = false;
        self.navigation_failed = false;
        self.show_home(window, cx);
        self.status = Some(Notice::Cleared);
        cx.notify();
    }
    fn scan(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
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
            let scan = self.scan_generation;
            self.media.clear();
            self.site_consent = None;
            self.media_open = true;
            self.scanning = true;
            self.scan_started = std::time::Instant::now();
            self.confirm_clear = false;
            if view
                .read(cx)
                .raw()
                .evaluate_script_with_callback(crate::browser_media::SNAPSHOT_JS, move |json| {
                    let _ = tx.force_send(GuestEvent::Media(epoch, scan, url.clone(), json));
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
        let url = if let Some(index) = media {
            if self.current.as_deref() != Some(&page) {
                self.invalidate_media();
                self.status = Some(Notice::ScanStale);
                self.sync_visibility(cx);
                cx.notify();
                return;
            }
            let Some(item) = self.media.get(index) else {
                return;
            };
            item.url.clone()
        } else {
            page.clone()
        };
        if let Some(consent) = self.site_consent.clone() {
            // Never silently downgrade an explicitly authenticated request to an
            // anonymous one or to another cookie profile. Detected direct files
            // do not offer private-session sharing in this version.
            if media.is_some() || !self.matches_site_consent(&consent, &page) {
                self.reset_cookie_choices();
                self.status = Some(Notice::PageChanged);
                cx.notify();
                return;
            }
            if let Err(notice) = self.begin_site_session_download(consent, page, window, cx) {
                if notice == Notice::PageChanged {
                    self.reset_cookie_choices();
                    // Restore the live committed URL without replacing a draft.
                    let _ = self.displayed_target(window, cx);
                }
                self.status = Some(notice);
            }
            cx.notify();
            return;
        }
        let configured_cookies = self.configured_cookies;
        self.reset_cookie_choices();
        cx.emit(BrowserEvent::Download {
            url,
            configured_cookies,
            embedded_cookies: None,
        });
        cx.notify();
    }
    pub fn download_busy(&mut self, cx: &mut Context<Self>) {
        self.status = Some(Notice::Busy);
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
