//! Native engine construction, policy, and bounded, generation-scoped callbacks.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use super::GuestEvent;
use super::{BrowserView, Notice, web_url};
use gpui_kit::{App, AppContext as _, Context, Focusable as _, Window};
impl BrowserView {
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
            self.departing = None;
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
        if self.current.as_ref() == Some(&url) {
            return history_changed;
        }
        // Preserve only an unsent draft, not a stale address just because the field still has focus.
        let edited = self.address.focus_handle(cx).is_focused(window)
            && Some(self.address.read(cx).value().as_str()) != self.current.as_deref();
        self.current = Some(url.clone());
        self.configured_cookies = false;
        self.invalidate_media();
        if !self.home && !edited {
            self.address
                .update(cx, |s, cx| s.set_value(url, window, cx));
        }
        true
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(super) fn guest_event(
        &mut self,
        event: GuestEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GuestEvent::Load(epoch, loading) if self.generation == epoch && self.has_guest() => {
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
                if loading {
                    self.invalidate_media();
                    self.configured_cookies = false;
                }
                self.refresh_location(window, cx);
                self.loading = loading;
                self.load_started = std::time::Instant::now();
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
