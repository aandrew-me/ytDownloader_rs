//! Native engine construction, policy, and bounded, generation-scoped callbacks.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use super::GuestEvent;
use super::{BrowserView, Notice, web_url};
use gpui_kit::{App, AppContext as _, Context, Window};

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
impl BrowserView {
    pub(super) fn cancel_traversal(&mut self) {
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        {
            self.traversal = None;
        }
    }
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(super) fn create_guest(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ()> {
        use wry::{NewWindowResponse, PageLoadEvent, PermissionResponse, WebViewBuilder};
        self.generation = self.generation.wrapping_add(1);
        let epoch = self.generation;
        let tx = self.tx.clone();
        #[cfg(windows)]
        let builder = {
            use wry::WebViewBuilderExtWindows;
            // Older WebView2 silently ignores the private-profile flag. Fail closed
            // instead of telling the user a persistent browser is private.
            let raw_version = wry::webview_version().map_err(|_| ())?;
            let mut parts = raw_version.split('.').map(|s| s.parse::<u32>().ok());
            let version = (
                parts.next().flatten(),
                parts.next().flatten(),
                parts.next().flatten(),
                parts.next().flatten(),
            );
            if !matches!(version,(Some(a), Some(b), Some(c), Some(d)) if (a,b,c,d)>=(101,0,1210,39))
            {
                return Err(());
            }
            let directory = ytdownloader_core::config::user_data_dir().join("browser-runtime");
            let context = self
                .context
                .get_or_insert_with(|| wry::WebContext::new(Some(directory)));
            WebViewBuilder::new_with_web_context(context)
                .with_profile_name(format!("Private-{epoch}"))
                .with_browser_extensions_enabled(false)
                .with_default_context_menus(false)
                .with_browser_accelerator_keys(false)
        };
        #[cfg(not(windows))]
        let builder = WebViewBuilder::new();
        let builder = builder
            .with_incognito(true)
            .with_devtools(false)
            .with_general_autofill_enabled(false)
            .with_clipboard(false)
            .with_autoplay(false)
            .with_focused(false)
            .with_visible(false)
            .with_url(url)
            .with_navigation_handler(|s| web_url(&s).is_some())
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_permission_handler(|_| PermissionResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_on_page_load_handler(move |ev, _| {
                let _ = tx.force_send(GuestEvent::Load(
                    epoch,
                    matches!(ev, PageLoadEvent::Started),
                    std::time::Instant::now(),
                ));
            });
        let view = gpui_webview::WebView::build(builder, window, cx).map_err(|_| ())?;
        self.guest = Some(cx.new(|_| view));
        Ok(())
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
                if loading {
                    self.invalidate_media();
                    self.configured_cookies = false;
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
