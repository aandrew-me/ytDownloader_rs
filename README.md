# ytDownloader RS

Rust port of [ytDownloader](https://github.com/aandrew-me/ytDownloader), built with [GPUI Kit](https://gpui-kit.com/). Designed for **faster startup, lower RAM usage, and a smaller disk footprint**, with a native desktop interface in place of Electron.

Download video and audio from hundreds of sites on **Windows, macOS, and Linux**, powered by yt-dlp and FFmpeg.

## Features

- **Video and audio downloads** from YouTube, Facebook, Instagram, TikTok, X/Twitter, and many other sites supported by yt-dlp.
- **Searchable format selection** with video quality, codec, and audio format preferences.
- **Batch and playlist downloads** - paste multiple links, download a playlist range, or select individual playlist items.
- **Embedded browser** to visit a site and send the current page or a detected media file to Downloads.
- **In-app YouTube search** to find videos without opening a browser.
- **Subscriptions** to automatically download new uploads from channels, playlists, and other collections while the app is running.
- **Time ranges, chapter downloads, and subtitles**, including downloading subtitles separately.
- **Download controls** to pause, resume, or cancel downloads, with configurable simultaneous downloads and fragment concurrency.
- **Batch media compression** with quality presets or a target file size, plus automatic detection of supported hardware encoders.
- **Flexible download settings** with custom filenames, thumbnail embedding, and additional yt-dlp arguments.
- **System or custom proxies**, browser cookies, and Netscape cookie imports.
- **No ads or trackers.**

### Browser

Open **Browser** in the sidebar and enter a web address or pick a site shortcut. The app creates the private browser only when you first navigate. The Browser Home button closes the private webview and ends its sign-in session. Back reloads the last URL in a fresh session. Switching sidebar sections keeps the page open. After 15 seconds away, supported Windows runtimes receive a request to reduce memory use while keeping the page and sign-in session alive. Use **Download this page** to pass the page to the existing yt-dlp download flow.

**Detected media** counts files, HLS/DASH playlists, and supported Media Source Extensions (MSE) players. Embedded players can report media from their own frames, including cross-origin frames. Windows also monitors WebView2 responses. On Linux and macOS detection relies on WebKit frame scripts and resource timing, which can miss requests made by workers or native players. Start playback, open the panel, choose a quality, and select **Download**. The native HTTP engine uses the download proxy, the browser user agent, and the page origin as the referrer. It does not forward cookies or call yt-dlp. FFmpeg combines local tracks for completed, unencrypted streams. Live manifests and protected media are unsupported.

**Save as it plays** has two modes. On HLS rows, choose the quality the player is using. The app follows the player's segment requests and downloads matching parts with the native HTTP engine. If the site rejects those requests or switches quality, use the MSE row when available. MSE saving collects the encoded tracks directly from the player and can rewind to fill in the beginning of a resumed video. Start saving early. If the buffer limit has been reached, reload and try again. Keep the page open while the app mutes and speeds up playback. It restores the player settings afterwards. Open Downloads for progress and cancellation.

The embedded browser uses the system web engine and its network/proxy settings, **not** the custom download proxy set in Preferences. The embedded session is private and is discarded on Browser Home, Clear, or exit. **Use this site's sign-in** is enabled by default on eligible HTTPS pages: **Download this page** passes matching cookies from this app's private webview to yt-dlp for metadata extraction and the confirmed download, if any exist. Uncheck the option to download without browser cookies; this choice is remembered while using the Browser. The Browser never forwards cookies configured in Preferences or reads other browser profiles. HTTP pages and unsupported native views cannot share sign-in cookies.

Session sharing selects only non-expired cookies that the native browser returns for the displayed HTTPS page and validates their domain and path. Matching parent-domain cookies returned by the native API are narrowed to the displayed hostname. The WKWebView URL cookie API on macOS may omit parent-domain cookies, so some sites may still require a different sign-in method. The native engines do not export all browser cookie isolation metadata; yt-dlp uses a standard Netscape cookie jar rather than the browser's own cookie policies. This is not a full browser-session transfer and does not guarantee that signed-in downloads work. Eligible cookies are held temporarily in memory for the selected download with a 15-minute permission window; each yt-dlp invocation gets a restricted temporary cookie file that is removed afterwards. **Clear browsing data** ends the embedded session, revokes its download permissions, and cancels associated active work without changing cookies imported in Preferences. Expired permission requires authorizing the page again.

### Subscriptions

Open **Subscriptions**, paste a collection URL, and choose a destination folder. By default, the first check records existing videos and later checks download new uploads. Choose **Download older videos and subscribe** to include the backlog, or use **Scan for missing videos** to pick specific items.

Each subscription has its own check interval and download settings. **Manual after first check** runs one automatic check, which can queue older videos if selected. Later checks require **Check now**. Pausing stops scheduled checks. Videos explicitly queued while paused can still download and retry after a restart.

**Back up** saves subscription settings and tracking data to JSON. **Import** skips matching source and folder pairs and adds subscriptions paused. Check the destination folders before resuming. Resume asks you to confirm whether the first check includes older videos. New-only subscriptions start tracking from their first successful check after import.

## Screenshots

<img width="1920" height="1280" alt="ytdownloader_rs" src="https://github.com/user-attachments/assets/e75414f4-939d-47d3-96d0-5068c154f392" />

## Local development

### Prerequisites

- A current stable Rust toolchain with Cargo.
- Git to clone the repository.
- Platform build tools:
  - **Windows:** Visual Studio Build Tools with the Desktop development with C++ workload and a Windows SDK. Release builds need the SDK's `fxc.exe`; add its directory to `PATH` or set `GPUI_FXC_PATH` to the executable's full path.
  - **macOS:** Xcode and its command-line tools.
  - **Linux:** a C/C++ toolchain and the native libraries used by GPUI. On Ubuntu/Debian, install the build dependencies used by this project's release workflow:

    ```sh
    sudo apt-get update
    sudo apt-get install -y build-essential pkg-config clang cmake libfontconfig-dev libwebkit2gtk-4.1-dev libx11-xcb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev
    ```

To use the app's download and compression features locally, install **yt-dlp**, **FFmpeg** (including `ffprobe`), and **Node.js or Deno** for yt-dlp's JavaScript challenges. Keep these tools on `PATH`.

In the app's preferences, select the system sources for yt-dlp and FFmpeg to use your installed tools. You can also set `YTDOWNLOADER_YTDLP_PATH`, `YTDOWNLOADER_FFMPEG_PATH`, `YTDOWNLOADER_NODE_PATH`, or `YTDOWNLOADER_DENO_PATH` to explicit paths. The FFmpeg override accepts either the executable or its directory; keep `ffprobe` beside it.

### Clone and run

```sh
git clone https://github.com/aandrew-me/ytdownloader_rs.git
cd ytdownloader_rs
cargo run -p ytdownloader-app
```

### Build

Build a debug or optimized release binary:

```sh
cargo build -p ytdownloader-app
cargo build --release -p ytdownloader-app
```

The executable is `target/debug/ytdownloader-rs` or `target/release/ytdownloader-rs` (`.exe` on Windows).

### Verify changes

```sh
cargo test --workspace
cargo clippy --workspace -- -D warnings
cargo build -p ytdownloader-app
```

JavaScript parity tests also run against the original project's `src/utils.js` when Node.js and a sibling `../ytDownloader` checkout are available.

On Linux, the optional native-browser smoke test exercises the actual window and a local-only page. Use a debug build; the GPUI driver is disabled in release builds. The X11 check also needs `xvfb`, `xauth` and Python Pillow with XCB support (`python3-pil` on Ubuntu). The offscreen check exercises the fallback and download handoff without a display; it does not test native rendering. CI also runs a separate loopback HTTPS fixture with a disposable trusted test CA, verifying default-enabled matching cookie transfer via a temporary file, explicit opt-out, and a public HTTPS page with no cookies. For native Wayland, run the last command inside a Wayland session, **without** Xvfb.

```sh
cargo build --locked -p ytdownloader-app --features gpui-kit/driver
xvfb-run -a /usr/bin/python3 scripts/smoke_browser.py target/debug/ytdownloader-rs
/usr/bin/python3 scripts/smoke_browser.py --offscreen-fallback target/debug/ytdownloader-rs
/usr/bin/python3 scripts/smoke_browser.py --wayland-fallback target/debug/ytdownloader-rs
```

Windows CI also launches the debug executable with WebView2, types a loopback page through the actual address field, and checks that JavaScript runs and the app stays responsive through a second navigation. It is a runtime smoke test, not a screenshot or real-site sign-in test.

```powershell
cargo build --locked -p ytdownloader-app --features gpui-kit/driver
python scripts/smoke_browser.py --windows-runtime target/debug/ytdownloader-rs.exe
```

### Project layout

- `crates/ytdownloader-core` — download orchestration, media formats, playlists, subscriptions, compression, configuration, history, and translations.
- `crates/ytdownloader-app` — GPUI desktop interface, assets, themes, and OS integration.

### Embedded browser runtime

- **Windows:** the browser uses the [Microsoft Edge WebView2 Evergreen Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Install or update it if the browser is unavailable. The app requires WebView2 101.0.1210.39 or newer to enforce private browsing.
- **macOS:** the browser uses the system WKWebView; no extra browser installation is needed.
- **Linux:** the browser uses WebKitGTK 4.1 (WebKit version 2.38 or newer) as an X11 child window. Native Wayland still works for the rest of the app. For the embedded browser in a Wayland session with XWayland installed, quit the app and start it with `YTDOWNLOADER_BROWSER_X11=1 ytdownloader-rs`. This opts only this launch into X11. WebKitGTK is a startup dependency even if you never open Browser. The `.deb` declares it automatically. For the portable archive or AppImage, install your distro’s runtime first: `libwebkit2gtk-4.1-0` (Debian/Ubuntu), `webkit2gtk4.1` (Fedora), or `webkit2gtk-4.1` (Arch). The system’s WebKit updates provide engine security fixes.

## Packaging

Packages are built with `cargo-packager` on the target OS. Before packaging, populate `crates/ytdownloader-app/resources/bin/` with Node.js (`node` or `node.exe`) and FFmpeg (`ffmpeg/bin/ffmpeg` and `ffmpeg/bin/ffprobe`, with `.exe` extensions on Windows), including any libraries needed by your FFmpeg build. The platform-specific tool download steps in [the release workflow](.github/workflows/package.yml) show the expected layout.

Install `cargo-packager`:

```sh
cargo install cargo-packager --locked
```

Build default packages for the current OS (outputs to `dist/`):

```sh
cargo packager --release
```

Build only the Windows setup `.exe` (NSIS):

```powershell
Remove-Item Env:NSISDIR -ErrorAction SilentlyContinue
cargo packager --release --formats nsis
```

> Clearing `NSISDIR` is only needed if another local NSIS installation (such as Scoop) sets `NSISDIR` globally and overrides `cargo-packager`'s bundled plugins.

Build specific formats on each target OS:

- **Windows**: `--formats nsis`, `--formats wix`
- **macOS**: `--formats app`, `--formats dmg`
- **Linux**: `--formats deb`, `--formats appimage`, `--formats pacman`
