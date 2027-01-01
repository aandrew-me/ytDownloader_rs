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
    fn media_row(&self, index: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let item = &self.media[index];
        let badge = h_flex()
            .w(px(112.))
            .h(px(63.))
            .flex_shrink_0()
            .justify_center()
            .rounded_lg()
            .bg(cx.theme().primary.opacity(0.10))
            .text_color(cx.theme().primary)
            .font_semibold()
            .overflow_hidden()
            .when_some(item.poster.as_ref(), |badge, url| {
                badge.child(crate::assets::thumbnail_img(url))
            })
            .when(item.poster.is_none(), |badge| {
                badge.child(item.kind.clone())
            });
        let mut subtitle = if item.lost {
            self.t(
                cx,
                "bufferRestart",
                "Reload the page and start saving as soon as the video starts.",
            )
        } else {
            item.label.clone()
        };
        if let Some(bytes) = item.media.known_bytes() {
            subtitle.push_str(" · ");
            subtitle.push_str(&ytdownloader_core::utils::format_bytes(bytes));
        } else if let Some((quality, _)) = item.qualities.get(item.selected)
            && let Some(bytes) = item.media.estimated_bytes(*quality, item.duration)
        {
            subtitle.push_str(" · ");
            subtitle.push_str(&format!("≈ {:.1} MiB", bytes as f64 / 1048576.));
        }
        let info = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .truncate()
                    .font_semibold()
                    .text_lg()
                    .child(item.title.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(subtitle),
            );
        // A shared frame alone cannot associate an MSE blob with a playlist.
        let player = item.player.or_else(|| {
            item.follow_id
                .filter(|_| item.error.is_none())
                .map(|id| (item.frame, id))
        });
        let mse = item.player.is_some();
        let stream = matches!(item.kind.as_str(), "HLS" | "DASH");
        let save_button = player.map(|id| {
            Button::new(("save-playing", index))
                .disabled(item.lost)
                .label(self.t(cx, "saveAsPlayed", "Save as it plays"))
                .when(mse, |b| b.success())
                .on_click(cx.listener(move |v, _, w, cx| {
                    if v.displayed_target(w, cx).is_some() {
                        v.start_media(index, Some(id), cx);
                    }
                }))
        });
        let mut header = h_flex()
            .w_full()
            .gap_4()
            .flex_wrap()
            .child(badge)
            .child(info);
        let mut actions = h_flex().gap_2().w_full().flex_wrap().items_center();
        if mse {
            header = header.children(save_button);
        } else {
            if let Some(error) = &item.error {
                actions = actions.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(error.clone()),
                );
            } else if stream && item.qualities.is_empty() {
                actions = actions.child(self.t(cx, "browserScanning", "Scanning the page…"));
            } else if stream {
                let scan = self.scan_generation;
                actions = actions.child(crate::select_choice::filter_menu(
                    Button::new(("media-quality", index)),
                    &self.t(cx, "quality", "Quality"),
                    item.qualities
                        .iter()
                        .map(|(_, label)| label.clone())
                        .collect(),
                    item.selected,
                    move |v: &mut Self, choice, _| {
                        if v.scan_generation == scan
                            && let Some(row) = v.media.get_mut(index)
                        {
                            row.selected = choice;
                        }
                    },
                    cx,
                ));
                if let Some((id, _)) = item.qualities.get(item.selected) {
                    let choices = item.media.audio_choices(*id);
                    if !choices.is_empty() {
                        let selected = item.audio_selection(&self.media);
                        let current = choices
                            .iter()
                            .position(|(id, _)| Some(*id) == selected)
                            .unwrap_or_default();
                        actions = actions.child(crate::select_choice::filter_menu(
                            Button::new(("media-audio", index)),
                            &self.t(cx, "audio", "Audio"),
                            choices.iter().map(|(_, label)| label.clone()).collect(),
                            current,
                            move |v: &mut Self, choice, _| {
                                if v.scan_generation == scan
                                    && let Some(row) = v.media.get_mut(index)
                                {
                                    row.audio =
                                        row.qualities.get(row.selected).and_then(|(id, _)| {
                                            row.media
                                                .audio_choices(*id)
                                                .get(choice)
                                                .map(|(id, _)| *id)
                                        });
                                }
                            },
                            cx,
                        ));
                    }
                }
            }
            actions = actions
                .child(div().flex_1())
                .when(stream, |a| a.children(save_button))
                .child(
                    Button::new(("browser-media-choice", index))
                        .success()
                        .label(self.t(cx, "download", "Download"))
                        .disabled(stream && item.qualities.is_empty())
                        .on_click(cx.listener(move |v, _, w, cx| v.download(Some(index), w, cx))),
                );
        }
        v_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .py_4()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(header)
            .when(!mse, |row| row.child(actions))
    }

    fn media_panel(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let header = h_flex()
            .w_full()
            .px_5()
            .py_3()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().font_semibold().text_lg().child(self.t(
                cx,
                "detectedMedia",
                "Detected media",
            )))
            .child(
                Button::new("browser-scan-again")
                    .ghost()
                    .small()
                    .label(self.t(cx, "browserScanAgain", "Scan again"))
                    .on_click(cx.listener(|v, _, w, cx| v.scan(w, cx))),
            )
            .child(
                Button::new("browser-close-media")
                    .outline()
                    .label(self.t(cx, "close", "Close"))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.invalidate_media();
                        v.sync_visibility(cx);
                        cx.notify();
                    })),
            );
        let list=v_flex().id("browser-media-list").test_support().min_h_0().flex_1().px_5().overflow_y_scroll()
            .when(self.media.is_empty(),|list| list.child(div().py_5().text_color(cx.theme().muted_foreground)
                .child(if self.scanning {self.t(cx,"browserScanning","Scanning the page…")}
                    else {self.t(cx,"browserDirectHint","Play the video, then scan again to find media files and HLS or DASH streams.")})))
            .children((0..self.media.len()).filter(|&i|!self.media[i].hidden).map(|index|self.media_row(index,cx)));
        let footer=div().px_5().py_3().bg(cx.theme().primary.opacity(0.06)).text_sm().whitespace_normal()
            .child(format!("{} · {}",self.t(cx,"saveAsPlayed","Save as it plays"),self.t(cx,"playbackHint","Keep this page open while saving. The saved video keeps its original speed and audio.")));
        let panel = v_flex()
            .w_full()
            .max_w(px(700.))
            .h(px(164. + 132. * self.media_count as f32))
            .max_h_full()
            .min_h_0()
            .rounded_2xl()
            .border_1()
            .border_color(cx.theme().border)
            .overflow_hidden()
            .bg(cx.theme().secondary)
            .child(header)
            .child(list)
            .when(self.media.iter().any(|m| m.player.is_some()), |p| {
                p.child(footer)
            });
        h_flex()
            .size_full()
            .min_h_0()
            .justify_center()
            .p_4()
            .bg(cx.theme().background)
            .child(panel)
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
            return self.media_panel(cx).into_any_element();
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
                                .checked(self.site_session_selected() || (self.media_open && self.share_site_sign_in && self.current.as_deref().and_then(crate::browser_session::canonical).is_some()))
                                .disabled(!self.site_session_available() || self.capturing_site)
                                .on_click(cx.listener(|b, yes: &bool, w, cx| b.choose_site_session(*yes, w, cx))),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("browser-media").icon(Icon::empty().path("svg/browser-media.svg"))
                            .label(self.t(cx, "detectedMedia", "Detected media"))
                            .when(self.media_count > 0, |button| button.child(
                                h_flex().justify_center().min_w(px(21.)).h(px(21.)).px_1()
                                    .rounded_full().bg(cx.theme().primary.opacity(0.18)).font_semibold()
                                    .child(self.media_count.to_string())
                            ))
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
                            self.t(cx, "browserPrivateMediaHint", "Detected media uses matching private cookies only when site sign-in is enabled. Close this panel to change the setting.")
                        } else {
                            self.t(cx, "browserPrivateUnavailableHint", "Site sign-in sharing is available only on a loaded HTTPS page in the embedded browser.")
                        }),
                )
            })
            .when_some(self.recording.upgrade(), |col, reader| {
                let text = reader.status.lock().map(|s|s.clone()).unwrap_or_default();
                let weak = std::sync::Arc::downgrade(&reader);
                let stop = Button::new("stop-save")
                    .label(self.t(cx, "stopAndSave", "Stop and save"))
                    .disabled(reader.stop.load(super::Ordering::Relaxed))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(reader) = weak.upgrade() {
                            reader.stop.store(true, super::Ordering::Relaxed);
                            cx.notify();
                        }
                    }));
                col.child(h_flex().gap_2().child(text).child(stop))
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
