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
    capture: super::frames::Capture,
) -> wry::WebViewBuilder<'a> {
    use wry::{NewWindowResponse, PageLoadEvent, PermissionResponse};
    #[cfg(not(windows))]
    let builder = {
        let messages = capture.clone();
        builder.with_ipc_handler(move |req| messages.receive(req.body()))
    };
    builder
        .with_initialization_script_for_main_only(
            include_str!("frames.js").replace("__SNAPSHOT__", crate::browser_media::SNAPSHOT_JS),
            false,
        )
        .with_incognito(true)
        .with_initialization_script_for_main_only(include_str!("observe.js"), false)
        .with_initialization_script_for_main_only(include_str!("playback.js"), false)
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
            if matches!(ev, PageLoadEvent::Started) {
                capture.clear();
            }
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
    capture: super::frames::Capture,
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
    let raw = guest_builder(builder, epoch, tx, nav, capture.clone())
        .build_as_child(&parking)
        .map_err(|_| ())?;
    let _ = capture.install(&raw);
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
        self.capture = Default::default();
        let builder = guest_builder(
            wry::WebViewBuilder::new(),
            self.generation,
            self.tx.clone(),
            self.guest_navigation.clone(),
            self.capture.clone(),
        )
        .with_url(url);
        let view = gpui_webview::WebView::build(builder, window, cx).map_err(|_| ())?;
        #[cfg(target_os = "linux")]
        self.capture.install(view.raw());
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

    // WebKit uses native visibility to manage background pages. WebView2
    // additionally offers a memory target that keeps scripts and sessions live.
    pub(super) fn sync_guest_activity(&mut self, cx: &mut Context<Self>) {
        #[cfg(windows)]
        if self.active && !self.home {
            self.idle_timer = None;
            if self.low_memory {
                self.set_low_memory(false, cx);
            }
        } else if self.has_guest() && !self.low_memory && self.idle_timer.is_none() {
            let generation = self.generation;
            self.idle_timer = Some(cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(15))
                    .await;
                let _ = view.update(cx, |v, cx| {
                    if v.generation == generation && (!v.active || v.home) {
                        v.set_low_memory(true, cx);
                    }
                });
            }));
        }
        self.sync_visibility(cx);
    }

    #[cfg(windows)]
    fn set_low_memory(&mut self, low: bool, cx: &App) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_19,
        };
        use windows::core::Interface as _;
        use wry::WebViewExtWindows as _;

        let Some(guest) = &self.guest else { return };
        // Older runtimes still support private browsing but lack this interface.
        let Ok(webview) = guest.read(cx).raw().webview().cast::<ICoreWebView2_19>() else {
            return;
        };
        let target = if low {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        };
        // SAFETY: the guest owns a live controller on this GPUI foreground thread.
        if unsafe { webview.SetMemoryUsageTargetLevel(target) }.is_ok() {
            self.low_memory = low;
        }
    }

    #[cfg(windows)]
    pub(super) fn create_guest(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ()> {
        let parent = WindowsParent::from_window(window).ok_or(())?;
        self.generation = self.generation.wrapping_add(1);
        self.guest_navigation = Arc::new(AtomicU64::new(0));
        let epoch = self.generation;
        self.capture = Default::default();
        let capture = self.capture.clone();
        let native_navigation = self.guest_navigation.clone();
        let tx = self.tx.clone();
        self.pending_guest = Some(epoch);
        let url = url.to_owned();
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
            let Ok((raw, context, parking)) =
                build_windows_guest(epoch, tx, native_navigation, capture)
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
                    v.loading = true;
                    v.load_started = std::time::Instant::now();
                    v.start_url_watch(w, cx);
                    v.sync_guest_activity(cx);
                    cx.notify();
                    Some(handle)
                })
                .ok()
                .flatten();
            // A stale native child, if any, must be destroyed before its context
            // and before the hidden parking parent. Drop it outside GPUI.
            drop(raw);
            drop(context);
            drop(parking);
            let Some(handle) = handle else {
                return;
            };
            // Initial real navigation begins only after attachment; blank-page
            // callbacks from native startup cannot prematurely complete it.
            let valid = view
                .update_in(cx, |v, w, _| {
                    v.pending_guest == Some(epoch)
                        && v.generation == epoch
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
    pub(crate) fn live_url(&self, _cx: &App) -> Option<String> {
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
                            if !v.loading
                                && !v.media_open
                                && !v.home
                                && !v.blocked
                                && !v.confirm_clear
                                && let (Some(url), Some(guest)) =
                                    (v.current.clone(), v.guest.as_ref())
                            {
                                let tx = v.tx.clone();
                                let epoch = v.generation;
                                let scan = v.scan_generation;
                                let _ = guest.read(cx).raw().evaluate_script_with_callback(
                                    crate::browser_media::SNAPSHOT_JS,
                                    move |json| {
                                        let _ = tx.try_send(GuestEvent::Count(
                                            epoch,
                                            scan,
                                            url.clone(),
                                            json,
                                        ));
                                    },
                                );
                            }
                            if (!v.loading && v.refresh_location(window, cx))
                                || expired
                                || v.recording.strong_count() > 0
                            {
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
                    self.hidden_sources.clear();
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
            GuestEvent::Retry(scan, index, seconds)
                if self.media_open && scan == self.scan_generation =>
            {
                let retry = self.t(cx, "retry", "Retry");
                if let Some(row) = self.media.get_mut(index)
                    && row.qualities.is_empty()
                {
                    row.error = Some(format!("{retry} · {seconds}s"));
                }
            }
            GuestEvent::Count(epoch, scan, url, snapshot)
                if self.generation == epoch
                    && self.scan_generation == scan
                    && !self.media_open
                    && self.current.as_ref() == Some(&url) =>
            {
                let count = self
                    .candidates(&url, &snapshot)
                    .iter()
                    .filter(|row| row.player.is_some() || !self.hidden_sources.contains(&row.url))
                    .count();
                if count == self.media_count {
                    return;
                }
                self.media_count = count;
            }
            GuestEvent::Media(epoch, scan, url, snapshot)
                if self.generation == epoch && self.scan_generation == scan && self.media_open =>
            {
                self.scanning = false;
                self.media = if self.live_url(cx).as_deref() == Some(&url) {
                    self.candidates(&url, &snapshot)
                } else {
                    vec![]
                };
                self.media_count = self.media.len();
                if self.share_site_sign_in
                    && crate::browser_session::canonical(&url).is_some()
                    && !self.media.is_empty()
                    && let Some(guest) = &self.guest
                {
                    let handle = guest.read(cx).handle();
                    let consent = self.site_consent_for(url.clone());
                    self.scanning = true;
                    let active = self.cookie_authority.media_active.clone();
                    let rows = std::mem::take(&mut self.media);
                    cx.spawn(async move |view, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(1))
                            .await;
                        let valid = |v: &Self, cx: &App| {
                            v.scan_generation == scan
                                && v.matches_site_consent(&consent, &url)
                                && v.share_site_sign_in
                                && v.live_url(cx).as_deref() == Some(&url)
                        };
                        let cookies =
                            if view.update(cx, |v, cx| valid(v, cx)).unwrap_or(false) {
                                handle.raw().cookies_for_url(&url).ok().and_then(|jar| {
                                    crate::browser_session::media_cookies(&url, jar)
                                })
                            } else {
                                None
                            };
                        drop(handle);
                        let _ = view.update(cx, |v, cx| {
                            if scan != v.scan_generation {
                                return;
                            }
                            v.scanning = false;
                            if valid(v, cx) {
                                if let Some(lookup) = cookies {
                                    let lookup: ytdownloader_core::media::CookieLookup =
                                        Arc::new(move |url| {
                                            if active.load(Ordering::Acquire) {
                                                lookup(url)
                                            } else {
                                                None
                                            }
                                        });
                                    for row in &rows {
                                        row.media.set_cookies(lookup.clone());
                                    }
                                }
                                v.media = rows;
                                v.load_qualities(cx);
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                } else {
                    self.load_qualities(cx);
                }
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
            b.enter(window, cx);
            b.leave(cx);
            b.enter(window, cx);
            assert!(!b.creating_guest() && !b.has_guest() && b.idle_timer.is_none());
            b.navigate("https://example.test/priority", window, cx);
            assert_eq!(b.current.as_deref(), Some("https://example.test/priority"));
            assert!(!b.creating_guest() && b.unavailable);
            b.clear(window, cx);
            // Fake the pending native operation without calling WebView2 from a
            // test window. The actual Windows CI smoke constructs a real child.
            b.generation = 7;
            b.pending_guest = Some(7);
            b.home = false;
            b.current = Some("https://example.test/first".into());
            b.loading = true;
            b.navigate("https://example.test/other", window, cx);
            assert_eq!(b.current.as_deref(), Some("https://example.test/first"));
            assert_eq!(b.pending_guest, Some(7));
            b.clear(window, cx);
            assert_eq!(b.generation, 8);
            assert_eq!(b.pending_guest, Some(7));
            b.finish_windows_creation(7, cx);
            assert!(b.home && !b.unavailable && !b.loading);
            assert!(!b.creating_guest() && b.current.is_none());
            b.generation = 9;
            b.pending_guest = Some(9);
            b.home = false;
            b.loading = true;
            b.current = Some("https://example.test/fallback".into());
            b.finish_windows_creation(9, cx);
            assert!(!b.creating_guest() && !b.loading && b.unavailable);
            assert_eq!(b.current.as_deref(), Some("https://example.test/fallback"));
        });
    })
    .unwrap();
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "requires installed WebView2 and an interactive desktop"]
fn webview2_cross_origin_media() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        time::{Duration, Instant},
    };
    use windows::Win32::UI::WindowsAndMessaging::*;
    fn server(html: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buf = [0; 4096];
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                if stream.read(&mut buf).unwrap_or(0) == 0 {
                    continue;
                }
                let (mime, body) = if buf.starts_with(b"GET /manifest ") {
                    ("application/vnd.apple.mpegurl", "#EXTM3U\n")
                } else {
                    ("text/html", html.as_str())
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        format!("http://{addr}/")
    }
    fn pump() {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let child = server(
        r#"<video></video><script>
    const video=document.querySelector("video");
    Object.defineProperty(video,"currentSrc",{value:new URL("/manifest", location.href).href});
    video.play=async()=>{};
    fetch('/manifest');
    </script>"#
            .into(),
    );
    let middle = server(format!("<iframe src='{child}'></iframe>"));
    let top = server(format!("<iframe src='{middle}'></iframe>"));
    let dir = tempfile::tempdir().unwrap();
    let mut context = wry::WebContext::new(Some(dir.path().into()));
    let capture = super::frames::Capture::default();
    let parent = ParkingWindow::new().unwrap();
    let (tx, _rx) = async_channel::bounded(8);
    let guest = guest_builder(
        wry::WebViewBuilder::new_with_web_context(&mut context),
        1,
        tx,
        Arc::new(AtomicU64::new(0)),
        capture.clone(),
    )
    .build_as_child(&parent)
    .unwrap();
    capture.install(&guest).unwrap();
    guest.load_url(&top).unwrap();
    let started = Instant::now();
    let frame = loop {
        if let Some(frame) = capture.test_frame() {
            break frame;
        }
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "no frame + native response"
        );
        guest
            .evaluate_script(crate::browser_media::SNAPSHOT_JS)
            .unwrap();
        for _ in 0..10 {
            pump();
        }
    };
    for action in ["follow", "seen", "restore"] {
        let (tx, rx) = std::sync::mpsc::channel();
        let seq = capture.request(frame, tx).unwrap();
        guest
            .evaluate_script(&format!(
                r#"window.__ytdRoute({{ytdFrame:{frame},seq:{seq},id:1,owner:42,action:"{action}"}})"#
            ))
            .unwrap();
        loop {
            pump();
            if let Ok(value) = rx.try_recv() {
                assert!(value.starts_with('{'), "{action} failed");
                if action == "seen" {
                    assert!(value.contains("/manifest"));
                }
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(20));
        }
    }
}
