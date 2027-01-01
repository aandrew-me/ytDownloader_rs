"""Exercise the app's native Browser UI using a disposable profile and loopback server.

cargo build --locked -p ytdownloader-app --features gpui-kit/driver
xvfb-run -a /usr/bin/python3 scripts/smoke_browser.py target/debug/ytdownloader-rs

Use --media on Windows, macOS or Linux to test the picker without screenshots.
The Linux rendering checks also use Pillow's X11 capture.
"""

import argparse
import json
import os
import queue
import ssl
import sys
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

MARKER = (11, 250, 109)
SESSION_COOKIE = "fixture_session=synthetic-test-value"
SPA_SUFFIX = "?view=next#next"


class FixtureServer(ThreadingHTTPServer):
    def get_request(self):
        connection, address = super().get_request()
        # Even a connection that has not sent an HTTP request yet counts.
        self.request_seen.set()
        return connection, address


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.server.media and self.path in ("/fixture", "/outer", "/player", "/manifest"):
            self.serve_media()
        elif self.path == "/painted":
            if self.server.session_cookies and SESSION_COOKIE not in self.headers.get("Cookie", "").split("; "):
                # Native opt-out is meaningful only if the page actually holds a cookie.
                self.send_error(403)
                return
            self.server.painted_at = time.monotonic()
            self.server.loaded.set()
            self.send_response(204)
            self.end_headers()
        elif self.path in ("/fixture", "/slow"):
            if self.path == "/slow":
                self.server.slow_started.set()
                if not self.server.release_slow.wait(15):
                    self.send_error(504)
                    return
            script = (b"history.pushState({}, '', '/fixture?view=next#next');" if self.path == "/fixture" else b"")
            page = b"""<!doctype html><meta charset=utf-8><title>Browser smoke fixture</title>
                <style>html,body{height:100%;margin:0;background:#0bfa6d}</style>
                <script>addEventListener('load', () => {""" + script + b"""fetch('/painted')})</script>"""
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(page)))
            if self.server.session_cookies:
                self.send_header("Set-Cookie", SESSION_COOKIE + "; Path=/; Secure; HttpOnly")
                self.send_header("Set-Cookie", "fixture_other=wrong-path; Path=/private; Secure; HttpOnly")
            self.end_headers()
            self.wfile.write(page)
        else:
            self.send_error(404)

    def serve_media(self):
        mime = "text/html; charset=utf-8"
        if self.path == "/manifest":
            # A second GET would hide a failure to reuse the player's response.
            with self.server.manifest_lock:
                self.server.manifest_requests += 1
                if self.server.manifest_requests != 1:
                    self.send_error(403)
                    return
            mime = "application/vnd.apple.mpegurl"
            body = b"#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXTINF:5,\nclip.ts\n#EXT-X-ENDLIST\n"
        elif self.path == "/outer":
            body = b'<iframe src="/player"></iframe>'
        elif self.path == "/player":
            # No network request for this URL. Only a frame snapshot can find it.
            body = b"""<video></video><script>
                Object.defineProperty(document.querySelector('video'), 'currentSrc',
                    {value: new URL('/nested.mp4', location.href).href});
                </script>"""
        else:
            body = b"""<!doctype html><title>Media fixture</title><iframe src="/outer"></iframe>
                <script>addEventListener('load', async () => {
                    await (await fetch('/manifest')).text();
                    await fetch('/painted');
                });</script>"""
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def wait_for(description, check, timeout=30):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if check():
            return
        time.sleep(0.15)
    raise RuntimeError(f"Timed out: {description}")


def marker_visible():
    # Capture the X server, not a GPUI screenshot: the child is drawn by WebKit.
    from PIL import Image, ImageGrab

    image = ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).convert("RGB")
    pixels = image.resize((64, 48), Image.Resampling.NEAREST)
    return sum(count for count, color in pixels.getcolors(3072) if color == MARKER) > 30


