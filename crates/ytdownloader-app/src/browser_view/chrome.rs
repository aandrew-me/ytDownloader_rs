//! Native GPUI controls and panels; the guest is never underneath a confirmation or media picker.
use super::{BrowserView, SITES};
use crate::assets::AppIcon;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px,
};
impl BrowserView {
    fn toolbar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let control = |id: &'static str, icon: Icon, label: String, disabled: bool| {
            Button::new(id)
                .ghost()
                .size(px(40.))
                .icon(icon.size(px(20.)))
                .tooltip(label.clone())
                .accessibility_label(label)
                .disabled(disabled)
        };
        h_flex()
            .flex_shrink_0()
            .p(px(3.))
            .rounded_xl()
            .bg(cx.theme().secondary)
            .gap_1()
            .items_center()
            .child(
                control(
                    "browser-back",
                    Icon::new(Lucide::ArrowLeft),
                    self.t(cx, "browserBack", "Back"),
                    if self.home {
                        self.current.is_none() || self.creating_guest()
                    } else {
                        self.loading || self.creating_guest() || !self.can_back
                    },
                )
                .on_click(cx.listener(|b, _, w, cx| b.history(true, w, cx))),
            )
            .child(
                control(
                    "browser-forward",
                    Icon::new(Lucide::ArrowRight),
                    self.t(cx, "browserForward", "Forward"),
                    self.home || self.loading || self.creating_guest() || !self.can_forward,
                )
                .on_click(cx.listener(|b, _, w, cx| b.history(false, w, cx))),
            )
            .child(
                control(
                    "browser-reload",
                    Icon::new(Lucide::RefreshCw),
                    self.t(cx, "browserReload", "Reload"),
                    self.home || self.creating_guest(),
                )
                .on_click(cx.listener(|b, _, w, cx| b.reload(w, cx))),
            )
            .child(
                control(
                    "browser-home",
                    Icon::empty().path("svg/browser-home.svg"),
                    self.t(cx, "browserHome", "Home"),
                    false,
                )
                .on_click(cx.listener(|b, _, w, cx| b.show_home(w, cx))),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(Input::new(&self.address).w_full().large())
                    .capture_key_down(cx.listener(|b, ev: &gpui_kit::KeyDownEvent, w, cx| {
                        if ev.keystroke.key == "escape"
                            && !gpui_kit::base::GlobalState::is_in_deferred_context(cx)
                        {
                            let value = b.live_url(cx).unwrap_or_default();
                            b.address.update(cx, |s, cx| s.set_value(value, w, cx));
                        }
                    })),
            )
            .child(
                control(
                    "browser-go",
                    Icon::empty().path("svg/browser-go.svg"),
                    self.t(cx, "browserGo", "Go"),
                    self.creating_guest(),
                )
                .on_click(cx.listener(|b, _, w, cx| b.submit(w, cx))),
            )
            .child(
                control(
                    "browser-external",
                    Icon::new(Lucide::ExternalLink),
                    self.t(cx, "browserExternal", "Open in external browser"),
                    self.home || self.loading || self.creating_guest() || self.navigation_failed,
                )
                .on_click(cx.listener(|b, _, w, cx| b.external(w, cx))),
            )
    }

    fn shortcuts(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .w_full()
            .max_w(px(472.))
            .flex_wrap()
            .justify_center()
            .gap(px(10.))
            .children(SITES.iter().enumerate().map(|(i, site)| {
                let color = site
                    .color
                    .map(|c| gpui_kit::Hsla::from(gpui_kit::rgb(c)))
                    .unwrap_or(cx.theme().foreground);
                let logo = Icon::empty()
                    .path(site.icon)
                    .size(px(24.))
                    .text_color(color);
                Button::new(("browser-shortcut", i))
                    .w(px(150.))
                    .h(px(54.))
                    .rounded_xl()
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(cx.theme().secondary_hover)
                            .foreground(cx.theme().foreground)
                            .hover(cx.theme().muted)
                            .active(cx.theme().secondary_active)
                            .shadow(false),
                    )
                    .border_1()
                    .border_color(cx.theme().border)
                    .accessibility_label(site.name)
                    .disabled(self.creating_guest())
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2p5()
                            .child(logo)
                            .child(site.name),
                    )
                    .on_click(cx.listener(move |b, _, w, cx| b.navigate(site.url, w, cx)))
            }))
    }

    fn home_panel(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let heading = div()
            .text_2xl()
            .font_bold()
            .child(self.t(cx, "homepage", "Homepage"));
        let hint = div()
            .max_w(px(472.))
            .text_lg()
            .whitespace_normal()
            .text_color(muted)
            .child(self.t(
                cx,
                "browserFindMedia",
                "Open a website to find media to download. Sign in if the site requires it.",
            ));
        let chevron = if self.privacy {
            Lucide::ChevronUp
        } else {
            Lucide::ChevronDown
        };
        let privacy = Button::new("browser-privacy")
            .ghost()
            .aria_expanded(self.privacy)
            .icon(
                Icon::empty()
                    .path("svg/browser-privacy.svg")
                    .text_color(cx.theme().primary),
            )
            .label(self.t(cx, "browserPrivacy", "Privacy & cookies"))
            .child(Icon::new(chevron).small())
            .on_click(cx.listener(|b, _, _, cx| {
                b.privacy = !b.privacy;
                cx.notify();
            }));
        let panel = v_flex().w_full().flex_shrink_0().items_center().gap_4().text_center()
            .child(Icon::new(AppIcon::NavBrowser).size(px(52.)).text_color(cx.theme().primary))
            .child(v_flex().items_center().gap_2().child(heading).child(hint))
            .child(self.shortcuts(cx))
            .child(privacy)
            .when(self.privacy, |el| el.child(div().max_w(px(580.)).whitespace_normal().text_sm().text_color(muted)
                .child(self.t(cx,"browserPrivateSession","Browsing uses a private session, discarded when the app closes. On loaded HTTPS pages, “Use this site's sign-in” starts enabled; uncheck it to download without these cookies. Matching cookies are temporarily passed to yt-dlp only when you request Download this page, never just while browsing. If no cookies exist for the page, the download continues without them. Some cookies may be unavailable, and yt-dlp applies its own cookie rules."))));
        v_flex()
            .id("browser-welcome")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .child(div().flex_1())
            .child(panel)
            .child(div().flex_1())
    }
    fn content(&self, cx: &Context<Self>) -> gpui_kit::AnyElement {
        if self.confirm_clear {
            return v_flex().size_full().items_center().justify_center().gap_3().p_4().text_center()
                .child(self.t(cx,"browserClearPrivateConfirm","End the private browsing session, sign out of all sites, and revoke its download sign-ins?"))
                .child(h_flex().gap_2()
                    .child(Button::new("browser-cancel-clear").label(self.t(cx,"cancel","Cancel"))
                        .on_click(cx.listener(|b,_,_,cx|{b.confirm_clear=false;b.sync_visibility(cx);cx.notify();})))
                    .child(Button::new("browser-confirm-clear").primary().label(self.t(cx,"browserClear","Clear browsing data"))
                        .on_click(cx.listener(|b,_,w,cx|b.clear(w,cx))))).into_any_element();
        }
        if self.media_open {
            let hint = if self.scanning {
                self.t(cx, "browserScanning", "Scanning the page…")
            } else {
                self.t(cx,"browserDirectHint","Play a video, then scan again. Only direct audio and video file links from this site without query strings or fragments are listed. Streaming manifests are not supported.")
            };
            return v_flex()
                .size_full()
                .min_h_0()
                .p_4()
                .gap_3()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().font_semibold().child(format!(
                            "{} ({})",
                            self.t(cx, "detectedMedia", "Detected media"),
                            self.media.len()
                        )))
                        .child(
                            Button::new("browser-scan-again")
                                .small()
                                .label(self.t(cx, "browserScanAgain", "Scan again"))
                                .on_click(cx.listener(|b, _, w, cx| b.scan(w, cx))),
                        )
                        .child(
                            Button::new("browser-close-media")
                                .small()
                                .label(self.t(cx, "close", "Close"))
                                .on_click(cx.listener(|b, _, _, cx| {
                                    b.invalidate_media();
                                    b.sync_visibility(cx);
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(hint),
                )
                .child(
                    v_flex()
                        .id("browser-media-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .gap_1()
                        .children(self.media.iter().enumerate().map(|(i, item)| {
                            Button::new(("browser-media-choice", i))
                                .label(item.label.clone())
                                .on_click(
                                    cx.listener(move |b, _, w, cx| b.download(Some(i), w, cx)),
                                )
                        })),
                )
                .into_any_element();
        }
        if self.home {
            return self.home_panel(cx).into_any_element();
        }
        if self.unavailable {
            #[cfg(target_os="linux")]
            let message=self.t(cx,"browserUnavailableLinux","The embedded browser needs an X11 window and WebKitGTK. On Wayland, restart with YTDOWNLOADER_BROWSER_X11=1 to use XWayland. You can still open this address externally or send it to Downloads.");
            #[cfg(windows)]
            let message=self.t(cx,"browserUnavailableWindows","The embedded browser needs a current Microsoft Edge WebView2 Runtime. Install or update WebView2, then retry. You can still open this address externally or send it to Downloads.");
            #[cfg(not(any(windows,target_os="linux")))]
            let message=self.t(cx,"browserUnavailable","The embedded browser is unavailable on this system. Open this address in your default browser or send it to Downloads.");
            return v_flex()
                .size_full()
                .gap_3()
                .items_center()
                .justify_center()
                .p_4()
                .text_center()
                .child(div().max_w(px(560.)).text_sm().child(message))
                .child(
                    Button::new("browser-open-system")
                        .label(self.t(cx, "browserExternal", "Open in external browser"))
                        .on_click(cx.listener(|b, _, w, cx| b.external(w, cx))),
                )
                .into_any_element();
        }
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        if let Some(view) = &self.guest
            && !self.blocked
        {
            return view.clone().into_any_element();
        }
        div().into_any_element()
    }
    fn status_text(&self, cx: &App) -> Option<String> {
        let (key, fallback) = self.status?.message();
        Some(self.t(cx, key, fallback))
    }
}
impl Render for BrowserView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_visibility(cx);
        let prompt = self.t(cx, "browserAddress", "Enter a web address");
        if self.address.read(cx).presentation().placeholder().as_str() != prompt {
            self.address
                .update(cx, |s, cx| s.set_placeholder(prompt, window, cx));
        }
        let page = !self.home && self.current.is_some();
        let notice = if self.capturing_site && page {
            Some(self.t(cx, "browserPreparingCookies", "Preparing site sign-in…"))
        } else {
            self.status_text(cx).or_else(|| {
                (self.loading && page).then(|| self.t(cx, "browserLoading", "Loading…"))
            })
        };
        v_flex()
            .id("browser-view")
            .test_support()
            .size_full()
            .min_w_0()
            .min_h_0()
            .px_7().py_6().gap_3()
            .child(self.toolbar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .rounded_xl().bg(cx.theme().secondary)
                    .child(self.content(cx)),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("browser-clear")
                            .ghost().icon(AppIcon::Trash).text_color(cx.theme().muted_foreground)
                            .label(self.t(cx, "browserClear", "Clear browsing data"))
                            .disabled(self.current.is_none())
                            .on_click(cx.listener(|b, _, _, cx| {
                                b.confirm_clear = true;
                                b.cancel_site_consent();
                                b.invalidate_media();
                                b.sync_visibility(cx);
                                cx.notify();
                            })),
                    )
                    .when(page, |row| {
                        row.child(
                            Checkbox::new("browser-use-site-session")
                                .small()
                                .label(self.t(cx, "browserUseSiteSession", "Use this site's sign-in"))
                                .checked(self.site_session_selected())
                                .disabled(!self.site_session_available() || self.capturing_site)
                                .on_click(cx.listener(|b, yes: &bool, w, cx| b.choose_site_session(*yes, w, cx))),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("browser-media").icon(Icon::empty().path("svg/browser-media.svg"))
                            .label(self.t(cx, "detectedMedia", "Detected media"))
                            .disabled(
                                !page
                                    || self.loading
                                    || self.creating_guest()
                                    || self.navigation_failed
                                    || !self.has_guest()
                                    || self.confirm_clear,
                            )
                            .on_click(cx.listener(|b, _, w, cx| b.scan(w, cx))),
                    )
                    .child(
                        Button::new("browser-download")
                            .success().icon(Lucide::Download)
                            .label(self.t(cx, "browserDownload", "Download this page"))
                            .disabled(
                                !page
                                    || self.loading
                                    || self.creating_guest()
                                    || self.navigation_failed
                                    || self.confirm_clear
                                    || self.capturing_site,
                            )
                            .on_click(cx.listener(|b, _, w, cx| b.download(None, w, cx))),
                    ),
            )
            .when(page && (self.media_open || !self.site_session_available()), |col| {
                col.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(if self.media_open {
                            self.t(cx, "browserPrivateMediaHint", "Close Detected media to use this site's sign-in for Download this page.")
                        } else {
                            self.t(cx, "browserPrivateUnavailableHint", "Site sign-in sharing is available only on a loaded HTTPS page in the embedded browser.")
                        }),
                )
            })
            .when_some(notice, |col, text| {
                col.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(text),
                )
            })
    }
}
