//! Native engine construction, policy, and bounded, generation-scoped callbacks.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use super::GuestEvent;
use super::{BrowserView, Notice, SiteConsent, web_url};
use gpui_kit::{App, AppContext as _, Context, Window};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub(super) struct HistoryTraversal {
    id: u64,
    previous: String,
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
impl HistoryTraversal {
    pub(super) fn new(id: u64, previous: String) -> Self {
        Self { id, previous }
    }
    fn moved(&self, url: &str) -> bool {
        // Flags may change before a provisional document's URL does. Identical
        // URLs are not proof of movement; such entries rely on native load
        // events or the bounded timeout and Reload for recovery.
        self.previous != url
    }
    fn confirms(&self, id: u64, candidate: &str, live: &str, json: &str) -> bool {
        if id != self.id || live != candidate || !self.moved(live) || json.len() > 64 * 1024 {
            return false;
        }
        // A provisional full-document navigation can expose the next native URL
        // before its document is committed. Never release the loading gate based
        // on URL movement alone: the document itself must be at that URL and ready.
        serde_json::from_str::<serde_json::Value>(json)
            .ok()
            .is_some_and(|result| {
                result.get("complete").and_then(serde_json::Value::as_bool) == Some(true)
                    && result
                        .get("page")
                        .and_then(serde_json::Value::as_str)
                        .and_then(web_url)
                        .as_ref()
                        .map(url::Url::as_str)
                        == Some(live)
            })
    }
}

// Tiny, read-only readiness probe; no guest IPC or app-defined page privileges.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
const HISTORY_READY_JS: &str =
    "({ page: location.href.slice(0, 8193), complete: document.readyState === 'complete' })";
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn guest_builder<'a>(
    builder: wry::WebViewBuilder<'a>,
    epoch: u64,
    tx: async_channel::Sender<GuestEvent>,
    native_navigation: Arc<AtomicU64>,
) -> wry::WebViewBuilder<'a> {
    use wry::{NewWindowResponse, PageLoadEvent, PermissionResponse};
    builder
        .with_incognito(true)
        .with_devtools(false)
        .with_general_autofill_enabled(false)
        .with_clipboard(false)
        .with_autoplay(false)
        .with_focused(false)
        .with_visible(false)
        .with_navigation_handler(|s| web_url(&s).is_some())
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_permission_handler(|_| PermissionResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_on_page_load_handler(move |ev, url| {
            // The Windows child is constructed blank before attachment. Ignore
            // its internal about:blank events; only valid web URLs are actionable.
            native_navigation.fetch_add(1, Ordering::AcqRel);
            if web_url(&url).is_none() {
                return;
            }
            let _ = tx.force_send(GuestEvent::Load(
                epoch,
                matches!(ev, PageLoadEvent::Started),
                std::time::Instant::now(),
            ));
        })
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct WindowsParent(raw_window_handle::Win32WindowHandle);
#[cfg(windows)]
impl WindowsParent {
    fn from_window(window: &Window) -> Option<Self> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(raw) => Some(Self(raw)),
            _ => None,
        }
    }
    fn matches(self, window: &Window) -> bool {
        use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsWindow};
        Self::from_window(window).is_some_and(|other| other.0.hwnd == self.0.hwnd)
            && unsafe { IsWindow(Some(HWND(self.0.hwnd.get() as _))) }.as_bool()
    }
}

