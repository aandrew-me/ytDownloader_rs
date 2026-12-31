"""Exercise the Linux app's actual Browser UI and WebKit surface on a clean Xvfb display.

cargo build --locked -p ytdownloader-app --features gpui-kit/driver
xvfb-run -a /usr/bin/python3 scripts/smoke_browser.py target/debug/ytdownloader-rs

Uses a debug-only GPUI stdin driver, a loopback-only fixture and Pillow's X11 capture.
"""

import argparse
import json
import os
import queue
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from PIL import Image, ImageGrab

MARKER = (11, 250, 109)


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/painted":
            self.server.loaded.set()
            self.send_response(204)
            self.end_headers()
        elif self.path in ("/fixture", "/slow"):
            if self.path == "/slow":
                self.server.slow_started.set()
                if not self.server.release_slow.wait(15):
                    self.send_error(504)
                    return
            script = (b"history.pushState({}, '', '/fixture#next');" if self.path == "/fixture" else b"")
            page = b"""<!doctype html><meta charset=utf-8><title>Browser smoke fixture</title>
                <style>html,body{height:100%;margin:0;background:#0bfa6d}</style>
                <script>addEventListener('load', () => {""" + script + b"""fetch('/painted')})</script>"""
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(page)))
            self.end_headers()
            self.wfile.write(page)
        else:
            self.send_error(404)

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
    image = ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).convert("RGB")
    pixels = image.resize((64, 48), Image.Resampling.NEAREST)
    return sum(count for count, color in pixels.getcolors(3072) if color == MARKER) > 30


def run(exe, url, fixture, tmp, fallback):
    profile = Path(tmp, "config", "ytdownloader-rs")
    profile.mkdir(parents=True)
    (profile / "ytdownloader.json").write_text(json.dumps({"autoUpdate": False}))
    # Exercise the actual metadata worker without downloading online media. The
    # fixture records the argv it was called with and answers in yt-dlp's format.
    extractor = Path(tmp, "fixture-yt-dlp")
    recorded = Path(tmp, "fixture-args")
    extractor.write_text("""#!/bin/sh
if [ "$1" = "--version" ]; then echo 2026.01.01; exit 0; fi
printf '%s\\n' "$@" > "${0%/*}/fixture-args"
printf '%s\\n' '{"id":"fixture","title":"Local fixture","duration":5,"formats":[{"format_id":"18","ext":"mp4","vcodec":"avc1","acodec":"aac","height":360}]}'
""")
    extractor.chmod(0o700)
    env = dict(os.environ, HOME=tmp, XDG_CONFIG_HOME=str(profile.parent),
               XDG_CACHE_HOME=str(Path(tmp, "cache")), XDG_DATA_HOME=str(Path(tmp, "data")),
               YTDOWNLOADER_YTDLP_PATH=str(extractor), GPUI_KIT_DRIVER="stdin",
               GPUI_KIT_DRIVER_SIZE="1000x700")
    if fallback:
        if fallback == "wayland" and not env.get("WAYLAND_DISPLAY"):
            raise RuntimeError("--wayland-fallback requires a native Wayland session")
        env.pop("DISPLAY", None)
        if fallback == "offscreen":
            env.pop("WAYLAND_DISPLAY", None)
            env.pop("WAYLAND_SOCKET", None)
        env.pop("YTDOWNLOADER_BROWSER_X11", None)
    else:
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

        def button_ready(id):
            return any(element.get("visible") and not element.get("disabled")
                       for element in command(f"find id:{id}")["elements"])

        def button_disabled(id):
            return any(element.get("visible") and element.get("disabled") is True
                       for element in command(f"find id:{id}")["elements"])

        try:
            wait_for("app sidebar", lambda: command("find id:sidebar-label-Browser")["count"])
            command("click id:sidebar-label-Browser")
            wait_for("Browser landing page", lambda: command("find id:browser-welcome")["count"])
            command("type " + url)
            command("key enter")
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
                pushed = url + "#next"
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
            command("click id:browser-download")
            wait_for("page handoff to Downloads", lambda: command("find id:home-media-panel")["count"])
            args = recorded.read_text().splitlines()
            if args[-2:] != ["--", url] or any(arg.startswith("--cookies") for arg in args):
                raise RuntimeError("Wrong page or unrequested cookies in the download handoff")
            print("PASS: Downloads showed format preview for this page, no cookies requested")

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
    modes.add_argument("--wayland-fallback", dest="fallback", action="store_const", const="wayland",
                       help="test the fallback in the current native Wayland session")
    modes.add_argument("--offscreen-fallback", dest="fallback", action="store_const", const="offscreen",
                       help="exercise the no-native-view path without a display server")
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server, tempfile.TemporaryDirectory() as tmp:
        server.loaded = threading.Event()
        server.slow_started = threading.Event()
        server.release_slow = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            run(args.executable, f"http://127.0.0.1:{server.server_port}/fixture", server, tmp, args.fallback)
        finally:
            server.shutdown()
