use super::*;
use gpui_kit::px;

#[gpui_kit::test]
fn homepage_shortcuts_wrap_with_the_browser_width(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    cx.update(gpui_kit::init);
    for (width, columns) in [(960., 3usize), (440., 2)] {
        let state = cx.update(|cx| cx.new(|_| AppState::new_for_test()));
        let (window, _view) = crate::ui_tests::open_test_window(
            cx,
            gpui_kit::size(px(width), px(640.)),
            |window, cx| cx.new(|cx| BrowserView::new(state, window, cx)),
        );
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let tiles = (0..SITES.len())
                .map(|i| window.find(("browser-shortcut", i)).bounds())
                .collect::<Vec<_>>();
            for row in tiles.chunks(columns) {
                assert!(
                    row.iter()
                        .all(|tile| tile.origin.y == row[0].origin.y && tile.size == tiles[0].size)
                );
                assert_eq!(row[0].origin.x, tiles[0].origin.x);
            }
            assert!(tiles[columns].origin.y > tiles[0].origin.y);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn private_browser_starts_without_a_guest_and_rejects_nonweb_addresses(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::test::TestWindowExt as _;
    let state = cx.update(|cx| {
        gpui_kit::init(cx);
        let st = AppState::new_for_test();
        crate::themes::apply_theme(&st.config.theme, cx);
        cx.new(|_| st)
    });
    let (window, view) =
        crate::ui_tests::open_test_window(cx, gpui_kit::size(px(960.), px(640.)), |window, cx| {
            cx.new(|cx| BrowserView::new(state, window, cx))
        });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("browser-welcome").is_some());
        assert!(window.try_find("browser-use-configured").is_none());
        assert!(window.try_find("browser-use-site-session").is_none());
        assert!(!view.read(cx).has_guest());
        window.click("browser-privacy", cx);
        assert!(view.read(cx).privacy);
        view.update(cx, |b, cx| {
            b.address
                .update(cx, |a, cx| a.set_value("file:///tmp/secret", window, cx));
            b.submit(window, cx);
        });
        assert!(view.read(cx).status.is_some());
        assert!(!view.read(cx).has_guest());
        assert!(view.read(cx).current.is_none());
        // Simulate an unavailable platform without creating a native child in a fake window.
        view.update(cx, |b, cx| {
            b.current = Some("https://example.org/".into());
            b.unavailable = true;
            b.home = false;
            cx.notify();
        });
        view.update(cx, |b, cx| {
            assert!(
                b.displayed_target(window, cx).is_none(),
                "never act on a draft or stale URL"
            );
            b.address
                .update(cx, |a, cx| a.set_value("https://example.org/", window, cx));
            assert_eq!(
                b.displayed_target(window, cx).as_deref(),
                Some("https://example.org/")
            );
            b.loading = true;
            assert!(
                b.displayed_target(window, cx).is_none(),
                "no handoff during in-flight navigation"
            );
            b.loading = false;
            b.navigation_failed = true;
            assert!(
                b.displayed_target(window, cx).is_none(),
                "a timeout is not proof of a committed page"
            );
            b.navigation_failed = false;
        });
        view.update(cx, |b, cx| {
            b.enter(window, cx);
            b.address
                .update(cx, |a, cx| a.set_value("unsubmitted.example", window, cx));
        });
        window.render_frame(cx);
        window.press("escape", cx);
        assert_eq!(
            view.read(cx).address.read(cx).value().as_str(),
            "https://example.org/"
        );
        window.render_frame(cx);
        assert!(window.try_find("browser-open-system").is_some());
        assert!(window.try_find("browser-use-configured").is_none());
        assert!(window.try_find("browser-use-site-session").is_some());
        window.click("browser-clear", cx);
        window.render_frame(cx);
        assert!(view.read(cx).confirm_clear);
        window.click("browser-cancel-clear", cx);
        assert!(view.read(cx).current.is_some());
        window.render_frame(cx);
        window.click("browser-clear", cx);
        window.render_frame(cx);
        window.click("browser-confirm-clear", cx);
        assert!(view.read(cx).home);
        assert!(view.read(cx).current.is_none());
    })
    .unwrap();
}
#[test]
fn address_bar_accepts_hostnames_and_ports_without_executing_protocols() {
    assert_eq!(
        address_url(" EXAMPLE.org/test ").unwrap().as_str(),
        "https://example.org/test"
    );
    assert_eq!(
        address_url("localhost:8080/a").unwrap().as_str(),
        "https://localhost:8080/a"
    );
    assert_eq!(
        address_url("[::1]:8000").unwrap().as_str(),
        "https://[::1]:8000/"
    );
    for input in [
        "",
        "file:///tmp/x",
        "javascript:alert(1)",
        "data:text/html,test",
        "//evil.test",
        "/etc/passwd",
        "https://x\\@evil.test/",
        "http://user:pass@example.org",
        "http://@example.org",
        "https://example.org/\nfoo",
        "https://example.org/\u{202e}resu",
        "ftp://server/a",
    ] {
        assert!(address_url(input).is_none());
    }
}
#[test]
fn guest_actions_require_explicit_http_authorities() {
    for url in [
        "example.org",
        "https:example.org",
        "http:///a",
        "about:blank",
        "mailto:user@example.org",
        "blob:https://example.org/a",
    ] {
        assert!(web_url(url).is_none());
    }
    for site in &SITES {
        assert!(web_url(site.url).is_some());
    }
}

