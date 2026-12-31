use super::*;
use gpui_kit::px;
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