#[cfg(windows)]
struct ParkingWindow(windows::Win32::Foundation::HWND);
#[cfg(windows)]
impl ParkingWindow {
    fn new() -> Result<Self, ()> {
        use windows::{
            Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP},
            core::w,
        };
        // A hidden standard window, owned by this UI-thread stack frame. It has
        // no app event handlers and no taskbar presence while hidden.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                -32000,
                -32000,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|_| ())?;
        Ok(Self(hwnd))
    }
}
#[cfg(windows)]
impl raw_window_handle::HasWindowHandle for ParkingWindow {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        use raw_window_handle::{HandleError, RawWindowHandle, Win32WindowHandle, WindowHandle};
        let hwnd =
            std::num::NonZeroIsize::new(self.0.0 as isize).ok_or(HandleError::Unavailable)?;
        // The parking HWND is owned by self and remains alive for this borrowed
        // handle; it is destroyed only after Wry's child has moved or dropped.
        Ok(unsafe {
            WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(hwnd)))
        })
    }
}
#[cfg(windows)]
impl Drop for ParkingWindow {
    fn drop(&mut self) {
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0) };
    }
}
#[cfg(windows)]
fn build_windows_guest(
    epoch: u64,
    tx: async_channel::Sender<GuestEvent>,
    nav: Arc<AtomicU64>,
) -> Result<(wry::WebView, wry::WebContext, ParkingWindow), ()> {
    use wry::WebViewBuilderExtWindows as _;
    // Older WebView2 silently ignored the private-profile flag; fail closed.
    let raw_version = wry::webview_version().map_err(|_| ())?;
    let mut parts = raw_version.split('.').map(|s| s.parse::<u32>().ok());
    let version = (
        parts.next().flatten(),
        parts.next().flatten(),
        parts.next().flatten(),
        parts.next().flatten(),
    );
    if !matches!(version,(Some(a), Some(b), Some(c), Some(d)) if (a,b,c,d)>=(101,0,1210,39)) {
        return Err(());
    }
    let parking = ParkingWindow::new()?;
    let directory = ytdownloader_core::config::user_data_dir().join("browser-runtime");
    let mut context = wry::WebContext::new(Some(directory));
    let builder = wry::WebViewBuilder::new_with_web_context(&mut context)
        .with_profile_name(format!("Private-{epoch}"))
        .with_browser_extensions_enabled(false)
        .with_default_context_menus(false)
        .with_browser_accelerator_keys(false);
    // No URL until after the raw child has been moved off the parking HWND.
    let raw = guest_builder(builder, epoch, tx, nav)
        .build_as_child(&parking)
        .map_err(|_| ())?;
    Ok((raw, context, parking))
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn cookie_grant(
    authority: &crate::browser_session::SessionAuthority,
    page: &str,
    cookies: Result<Vec<wry::cookie::Cookie<'static>>, ()>,
) -> Result<Option<crate::browser_session::EmbeddedCookieGrant>, ()> {
    match cookies {
        // No cookies at all is an ordinary public page. This is distinct from
        // a native error or rejected cookie rows, which fail closed.
        Ok(cookies) if cookies.is_empty() => Ok(None),
        Ok(cookies) => authority.capture(page, cookies).map(Some).map_err(|_| ()),
        Err(()) => Err(()),
    }
}

impl BrowserView {
    pub(super) fn cancel_traversal(&mut self) {
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        {
            self.traversal = None;
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(super) fn create_guest(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ()> {
        self.generation = self.generation.wrapping_add(1);
        self.guest_navigation = Arc::new(AtomicU64::new(0));
        let builder = guest_builder(
            wry::WebViewBuilder::new(),
            self.generation,
            self.tx.clone(),
            self.guest_navigation.clone(),
        )
        .with_url(url);
        let view = gpui_webview::WebView::build(builder, window, cx).map_err(|_| ())?;
        self.guest = Some(cx.new(|_| view));
        Ok(())
    }

    pub(super) fn creating_guest(&self) -> bool {
        #[cfg(windows)]
        {
            self.pending_guest.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub(super) fn cancel_prewarm(&mut self) {
        #[cfg(windows)]
        {
            self.scheduled_prewarm = None;
        }
    }

    #[cfg(windows)]
    fn prewarm_eligible(&self) -> bool {
        self.active
            && !self.blocked
            && self.home
            && self.current.is_none()
            && !self.unavailable
            && !self.has_guest()
            && !self.creating_guest()
    }

    pub(super) fn prewarm_guest(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        #[cfg(windows)]
        if self.prewarm_eligible() && self.scheduled_prewarm.is_none() {
            self.prewarm_sequence = self.prewarm_sequence.wrapping_add(1);
            let ticket = self.prewarm_sequence;
            self.scheduled_prewarm = Some(ticket);
            let (after_welcome, welcome) = async_channel::bounded::<()>(1);
            // GPUI delivers next-frame callbacks before drawing the upcoming
            // frame. Two consecutive callbacks give the dirty welcome frame a
            // chance to draw/present between them. The callbacks only signal;
            // neither holds the native COM message pump or a blocking App borrow.
            _window.on_next_frame(move |window, _| {
                window.on_next_frame(move |_, _| {
                    let _ = after_welcome.try_send(());
                });
            });
            _cx.spawn_in(_window, async move |view, cx| {
                if welcome.recv().await.is_err() {
                    return;
                }
                // Leave time after the welcome frame for a real navigation to
                // win immediately. WebView2's actual creation remains on the
                // UI thread and can be costly; do not start it during painting.
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(225))
                    .await;
                let _ = view.update_in(cx, |v, w, cx| {
                    if v.scheduled_prewarm != Some(ticket) {
                        return;
                    }
                    v.scheduled_prewarm = None;
                    // If the user has started typing/pasting, prioritize their
                    // pending address rather than warming in the middle of input.
                    if v.prewarm_eligible()
                        && w.is_visible()
                        && v.address.read(cx).value().trim().is_empty()
                    {
                        let _ = v.start_windows_guest(None, w, cx);
                    }
                });
            })
            .detach();
        }
    }

    fn accepts_initial_navigation(&self) -> bool {
        #[cfg(windows)]
        {
            self.pending_guest == Some(self.generation)
                && self.pending_initial_url.is_none()
                && self.home
                && self.current.is_none()
                && !self.has_guest()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub(super) fn creation_blocks_navigation(&self) -> bool {
        self.creating_guest() && !self.accepts_initial_navigation()
    }

    pub(super) fn queue_initial_navigation(&mut self, _url: &str) -> bool {
        #[cfg(windows)]
        if self.accepts_initial_navigation() {
            self.pending_initial_url = Some(_url.to_owned());
            return true;
        }
        false
    }

    #[cfg(windows)]
    pub(super) fn create_guest(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ()> {
        self.start_windows_guest(Some(url), window, cx)
    }

    #[cfg(windows)]
    fn start_windows_guest(
        &mut self,
        url: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ()> {
        // Explicit navigation must supersede an idle warm-up ticket even if
        // native creation subsequently fails. No 225ms wait on this path.
        self.cancel_prewarm();
        let parent = WindowsParent::from_window(window).ok_or(())?;
        self.generation = self.generation.wrapping_add(1);
        self.guest_navigation = Arc::new(AtomicU64::new(0));
        let epoch = self.generation;
        let native_navigation = self.guest_navigation.clone();
        let tx = self.tx.clone();
        self.pending_guest = Some(epoch);
        self.pending_initial_url = url.map(str::to_owned);
        // WebView2 creates its COM environment/controller by pumping the Win32
        // message loop. Doing this inside a GPUI event's mutable App borrow
        // re-enters timer/input handlers and can abort the process. Stay on the
        // owning foreground thread, but release every App/Window borrow first.
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1))
                .await;
            let valid = view
                .update_in(cx, |v, w, _| {
                    v.pending_guest == Some(epoch) && v.generation == epoch && parent.matches(w)
                })
                .unwrap_or(false);
            if !valid {
                let _ = view.update_in(cx, |v, _, cx| v.finish_windows_creation(epoch, cx));
                return;
            }
            // Use an owned hidden parent for the nested message pump, so closing
            // the app's real window cannot invalidate the native builder handle.
            let Ok((raw, context, parking)) = build_windows_guest(epoch, tx, native_navigation)
            else {
                let _ = view.update_in(cx, |v, _, cx| v.finish_windows_creation(epoch, cx));
                return;
            };
            let valid = view
                .update_in(cx, |v, w, _| {
                    v.pending_guest == Some(epoch) && v.generation == epoch && parent.matches(w)
                })
                .unwrap_or(false);
            if !valid {
                drop(raw);
                drop(context);
                drop(parking);
                let _ = view.update_in(cx, |v, _, cx| v.finish_windows_creation(epoch, cx));
                return;
            }
            use wry::WebViewExtWindows as _;
            // Reparent without a GPUI borrow. The child remains hidden until its
            // GPUI wrapper is attached in a fresh, validated window update.
            if raw.reparent(parent.0.hwnd.get()).is_err() {
                drop(raw);
                drop(context);
                drop(parking);
                let _ = view.update_in(cx, |v, _, cx| v.finish_windows_creation(epoch, cx));
                return;
            }
            let mut raw = Some(raw);
            let mut context = Some(context);
            let handle = view
                .update_in(cx, |v, w, cx| {
                    if v.pending_guest != Some(epoch) || v.generation != epoch || !parent.matches(w)
                    {
                        v.finish_windows_creation(epoch, cx);
                        return None;
                    }
                    let child = gpui_webview::WebView::new(raw.take()?, w, cx);
                    let handle = child.handle();
                    v.guest = Some(cx.new(|_| child));
                    v.context = context.take();
                    v.unavailable = false;
                    let requested = v.pending_initial_url.clone();
                    v.loading = requested.is_some();
                    v.load_started = std::time::Instant::now();
                    if requested.is_none() {
                        // Warm-up completed without a page request. Leave the
                        // guest blank, hidden, and idle until a deliberate Go.
                        v.pending_guest = None;
                    } else {
                        v.start_url_watch(w, cx);
                    }
                    v.sync_visibility(cx);
                    cx.notify();
                    Some((handle, requested))
                })
                .ok()
                .flatten();
            // A stale native child, if any, must be destroyed before its context
            // and before the hidden parking parent. Drop it outside GPUI.
            drop(raw);
            drop(context);
            drop(parking);
            let Some((handle, requested)) = handle else {
                return;
            };
            let Some(url) = requested else {
                drop(handle);
                return;
            };
            // Initial real navigation begins only after attachment; blank-page
            // callbacks from native startup cannot prematurely complete it.
            let valid = view
                .update_in(cx, |v, w, _| {
                    v.pending_guest == Some(epoch)
                        && v.generation == epoch
                        && v.pending_initial_url.as_deref() == Some(&url)
                        && v.has_guest()
                        && parent.matches(w)
                })
                .unwrap_or(false);
            if !valid {
                drop(handle);
                let _ = view.update_in(cx, |v, _, cx| v.finish_windows_creation(epoch, cx));
                return;
            }
            let failed = handle.raw().load_url(&url).is_err();
            drop(handle);
            let _ = view.update_in(cx, |v, _, cx| {
                if v.pending_guest == Some(epoch) {
                    v.pending_guest = None;
                    v.pending_initial_url = None;
                    if failed && v.generation == epoch && v.has_guest() {
                        v.loading = false;
                        v.navigation_failed = true;
                        v.status = Some(Notice::NavigationFailed);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        Ok(())
    }

    #[cfg(windows)]
    fn finish_windows_creation(&mut self, epoch: u64, cx: &mut Context<Self>) {
        if self.pending_guest != Some(epoch) {
            return;
        }
        self.pending_guest = None;
        self.pending_initial_url = None;
        if self.generation == epoch {
            self.loading = false;
            self.unavailable = !self.has_guest();
            self.navigation_failed = self.has_guest();
            if self.navigation_failed {
                self.status = Some(Notice::NavigationFailed);
            }
            self.departing = None;
        }
        cx.notify();
    }

    /// The one and only native cookie-read path, reachable on an explicitly
    /// authenticated page download. Query this owned private guest by URL;
    /// never read other webviews, the user's desktop profile or document.cookie.
    pub(super) fn begin_site_session_download(
        &mut self,
        consent: SiteConsent,
        page: String,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Result<(), Notice> {
        if self.site_consent.as_ref() != Some(&consent)
            || !self.matches_site_consent(&consent, &page)
            || self.live_url(_cx).as_deref() != Some(&page)
        {
            return Err(Notice::PageChanged);
        }
        if !self.site_session_selected() || self.capturing_site {
            return Err(Notice::CookieUnavailable);
        }
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        {
            let handle = self
                .guest
                .as_ref()
                .ok_or(Notice::CookieUnavailable)?
                .read(_cx)
                .handle();
            self.capturing_site = true;
            // Native URL-cookie APIs pump platform event loops, including the
            // Win32 message queue and the macOS runloop. An owned UI-thread raw
            // handle lets us query without holding the GPUI App RefCell borrow.
            _cx.spawn_in(_window, async move |view, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1))
                    .await;
                let valid = view
                    .update_in(cx, |v, w, cx| {
                        v.site_consent.as_ref() == Some(&consent)
                            && v.matches_site_consent(&consent, &page)
                            && v.site_session_selected()
                            && v.displayed_target(w, cx).as_deref() == Some(&page)
                    })
                    .unwrap_or(false);
                if !valid {
                    drop(handle);
                    let _ = view.update_in(cx, |v, _, cx| {
                        v.capturing_site = false;
                        if v.site_consent.as_ref() == Some(&consent) {
                            let changed = !v.matches_site_consent(&consent, &page)
                                || v.live_url(cx).as_deref() != Some(&page);
                            v.cancel_site_consent();
                            if changed {
                                v.status = Some(Notice::PageChanged);
                            }
                        }
                        cx.notify();
                    });
                    return;
                }
                let cookies = handle.raw().cookies_for_url(&page).map_err(|_| ());
                // Clear or close may have released the owning view while the
                // native pump ran. Destroy any last raw handle outside GPUI.
                drop(handle);
                let _ = view.update_in(cx, |v, w, cx| {
                    v.capturing_site = false;
                    if v.site_consent.as_ref() != Some(&consent) {
                        // A newer page, Clear, or a hidden view invalidated this
                        // request while the platform cookie lookup was running.
                        cx.notify();
                        return;
                    }
                    if !v.matches_site_consent(&consent, &page)
                        || !v.site_session_selected()
                        || v.displayed_target(w, cx).as_deref() != Some(&page)
                    {
                        v.cancel_site_consent();
                        v.status = Some(Notice::PageChanged);
                        cx.notify();
                        return;
                    }
                    let grant = cookie_grant(&v.cookie_authority, &page, cookies);
                    v.cancel_site_consent();
                    match grant {
                        Ok(embedded_cookies) => cx.emit(super::BrowserEvent::Download {
                            url: page,
                            embedded_cookies,
                        }),
                        Err(()) => v.status = Some(Notice::CookieUnavailable),
                    }
                    cx.notify();
                });
            })
            .detach();
            Ok(())
        }
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        Err(Notice::CookieUnavailable)
    }

    pub(super) fn has_guest(&self) -> bool {
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        {
            self.guest.is_some()
        }
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        {
            false
        }
    }
    /// Re-read the engine's *actual* top-level URL at every handoff; history.pushState
    /// and redirects need not emit a full page-load callback.
    pub(super) fn live_url(&self, _cx: &App) -> Option<String> {
        if self.home {
            return None;
        }
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        if let Some(view) = &self.guest {
            return web_url(&view.read(_cx).raw().url().ok()?).map(Into::into);
        }
        self.current.as_deref().and_then(web_url).map(Into::into)
    }

    pub(super) fn stop_url_watch(&mut self) {
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        {
            self.url_watch = None;
        }
    }

    pub(super) fn start_url_watch(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        if self.active && !self.home && self.has_guest() && self.url_watch.is_none() {
            self.url_watch = Some(_cx.spawn_in(_window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(750))
                        .await;
                    if view
                        .update_in(cx, |v, window, cx| {
                            let expired = v.expire_unresponsive_callbacks();
                            v.sync_visibility(cx);
                            if v.loading {
                                v.poll_traversal(cx);
                            }
                            if (!v.loading && v.refresh_location(window, cx)) || expired {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    fn expire_unresponsive_callbacks(&mut self) -> bool {
        if self.scanning && self.scan_started.elapsed() >= std::time::Duration::from_secs(8) {
            self.scanning = false;
            self.scan_generation = self.scan_generation.wrapping_add(1);
            self.status = Some(Notice::ScanFailed);
            return true;
        }
        if self.loading && self.load_started.elapsed() >= std::time::Duration::from_secs(30) {
            self.loading = false;
            self.navigation_failed = true;
            self.departing = None;
            self.cancel_traversal();
            self.status = Some(Notice::NavigationFailed);
            return true;
        }
        false
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    fn refresh_location(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(view) = &self.guest else {
            return false;
        };
        let guest = view.read(cx).raw();
        let back = guest.can_go_back().unwrap_or(false);
        let forward = guest.can_go_forward().unwrap_or(false);
        let history_changed = (back, forward) != (self.can_back, self.can_forward);
        self.can_back = back;
        self.can_forward = forward;
        let actual = guest.url().ok().and_then(|u| web_url(&u)).map(String::from);
        let Some(url) = actual else {
            return history_changed;
        };
        self.reconcile_location(url, window, cx) || history_changed
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    fn poll_traversal(&self, cx: &App) {
        let (Some(pending), Some(view)) = (&self.traversal, &self.guest) else {
            return;
        };
        let guest = view.read(cx).raw();
        let Some(url) = guest.url().ok().and_then(|u| web_url(&u)).map(String::from) else {
            return;
        };
        if !pending.moved(&url) {
            return;
        }
        let tx = self.tx.clone();
        let epoch = self.generation;
        let id = pending.id;
        // The watch ticks only during a pending traversal; even if callbacks are
        // delayed, they are bounded by the navigation timeout and operation ID.
        let _ = guest.evaluate_script_with_callback(HISTORY_READY_JS, move |json| {
            let _ = tx.force_send(GuestEvent::TraversalReady(epoch, id, url.clone(), json));
        });
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(super) fn guest_event(
        &mut self,
        event: GuestEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GuestEvent::Load(epoch, loading, observed)
                if self.generation == epoch && self.has_guest() =>
            {
                // A notification queued by the previous page before the history
                // action cannot complete this traversal.
                if self.traversal.is_some() && observed < self.load_started {
                    return;
                }
                if self.departing.is_some() {
                    let actual = self
                        .guest
                        .as_ref()
                        .and_then(|v| v.read(cx).raw().url().ok())
                        .and_then(|s| web_url(&s))
                        .map(String::from);
                    if actual.is_none() || actual == self.departing {
                        return;
                    }
                    self.departing = None;
                }
                // A native full-document load now owns the loading gate. Any
                // outstanding same-document probe is obsolete, even if it arrives later.
                self.cancel_traversal();
                if self.site_consent.as_ref().is_some_and(|consent| {
                    consent.native_navigation != self.guest_navigation.load(Ordering::Acquire)
                }) {
                    self.site_consent = None;
                }
                if loading {
                    self.invalidate_media();
                    self.cancel_site_consent();
                }
                self.refresh_location(window, cx);
                self.loading = loading;
                self.navigation_failed = false;
                if self.status == Some(Notice::NavigationFailed) {
                    self.status = None;
                }
                self.load_started = std::time::Instant::now();
            }
            GuestEvent::TraversalReady(epoch, id, candidate, json)
                if self.generation == epoch && self.loading =>
            {
                let (Some(pending), Some(view)) = (&self.traversal, &self.guest) else {
                    return;
                };
                let guest = view.read(cx).raw();
                let Some(live) = guest.url().ok().and_then(|u| web_url(&u)).map(String::from)
                else {
                    return;
                };
                if !pending.confirms(id, &candidate, &live, &json) {
                    return;
                }
                self.cancel_traversal();
                self.loading = false;
                self.navigation_failed = false;
                self.departing = None;
                self.refresh_location(window, cx);
            }
            GuestEvent::Media(epoch, scan, url, snapshot)
                if self.generation == epoch && self.scan_generation == scan && self.media_open =>
            {
                self.scanning = false;
                self.media = if self.live_url(cx).as_deref() == Some(&url) {
                    crate::browser_media::parse_snapshot(&url, &snapshot)
                } else {
                    vec![]
                };
            }
            _ => return,
        }
        self.sync_visibility(cx);
        cx.notify();
    }
}

#[cfg(all(test, any(target_os = "linux", windows, target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn empty_native_cookies_are_anonymous_but_errors_and_rejected_rows_are_not() {
        let authority = crate::browser_session::SessionAuthority::new();
        let page = "https://example.test/watch";
        assert!(matches!(
            cookie_grant(&authority, page, Ok(vec![])),
            Ok(None)
        ));
        assert!(cookie_grant(&authority, page, Err(())).is_err());
        let bad = wry::cookie::Cookie::build(("synthetic", "value"))
            .domain("other.test")
            .path("/")
            .build();
        assert!(cookie_grant(&authority, page, Ok(vec![bad])).is_err());
        let valid = wry::cookie::Cookie::build(("synthetic", "value"))
            .domain("example.test")
            .path("/")
            .secure(true)
            .build();
        assert!(
            matches!(cookie_grant(&authority, page, Ok(vec![valid])), Ok(Some(grant)) if grant.valid(page))
        );
    }

    #[test]
    fn history_probe_only_confirms_the_moved_ready_document_for_this_traversal() {
        let before = "https://example.test/a";
        let after = "https://example.test/b";
        let pending = HistoryTraversal::new(8, before.into());
        let ready = serde_json::json!({"page": after, "complete": true}).to_string();
        let old_doc = serde_json::json!({"page": before, "complete": true}).to_string();
        let loading = serde_json::json!({"page": after, "complete": false}).to_string();
        assert!(!pending.moved(before));
        assert!(pending.moved(after));
        assert!(!pending.confirms(7, after, after, &ready));
        assert!(!pending.confirms(8, after, before, &ready));
        assert!(!pending.confirms(8, after, after, &old_doc));
        assert!(!pending.confirms(8, after, after, &loading));
        assert!(!pending.confirms(8, after, after, "null"));
        assert!(!pending.confirms(8, after, after, &" ".repeat(65537)));
        assert!(!pending.confirms(8, before, before, &old_doc));
        // A normal URL-changing SPA traversal completes without load events.
        assert!(pending.confirms(8, after, after, &ready));
    }
}

#[cfg(all(test, windows))]
#[gpui_kit::test]
fn windows_async_creation_serializes_requests_and_disregards_cleared_generation(
    cx: &mut gpui_kit::TestAppContext,
) {
    let state = cx.update(|cx| {
        gpui_kit::init(cx);
        let st = crate::app_state::AppState::new_for_test();
        crate::themes::apply_theme(&st.config.theme, cx);
        cx.new(|_| st)
    });
    let (window, view) = crate::ui_tests::open_test_window(
        cx,
        gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)),
        |window, cx| cx.new(|cx| BrowserView::new(state, window, cx)),
    );
    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |b, cx| {
            // Entering Browser schedules warm-up, but must not start a child or
            // block an immediate real Go. The GPUI test window has no native
            // handle, so navigating can safely exercise the fallback without Wry.
            b.enter(window, cx);
            let first_ticket = b
                .scheduled_prewarm
                .expect("cold Browser schedules idle warm-up");
            assert!(!b.creating_guest() && !b.creation_blocks_navigation());
            b.leave(cx);
            assert!(b.scheduled_prewarm.is_none());
            b.enter(window, cx);
            assert_ne!(b.scheduled_prewarm, Some(first_ticket));
            assert!(b.scheduled_prewarm.is_some());
            b.navigate("https://example.test/priority", window, cx);
            assert!(
                b.scheduled_prewarm.is_none(),
                "explicit Go cancels the delayed warm-up"
            );
            assert_eq!(b.current.as_deref(), Some("https://example.test/priority"));
            assert!(!b.creating_guest() && b.unavailable);
            b.clear(window, cx);
            // Fake the pending native operation without calling WebView2 from a
            // test window. The actual Windows CI smoke constructs a real child.
            b.generation = 7;
            b.pending_guest = Some(7);
            b.home = true;
            b.current = None;
            b.loading = false;
            assert!(
                !b.creation_blocks_navigation(),
                "blank warming guest accepts first URL"
            );
            b.navigate("https://example.test/first", window, cx);
            assert_eq!(
                b.pending_initial_url.as_deref(),
                Some("https://example.test/first")
            );
            assert!(b.creation_blocks_navigation() && b.loading && !b.home);
            b.navigate("https://example.test/other", window, cx);
            assert_eq!(b.current.as_deref(), Some("https://example.test/first"));
            assert_eq!(b.pending_guest, Some(7));
            b.clear(window, cx);
            assert_eq!(b.generation, 8);
            assert_eq!(b.pending_guest, Some(7));
            assert!(b.pending_initial_url.is_none());
            b.finish_windows_creation(7, cx);
            assert!(b.home && !b.unavailable && !b.loading);
            assert!(!b.creating_guest() && b.current.is_none());
            b.generation = 9;
            b.pending_guest = Some(9);
            b.home = false;
            b.loading = true;
            b.current = Some("https://example.test/fallback".into());
            b.pending_initial_url = b.current.clone();
            b.finish_windows_creation(9, cx);
            assert!(!b.creating_guest() && !b.loading && b.unavailable);
            assert!(b.pending_initial_url.is_none());
            assert_eq!(b.current.as_deref(), Some("https://example.test/fallback"));
        });
    })
    .unwrap();
}