#[gpui_kit::test]
fn a_redirect_rejects_the_handoff_and_preserves_a_blurred_address_draft(
    cx: &mut gpui_kit::TestAppContext,
) {
    let state = cx.update(|cx| {
        gpui_kit::init(cx);
        let st = AppState::new_for_test();
        crate::themes::apply_theme(&st.config.theme, cx);
        cx.new(|_| st)
    });
    let (window, view) =
        crate::ui_tests::open_test_window(cx, gpui_kit::size(px(960.), px(640.)), |window, cx| {
            cx.new(|cx| BrowserView::new(state, window, cx))
        });
    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |b, cx| {
            let original = "https://example.test/first";
            let redirected = "https://example.test/second";
            let draft = "https://another.test/typed";
            b.home = false;
            b.unavailable = true;
            b.current = Some(original.into());
            b.address.update(cx, |a, cx| a.set_value(draft, window, cx));
            b.site_consent = Some(b.site_consent_for(original.into()));
            b.media_open = true;
            b.media = crate::browser_media::parse_snapshot(
                original,
                &serde_json::json!({"page":original,"sources":["https://example.test/a.mp4"]})
                    .to_string(),
            );
            let scan = b.scan_generation;
            // Supply the native location at the instant a toolbar click rejects
            // the stale handoff, before the ordinary URL observer has run.
            assert!(
                b.validate_displayed_target(redirected.into(), window, cx)
                    .is_none()
            );
            assert_eq!(b.current.as_deref(), Some(redirected));
            assert_eq!(b.address.read(cx).value().as_str(), draft);
            assert_eq!(b.status, Some(Notice::PageChanged));
            assert!(b.site_consent.is_none() && !b.media_open && b.media.is_empty());
            assert!(
                b.share_site_sign_in,
                "default preference survives a redirect; only an active request is cancelled"
            );
            assert_ne!(b.scan_generation, scan);
            assert!(
                b.validate_displayed_target(redirected.into(), window, cx)
                    .is_none()
            );
            assert_eq!(b.status, Some(Notice::Unsubmitted));
            // A real committed address (including a canonical equivalent) is
            // updated, not mistaken for an independently edited draft.
            b.address
                .update(cx, |a, cx| a.set_value("example.test/second", window, cx));
            let third = "https://example.test/third";
            assert!(
                b.validate_displayed_target(third.into(), window, cx)
                    .is_none()
            );
            assert_eq!(b.address.read(cx).value().as_str(), third);
            assert_eq!(
                b.validate_displayed_target(third.into(), window, cx)
                    .as_deref(),
                Some(third)
            );
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn private_cookie_consent_is_page_bound_and_never_falls_back_to_other_cookies(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::{cell::RefCell, rc::Rc};
    let state = cx.update(|cx| {
        gpui_kit::init(cx);
        let st = AppState::new_for_test();
        crate::themes::apply_theme(&st.config.theme, cx);
        cx.new(|_| st)
    });
    let (window, view) =
        crate::ui_tests::open_test_window(cx, gpui_kit::size(px(960.), px(640.)), |window, cx| {
            cx.new(|cx| BrowserView::new(state, window, cx))
        });
    let events = Rc::new(RefCell::new(Vec::new()));
    let observed = events.clone();
    let _subscription = cx.update(|cx| {
        cx.subscribe(&view, move |_, event: &BrowserEvent, _| {
            let BrowserEvent::Download {
                url,
                embedded_cookies,
            } = event
            else {
                if let BrowserEvent::Media(item) = event {
                    observed.borrow_mut().push((item.url.clone(), false));
                }
                return;
            };
            observed
                .borrow_mut()
                .push((url.clone(), embedded_cookies.is_some()));
        })
    });
    let page = "https://example.test/watch";
    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |b, cx| {
            assert!(b.site_consent.is_none() && b.share_site_sign_in);
            b.home = false;
            b.unavailable = true;
            b.current = Some(page.into());
            b.address.update(cx, |a, cx| a.set_value(page, window, cx));
            assert!(
                !b.site_session_selected(),
                "no native guest cannot offer sign-in"
            );
            b.choose_site_session(true, window, cx);
            assert!(
                b.site_consent.is_none(),
                "choosing preference does not read or authorize cookies"
            );
            // An explicitly authenticated request whose guest is unavailable
            // must fail at the native query boundary rather than try another profile.
            let consent = b.site_consent_for(page.into());
            b.site_consent = Some(consent.clone());
            assert_eq!(
                b.begin_site_session_download(consent, page.into(), window, cx),
                Err(Notice::CookieUnavailable)
            );
            b.cancel_site_consent();
            // Normal download with a visibly unavailable option is anonymous.
            b.download(None, window, cx);
            assert!(b.site_consent.is_none() && b.share_site_sign_in);

            // Actual authorization snapshots are bound to exact committed URL
            // and guest epoch, even for an identical-URL reload.
            let consent = b.site_consent_for(page.into());
            assert!(b.matches_site_consent(&consent, page));
            assert!(!b.matches_site_consent(&consent, "https://example.test/other"));
            b.site_consent = Some(consent.clone());
            b.guest_navigation.fetch_add(1, Ordering::AcqRel);
            assert_eq!(
                b.begin_site_session_download(consent, page.into(), window, cx),
                Err(Notice::PageChanged)
            );
            b.cancel_site_consent();

            // Direct media always uses anonymous handoff, even with site sign-in
            // enabled by default, and cannot accidentally reuse a page grant.
            b.site_consent = Some(b.site_consent_for(page.into()));
            b.media_open = true;
            b.media = crate::browser_media::parse_snapshot(
                page,
                &serde_json::json!({"page":page,"sources":["https://example.test/audio.mp3"]})
                    .to_string(),
            );
            b.download(Some(0), window, cx);
            assert!(b.site_consent.is_none() && b.share_site_sign_in);
            b.invalidate_media();

            // An explicit opt-out survives a reload/navigation/overlay/leave.
            b.choose_site_session(false, window, cx);
            assert!(!b.share_site_sign_in);
            b.site_consent = Some(b.site_consent_for(page.into()));
            b.leave(cx);
            assert!(b.site_consent.is_none() && !b.share_site_sign_in);
            b.enter(window, cx);
            b.site_consent = Some(b.site_consent_for(page.into()));
            b.set_blocked(true, cx);
            assert!(b.site_consent.is_none() && !b.share_site_sign_in);
            b.set_blocked(false, cx);
            b.site_consent = Some(b.site_consent_for(page.into()));
            let redirected = "https://example.test/moved";
            assert!(b.reconcile_location(redirected.into(), window, cx));
            assert!(b.site_consent.is_none() && !b.share_site_sign_in);
            b.download(None, window, cx);
            assert!(b.site_consent.is_none() && !b.share_site_sign_in);
            b.show_home(window, cx);
            assert!(!b.share_site_sign_in);
        });
    })
    .unwrap();
    // All three valid no-guest/direct/opt-out handoffs are anonymous, with
    // no Preferences profile path. Failed embedded attempts emit nothing.
    assert_eq!(
        events.borrow().as_slice(),
        &[
            ("https://example.test/watch".into(), false),
            ("https://example.test/audio.mp3".into(), false),
            ("https://example.test/moved".into(), false),
        ]
    );
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
#[gpui_kit::test]
fn clearing_browser_data_revokes_only_that_sessions_synthetic_grants(
    cx: &mut gpui_kit::TestAppContext,
) {
    let state = cx.update(|cx| {
        gpui_kit::init(cx);
        let st = AppState::new_for_test();
        crate::themes::apply_theme(&st.config.theme, cx);
        cx.new(|_| st)
    });
    let (window, view) =
        crate::ui_tests::open_test_window(cx, gpui_kit::size(px(960.), px(640.)), |window, cx| {
            cx.new(|cx| BrowserView::new(state, window, cx))
        });
    let page = "https://example.test/watch";
    let cookies = || {
        vec![
            wry::cookie::Cookie::build(("synthetic", "fixture-only"))
                .domain("example.test")
                .path("/")
                .secure(true)
                .http_only(true)
                .build(),
        ]
    };
    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |b, cx| {
            let separate = SessionAuthority::new();
            let other = separate.capture(page, cookies()).unwrap();
            let grant = b.cookie_authority.capture(page, cookies()).unwrap();
            b.site_consent = Some(b.site_consent_for(page.into()));
            b.share_site_sign_in = false;
            b.home = false;
            b.current = Some(page.to_owned());
            b.can_back = true;
            b.loading = true;
            let generation = b.generation;
            b.show_home(window, cx);
            assert!(b.home && !b.loading && !b.can_back && !b.has_guest());
            assert_ne!(b.generation, generation);
            assert_eq!(b.current.as_deref(), Some(page));
            assert!(grant.valid(page));
            b.clear(window, cx);
            assert!(b.current.is_none());
            assert!(b.home && b.site_consent.is_none() && !b.share_site_sign_in);
            assert!(!grant.valid(page));
            assert!(other.valid(page));
            let fresh = b.cookie_authority.capture(page, cookies()).unwrap();
            assert!(fresh.valid(page));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn detected_media_panel_shows_stream_and_playback_controls(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let state = cx.update(|cx| {
        gpui_kit::init(cx);
        let st = AppState::new_for_test();
        crate::themes::apply_theme(&st.config.theme, cx);
        cx.new(|_| st)
    });
    let (window, view) =
        crate::ui_tests::open_test_window(cx, gpui_kit::size(px(960.), px(680.)), |w, cx| {
            cx.new(|cx| BrowserView::new(state, w, cx))
        });
    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |v, cx| {
            let page = "https://example.test/watch";
            v.home = false;
            v.current = Some(page.into());
            v.media_open = true;
            v.capture.receive(
                &serde_json::json!({
                    "token":3, "frame":71, "snapshot":{
                        "page":"https://player.example.test/embed",
                        "sources":["https://cdn.example.test/master.m3u8"], "details":[[1280,720,90,7]],
                        "players":[[0,1,1280,720,90]]
                    }
                })
                .to_string(),
            );
            let snapshot = |token| {
                serde_json::json!({"page":page,"token":token,"sources":[],"title":"Example"})
                    .to_string()
            };
            assert!(v.candidates(page, &snapshot(2)).is_empty());
            v.media = v.candidates(page, &snapshot(3));
            assert_eq!(v.media.len(), 2);
            assert_eq!(v.media[0].frame, 71);
            assert_eq!(v.media[1].player, Some((71, 1)));
            assert_eq!(v.media[1].title, "Example");
            v.capture.clear();
            assert!(v.candidates(page, &snapshot(3)).is_empty());
            v.media[0].qualities = vec![(0, "1080p · 8128 kb/s".into()), (1, "720p".into())];
            v.media_count = v.media.len();
            cx.notify();
        });
        window.render_frame(cx);
        let list = window.find("browser-media-list").bounds();
        assert!(list.size.height > px(150.));
        for id in [
            ("media-quality", 0usize),
            ("browser-media-choice", 0),
            ("save-playing", 0),
            ("save-playing", 1),
        ] {
            let rect = window.find(id).bounds();
            assert!(rect.size.width > px(20.) && rect.right() <= list.right());
        }
        view.update(cx, |v, cx| {
            v.media[0].error = Some("Failed".into());
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find(("save-playing", 0usize)).is_none());
        assert!(window.try_find(("save-playing", 1usize)).is_some());
        // HLS following does not require the presence of a MediaSource object.
        view.update(cx, |v, cx| {
            v.media[0].error = None;
            v.media.truncate(1);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find(("save-playing", 0usize)).is_some());
        window.click("browser-close-media", cx);
        assert!(!view.read(cx).media_open);
    })
    .unwrap();
}
