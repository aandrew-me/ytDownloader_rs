# ytDownloader (Rust)

A native Rust desktop port of [ytDownloader](https://github.com/aandrew-me/ytDownloader) built with `gpui-kit`, using `yt-dlp`, `ffmpeg`/`ffprobe`, and a JavaScript runtime (`node` / `deno`) for media extraction and processing.

## Features

- **Downloader (`Home`)**: Single-URL, multi-URL batch, and auto-download-on-paste modes with concurrent queue control, pause/resume/cancel, desktop completion notifications, and optional quit-on-finish.
- **Format & Advanced Options**: Video/audio stream selection, audio extraction (`mp3`, `m4a`, `opus`, `wav`, `alac`, `flac`), chapter selection, time-range trimming, subtitle download, H.264 + AAC compatibility mode, custom output templates, and custom `yt-dlp` arguments.
- **YouTube Search**: Search directly via `yt-dlp` and open results in the downloader.
- **Playlists**: Batch (all or index range) and selective (per-item video/audio overrides) playlist downloads, plus thumbnail downloading and video-link export.
- **Video Compressor**: FFmpeg compression with Small/Balanced/High/Custom CRF presets, target MB or target percentage modes, and hardware encoder detection (QSV, AMF, NVENC, VA-API, VideoToolbox).
- **History & Logs**: Searchable/filterable download history (up to 800 items, CSV/JSON export) and an in-app diagnostics/log viewer with GitHub issue report generation.
- **Configuration & Compatibility**: 9 color themes, 23 embedded locales, system/custom/disabled proxy support, browser or Netscape `cookies.txt` authentication, and on-disk compatibility with Electron `ytdownloader.json`, `download_history.json`, and `cookies.txt`.

See [PORTING_TODO.md](PORTING_TODO.md) for remaining OS/desktop shell integrations and UI parity items.

## Workspace Layout

- `crates/ytdl-core` — Core parsing, format selection, playlist/search, FFmpeg compressor, `yt-dlp` orchestration, binary discovery, config/proxy, history, logs, i18n, and JS parity tests.
- `crates/ytdl-app` — GPUI desktop shell, views, themes, embedded assets, and proxied thumbnail client.
- `Packager.toml` — `cargo-packager` configuration for native installers and bundles.

## External Tools & Bundled Binaries

- **`yt-dlp`**: Automatically downloaded to `~/.ytDownloader/` on startup if not already present (or configurable to system `PATH` / a custom path in Preferences).
- **`ffmpeg`, `ffprobe`, and `node`**: Place bundled Windows/platform binaries in `crates/ytdl-app/resources/bin/` (`node` / `node.exe` and `ffmpeg/bin/{ffmpeg,ffprobe}`) or make them available on `PATH`.

## Development & Build Commands

Run the app in debug mode:

```powershell
cargo run -p ytdl-app
```

Build debug or release binaries:

```powershell
cargo build -p ytdl-app
cargo build --release -p ytdl-app
```

Run tests, Clippy, and build verification:

```powershell
cargo test --workspace
cargo clippy --workspace -- -D warnings
cargo build -p ytdl-app
```

> `crates/ytdl-core/tests/js_parity.rs` runs `../ytDownloader/src/utils.js` with `node` when both are present.

## Packaging (`cargo-packager`)

Install `cargo-packager`:

```powershell
cargo install cargo-packager --locked
```

Build default packages for the current OS (outputs to `dist/`):

```powershell
cargo packager --release
```

Build only the Windows setup `.exe` (NSIS):

```powershell
Remove-Item Env:NSISDIR -ErrorAction SilentlyContinue; cargo packager --release --formats nsis
```

> Clearing `NSISDIR` is only needed if another local NSIS installation (such as Scoop) sets `NSISDIR` globally and overrides `cargo-packager`'s bundled plugins.

Build specific formats on each target OS:

- **Windows**: `--formats nsis`, `--formats wix`
- **macOS**: `--formats app`, `--formats dmg`
- **Linux**: `--formats deb`, `--formats appimage`, `--formats pacman`

## License

GPL-3.0