def run(exe, url, fixture, tmp, fallback, disable_site_session, windows_runtime, windows_memory):
    config = Path(tmp, "Library", "Application Support") if sys.platform == "darwin" else Path(tmp, "config")
    profile = config / "ytdownloader-rs"
    profile.mkdir(parents=True)
    # A configured synthetic Preferences cookie must never flow through Browser.
    (profile / "ytdownloader.json").write_text(json.dumps({
        "autoUpdate": False,
        "cookieSource": "netscape",
        "netscapeCookies": "# Netscape HTTP Cookie File\nlocalhost\tFALSE\t/\tTRUE\t0\tfixture_preferences\tignored-test-value\n",
    }))
    expect_session_jar = fixture.session_cookies and not disable_site_session
    # Exercise the actual metadata worker without downloading online media. The
    # fixture records the argv it was called with and answers in yt-dlp's format.
    extractor = Path(tmp, "fixture-yt-dlp")
    recorded = Path(tmp, "fixture-args")
    recorded_cookie = Path(tmp, "fixture-cookie-capture")
    extractor.write_text("""#!/bin/sh
# Startup can also probe/update the supplied extractor asynchronously.
# Keep those harmless stub invocations separate from the metadata capture.
case "$1" in
    --version) echo 2026.01.01; exit 0 ;;
    --update|--update-to) exit 0 ;;
    -j) ;;
    *) exit 2 ;;
esac
umask 077
printf '%s\\n' "$@" > "${0%/*}/fixture-args"
for arg do
    if [ "$previous" = "--cookies" ]; then
        cp -- "$arg" "${0%/*}/fixture-cookie-capture" || exit 1
        stat -c '%a' "$arg" > "${0%/*}/fixture-cookie-mode" || exit 1
        stat -c '%a' "$(dirname "$arg")" > "${0%/*}/fixture-cookie-dir-mode" || exit 1
        break
    fi
    previous="$arg"
done
printf '%s\\n' '{"id":"fixture","title":"Local fixture","duration":5,"formats":[{"format_id":"18","ext":"mp4","vcodec":"avc1","acodec":"aac","height":360}]}'
""")
    extractor.chmod(0o700)
    env = dict(os.environ, HOME=tmp, XDG_CONFIG_HOME=str(profile.parent),
               XDG_CACHE_HOME=str(Path(tmp, "cache")), XDG_DATA_HOME=str(Path(tmp, "data")),
               YTDOWNLOADER_YTDLP_PATH=str(extractor), GPUI_KIT_DRIVER="stdin",
               GPUI_KIT_DRIVER_SIZE="1000x700")
    if windows_runtime or (fixture.media and os.name == "nt"):
        # The Windows crash regression only opens the native WebView and
        # navigates a local page. Python.exe is a harmless existing override
        # (no yt-dlp metadata/download subprocess is requested).
        env.update(APPDATA=str(profile.parent), LOCALAPPDATA=str(Path(tmp, "localdata")),
                   USERPROFILE=tmp, YTDOWNLOADER_YTDLP_PATH=sys.executable)
        env.pop("YTDOWNLOADER_BROWSER_X11", None)
    elif fallback:
        if fallback == "wayland" and not env.get("WAYLAND_DISPLAY"):
            raise RuntimeError("--wayland-fallback requires a native Wayland session")
        env.pop("DISPLAY", None)
        if fallback == "offscreen":
            env.pop("WAYLAND_DISPLAY", None)
            env.pop("WAYLAND_SOCKET", None)
        env.pop("YTDOWNLOADER_BROWSER_X11", None)
    elif sys.platform == "linux":
        env["YTDOWNLOADER_BROWSER_X11"] = "1"
    with subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          env=env, text=True, bufsize=1) as app:
        replies = queue.Queue()

        def read_replies():
            # Consume normal stdout too: text buffering and an unconditional readline
            # after select() can otherwise swallow a driver reply or hang after EOF.
            for raw in app.stdout:
                if raw.startswith('{"ok":'):
                    replies.put(raw)
            replies.put(None)

        threading.Thread(target=read_replies, daemon=True).start()

        def command(line):
            app.stdin.write(line + "\n")
            app.stdin.flush()
            try:
                raw = replies.get(timeout=30)
            except queue.Empty as err:
                raise RuntimeError(f"No driver reply for {line!r}") from err
            if raw is None:
                raise RuntimeError(f"App exited during {line!r}")
            reply = json.loads(raw)
            if not reply['ok']:
                raise RuntimeError(f"Driver command {line!r}: {reply}")
            return reply

        def address_is(expected):
            return any(element.get("value") == expected and element.get("visible")
                       for element in command("find role:textinput")["elements"])

        def sample_memory(stage=None):
            import psutil

            root = psutil.Process(app.pid)
            guests = []
            for process in root.children(recursive=True):
                try:
                    if process.name().lower() == "msedgewebview2.exe":
                        guests.append(process.memory_info())
                except psutil.NoSuchProcess:
                    continue
            if stage is None:
                return len(guests)
            print(f"MEMORY: {stage}: app private {root.memory_info().private / 2**20:.1f} MiB, "
                  f"WebView2 ({len(guests)}) private {sum(m.private for m in guests) / 2**20:.1f} MiB, "
                  f"summed RSS {sum(m.rss for m in guests) / 2**20:.1f} MiB")
            return len(guests)

        def button_ready(id):
            return any(element.get("visible") and not element.get("disabled")
                       for element in command(f"find id:{id}")["elements"])

        def button_disabled(id):
            return any(element.get("visible") and element.get("disabled") is True
                       for element in command(f"find id:{id}")["elements"])

        try:
            wait_for("app sidebar", lambda: command("find id:sidebar-label-Browser")["count"])
            if windows_memory:
                sample_memory("startup")
            entered_browser = time.monotonic()
            command("click id:sidebar-label-Browser")
            click_complete = time.monotonic()
            wait_for("Browser landing page", lambda: command("find id:browser-welcome")["count"])
            welcome_ready = time.monotonic()
            if windows_runtime:
                print(f"TIMING: Windows Browser click driver roundtrip: {(click_complete - entered_browser) * 1000:.0f} ms")
                print(f"TIMING: Windows Browser entry to visible welcome: {(welcome_ready - entered_browser) * 1000:.0f} ms")
            if fixture.request_seen.is_set():
                raise RuntimeError("Loopback fixture was contacted before the user chose a URL")
            if windows_memory:
                time.sleep(3)
                if sample_memory("welcome"):
                    raise RuntimeError("WebView2 started before the first navigation")
                if fixture.request_seen.is_set():
                    raise RuntimeError("Welcome screen contacted the fixture")
            typing_started = time.monotonic()
            command("type " + url)
            typing_finished = time.monotonic()
            if fixture.request_seen.is_set():
                raise RuntimeError("Loopback fixture was contacted before submitting the URL")
            first_submit = time.monotonic()
            command("key enter")
            if fixture.media:
                wait_for("nested player and manifest loaded", fixture.loaded.is_set, timeout=45)
                wait_for("media scan enabled", lambda: address_is(url) and button_ready("browser-media"))
                command("click id:browser-media")
                wait_for("media picker", lambda: command("find id:browser-media-list")["count"])
                wait_for("both the nested video and inspected HLS playlist",
                         lambda: all(button_ready(f"browser-media-choice-{i}") for i in range(2)))
                if fixture.manifest_requests != 1 or recorded.exists():
                    raise RuntimeError("Picker re-fetched a single-use playlist or invoked the extractor")
                print("PASS: native media picker found nested video and reused extensionless HLS")
                return
            if windows_runtime:
                if not fixture.loaded.wait(45):
                    raise RuntimeError(f"WebView2 did not execute the fixture (app exit: {app.poll()})")
                print(f"TIMING: Windows first Enter to local fixture page loaded: {(fixture.painted_at - first_submit) * 1000:.0f} ms")
                print(f"TIMING: Windows typing URL driver roundtrip: {(typing_finished - typing_started) * 1000:.0f} ms")
                print(f"TIMING: Windows welcome to first Enter: {(first_submit - welcome_ready) * 1000:.0f} ms")
                print(f"TIMING: Windows Browser entry to first local fixture page loaded: {(fixture.painted_at - entered_browser) * 1000:.0f} ms")
                wait_for("Windows browser address updated after webview creation",
                         lambda: address_is(url + SPA_SUFFIX) and button_ready("browser-download"), timeout=10)
                if windows_memory:
                    time.sleep(2)
                    if not sample_memory("active"):
                        raise RuntimeError("Cannot identify the active WebView2 process tree")
                    command("click id:sidebar-label-Home")
                    time.sleep(18)
                    sample_memory("hidden")
                    command("click id:sidebar-label-Browser")
                    wait_for("restored page", lambda: address_is(url + SPA_SUFFIX) and button_ready("browser-download"))
                # Re-enter the address input and navigate again with a live guest.
                # This issues real key events while the input's cursor timer runs.
                command("click role:textinput")
                command("key ctrl-a")
                slow_url = url.split("/fixture", 1)[0] + "/slow"
                command("type " + slow_url)
                fixture.loaded.clear()
                fixture.release_slow.set()
                second_submit = time.monotonic()
                command("key enter")
                if not fixture.loaded.wait(45):
                    raise RuntimeError(f"WebView2 did not finish the second navigation (app exit: {app.poll()})")
                print(f"TIMING: Windows second Enter to local fixture page loaded: {(fixture.painted_at - second_submit) * 1000:.0f} ms")
                wait_for("Windows app remained interactive after native navigation",
                         lambda: address_is(slow_url) and button_ready("browser-download"), timeout=10)
                command("wait 1000")
                if app.poll() is not None:
                    raise RuntimeError("The Windows app exited while the browser was active")
                if command("find role:textinput")["count"] != 1:
                    raise RuntimeError("The browser address field was no longer interactive")
                if windows_memory:
                    command("click id:browser-home")
                    wait_for("welcome after browsing", lambda: command("find id:browser-welcome")["count"])
                    wait_for("WebView2 exit on Browser Home", lambda: not sample_memory(), timeout=15)
                    sample_memory("welcome after browsing")
                    fixture.loaded.clear()
                    command("click id:browser-back")
                    if not fixture.loaded.wait(45):
                        raise RuntimeError("Back did not reload the unloaded page")
                    wait_for("fresh page after Back",
                             lambda: address_is(slow_url) and button_ready("browser-download"))
                    command("click id:browser-clear")
                    command("click id:browser-confirm-clear")
                    wait_for("cleared session", lambda: command("find id:browser-welcome")["count"])
                    wait_for("WebView2 exit on Clear", lambda: not sample_memory(), timeout=15)
                    sample_memory("cleared")
                print("PASS: native Windows WebView2 navigation and active text cursor, no early-exit crash")
                return
            if fallback:
                wait_for("explicit embedded-browser fallback", lambda: command("find id:browser-open-system")["count"])
                if fixture.loaded.is_set():
                    raise RuntimeError("The external browser should never launch without a click")
                print(f"PASS: {fallback} shows the explicit fallback")
            else:
                if not fixture.loaded.wait(30):
                    raise RuntimeError("The local page never executed JavaScript in WebKit")
                wait_for("visible native web content", marker_visible)
                command("click id:sidebar-label-Home")
                wait_for("browser child hidden on Downloads", lambda: not marker_visible())
                command("click id:sidebar-label-Browser")
                wait_for("restored browser child", marker_visible)
                print("PASS: browser navigation, JavaScript, rendering, hide and restore")

                # pushState doesn't deliver a new document-load callback. Both
                # native history directions must promptly settle the toolbar.
                pushed = url + SPA_SUFFIX
                wait_for("same-document address", lambda: address_is(pushed), timeout=5)
                wait_for("Back available", lambda: button_ready("browser-back"), timeout=5)
                command("click id:browser-back")
                wait_for("same-document Back settled",
                         lambda: address_is(url) and button_ready("browser-download") and
                         button_ready("browser-forward"), timeout=5)
                command("click id:browser-forward")
                wait_for("same-document Forward settled",
                         lambda: address_is(pushed) and button_ready("browser-download"), timeout=5)
                wait_for("native page visible after history traversal", marker_visible, timeout=5)
                print("PASS: pushState, Back/Forward update address without a 30s load timeout")
                url = pushed
            def site_session_checked(expected):
                return any(element.get("checked") is expected and
                           (not element.get("disabled"))
                           for element in command("find id:browser-use-site-session")["elements"])

            if command("find id:browser-use-configured")["count"]:
                raise RuntimeError("Browser must not expose Preferences cookie forwarding")
            if fixture.tls:
                wait_for("eligible HTTPS site sign-in enabled by default",
                         lambda: site_session_checked(True), timeout=5)
                if disable_site_session:
                    command("click id:browser-use-site-session")
                    wait_for("site-session opt-out applied",
                             lambda: site_session_checked(False), timeout=5)
            else:
                wait_for("site-session transfer disabled on HTTP or unavailable guest",
                         lambda: button_disabled("browser-use-site-session"), timeout=5)
            command("click id:browser-download")
            wait_for("page handoff to Downloads", lambda: command("find id:home-media-panel")["count"])
            args = recorded.read_text().splitlines()
            # Home intentionally strips fragments (not part of HTTP requests, and
            # may contain auth tokens). The changed SPA query still proves the
            # current URL rather than the previous entry went to the extractor.
            worker_url = url.split("#", 1)[0]
            if args[-2:] != ["--", worker_url]:
                raise RuntimeError("Wrong page in the download handoff")
            if expect_session_jar:
                if ("--ignore-config" not in args or args.count("--cookies") != 1 or
                        any(arg.startswith("--cookies-from-browser") for arg in args)):
                    raise RuntimeError("Private session handoff did not use only its temporary jar")
                cookie_path = Path(args[args.index("--cookies") + 1])
                # The only cookie content read here was written by the test fixture,
                # never a real profile. Reject all unexpected rows/values.
                lines = [line.split("\t") for line in recorded_cookie.read_text().splitlines()
                         if line.startswith("#HttpOnly_") or (line and not line.startswith("#"))]
                expected_name, expected_value = SESSION_COOKIE.split("=")
                if (len(lines) != 1 or len(lines[0]) != 7 or
                        lines[0][:4] != ["#HttpOnly_localhost", "FALSE", "/", "TRUE"] or
                        lines[0][-2:] != [expected_name, expected_value]):
                    raise RuntimeError("Private session jar did not contain exactly the expected scoped cookie")
                # Fixture Set-Cookie is a session cookie (no Expires/Max-Age).
                # The grant's independent 15-minute lifetime is covered by Rust tests.
                if int(lines[0][4]) != 0:
                    raise RuntimeError("Session cookie expiry was not preserved")
                if (not cookie_path.is_absolute() or not cookie_path.is_relative_to(Path(tmp)) or
                        not cookie_path.name.startswith("embedded-") or cookie_path.parent.name != "cookie-inputs"):
                    raise RuntimeError("Expected a temporary cookie input inside the isolated app profile")
                if (Path(tmp, "fixture-cookie-mode").read_text().strip() != "600" or
                        Path(tmp, "fixture-cookie-dir-mode").read_text().strip() != "700"):
                    raise RuntimeError("Private session cookie input was not owner-only")
                wait_for("temporary cookie jar removed after extractor exits", lambda: not cookie_path.exists(), timeout=10)
                print("PASS: default-enabled private session sent only matching HTTPS cookie; temporary file removed")
            else:
                if any(arg.startswith("--cookies") for arg in args) or recorded_cookie.exists():
                    raise RuntimeError("Unrequested cookies in the download handoff")
                if "--ignore-config" not in args:
                    raise RuntimeError("Browser worker could inherit unrelated extractor configuration")
                print("PASS: Downloads showed format preview with no cookies from other sources")

            if not fallback:
                # A different document must not become downloadable merely
                # because its URL has changed: hold its response until checked.
                command("click id:sidebar-label-Browser")
                wait_for("browser address restored", lambda: address_is(url), timeout=5)
                command("click role:textinput")
                command("key ctrl-a")
                slow_url = url.split("/fixture", 1)[0] + "/slow"
                command("type " + slow_url)
                fixture.loaded.clear()
                command("key enter")
                if not fixture.slow_started.wait(5):
                    raise RuntimeError("The different-document request did not start")
                wait_for("Download disabled until document ready",
                         lambda: button_disabled("browser-download"), timeout=5)
                fixture.release_slow.set()
                if not fixture.loaded.wait(10):
                    raise RuntimeError("The different-document page never finished")
                wait_for("different-document navigation settled",
                         lambda: address_is(slow_url) and button_ready("browser-download"), timeout=5)
                print("PASS: full navigation remains gated until new document loads")
                if fixture.tls:
                    wait_for("site-session preference preserved across navigation",
                             lambda: site_session_checked(not disable_site_session), timeout=5)
        finally:
            fixture.release_slow.set()
            app.terminate()
            try:
                app.wait(5)
            except subprocess.TimeoutExpired:
                app.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--media", action="store_true", help="verify native media detection and playlist reuse")
    modes.add_argument("--wayland-fallback", dest="fallback", action="store_const", const="wayland",
                       help="test the fallback in the current native Wayland session")
    modes.add_argument("--offscreen-fallback", dest="fallback", action="store_const", const="offscreen",
                       help="exercise the no-native-view path without a display server")
    modes.add_argument("--windows-runtime", action="store_true",
                       help="native WebView2 navigation/crash check on Windows, no screenshots")
    parser.add_argument("--windows-memory", action="store_true",
                        help="measure WebView2 memory across the browser lifecycle (requires psutil)")
    parser.add_argument("--tls-cert", type=Path, help="trusted test localhost leaf certificate PEM")
    parser.add_argument("--tls-key", type=Path, help="test-only localhost private key PEM")
    parser.add_argument("--no-site-session", action="store_true",
                        help="explicitly uncheck the default-enabled private session transfer")
    parser.add_argument("--no-fixture-cookies", action="store_true",
                        help="serve HTTPS without browser cookies, ensuring public pages still work")
    args = parser.parse_args()
    if args.media and args.tls_cert:
        parser.error("--media requires the HTTP fixture")
    if bool(args.tls_cert) != bool(args.tls_key):
        parser.error("--tls-cert and --tls-key are required together")
    if args.windows_memory and not args.windows_runtime:
        parser.error("--windows-memory requires --windows-runtime")
    if args.windows_runtime and (os.name != "nt" or args.tls_cert or args.no_site_session or args.no_fixture_cookies):
        parser.error("--windows-runtime requires Windows and the HTTP fixture")
    if args.fallback and args.tls_cert:
        parser.error("The TLS fixture requires native rendering, not fallback mode")
    if (args.no_site_session or args.no_fixture_cookies) and not args.tls_cert:
        parser.error("Cookie test modes require native HTTPS fixture")
    with FixtureServer(("127.0.0.1", 0), Fixture) as server, tempfile.TemporaryDirectory() as tmp:
        server.media = args.media
        server.manifest_requests = 0
        server.manifest_lock = threading.Lock()
        server.tls = args.tls_cert is not None
        server.session_cookies = server.tls and not args.no_fixture_cookies
        if server.tls:
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            context.load_cert_chain(args.tls_cert, args.tls_key)
            server.socket = context.wrap_socket(server.socket, server_side=True)
        server.loaded = threading.Event()
        server.request_seen = threading.Event()
        server.painted_at = None
        server.slow_started = threading.Event()
        server.release_slow = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            base = "https://localhost" if server.tls else "http://127.0.0.1"
            run(args.executable, f"{base}:{server.server_port}/fixture", server, tmp, args.fallback, args.no_site_session, args.windows_runtime, args.windows_memory)
        finally:
            server.shutdown()
