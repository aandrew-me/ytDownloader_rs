# ytDownloader RS

Rust port of [ytDownloader](https://github.com/aandrew-me/ytDownloader), built with [GPUI Kit](https://gpui-kit.com/). Designed for **faster startup, lower RAM usage, and a smaller disk footprint**, with a native desktop interface in place of Electron.

Download video and audio from hundreds of sites on **Windows, macOS, and Linux**, powered by yt-dlp and FFmpeg.

## Features

- **Video and audio downloads** from YouTube, Facebook, Instagram, TikTok, X/Twitter, and many other sites supported by yt-dlp.
- **Searchable format selection** with video quality, codec, and audio format preferences.
- **Batch and playlist downloads** - paste multiple links, download a playlist range, or select individual playlist items.
- **In-app YouTube search** to find videos without opening a browser.
- **Subscriptions** to automatically download new uploads from channels, playlists, and other collections while the app is running.
- **Time ranges, chapter downloads, and subtitles**, including downloading subtitles separately.
- **Download controls** to pause, resume, or cancel downloads, with configurable simultaneous downloads and fragment concurrency.
- **Batch media compression** with quality presets or a target file size, plus automatic detection of supported hardware encoders.
- **Flexible download settings** with custom filenames, thumbnail embedding, and additional yt-dlp arguments.
- **System or custom proxies**, browser cookies, and Netscape cookie imports.
- **No ads or trackers.**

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
    sudo apt-get install -y build-essential pkg-config clang cmake libx11-xcb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev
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

### Project layout

- `crates/ytdownloader-core` — download orchestration, media formats, playlists, subscriptions, compression, configuration, history, and translations.
- `crates/ytdownloader-app` — GPUI desktop interface, assets, themes, and OS integration.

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
