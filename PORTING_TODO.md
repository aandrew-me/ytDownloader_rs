# Remaining Porting Checklist (`../ytDownloader` → `ytdownloader_rust`)

Tracks features present in the reference Electron app (`../ytDownloader`) that are not yet ported or are deferred in `ytdownloader_rust`.

## UI Polish
- [x] **App-specific sidebar** — Replace the generic `gpui-kit` sidebar with a focused app component for the header, eight navigation items, collapse toggle, and theme footer; expose the collapse width and animation duration.

## OS & Desktop Shell Integrations
- [x] **System tray (`closeToTray`)** — Tray icon/menu (Open, Paste video link, Download playlist, Quit) and hide-to-tray on window close (`../ytDownloader/main.js`, `crates/ytdl-app/src/main.rs`).
- [x] **Global hotkey (`globalHotkeyEnabled` / `globalHotkeyAccelerator`)** — Global shortcut registration and shortcut recorder UI to focus window and paste clipboard URL (`../ytDownloader/main.js`, `../ytDownloader/src/preferences.js`, `crates/ytdl-app/src/main.rs`, `crates/ytdl-app/src/hotkey.rs`).
- [ ] **Second-instance window-focus IPC** — Focus/restore existing window on relaunch instead of exiting on lock contention (`crates/ytdl-core/src/config.rs`, `crates/ytdl-app/src/main.rs`).
- [ ] **In-app app auto-updater (`autoUpdate`, `updateChannel`)** — Startup/manual update checks, Stable/Beta channel selector, progress modal, and quit-and-install (`../ytDownloader/main.js`; Rust currently links to GitHub Releases in `crates/ytdl-app/src/about_view.rs`).
- [ ] **Taskbar progress bar** — Mirror active download progress onto the OS taskbar (`mainWindow.setProgressBar` in `../ytDownloader/main.js`).
- [x] **Initial OS locale auto-detection** — Detect system locale on first run instead of defaulting directly to `"en"` (`crates/ytdl-core/src/config.rs`).
- [ ] **Playlist completion notifications** — Trigger `notify_rust` notifications when playlist downloads finish (`crates/ytdl-app/src/playlist_view.rs`; `crates/ytdl-app/src/home.rs` already does this for single/home downloads).

## Preferences & View Parity
- [x] **Localize Preferences view** — Wire `crates/ytdl-app/src/prefs_view.rs` labels/descriptions to `st.translations` instead of hardcoded English strings.
- [x] **UI Zoom (`zoomLevel`)** — 75%–200% interface scaling preference (`../ytDownloader/html/index.html`, `../ytDownloader/src/preferences.js`).
- [x] **RTL layout support (`rightToLeft`)** — Right-to-left layout mirroring for locales like `ar-SA` and `fa-IR`.
- [ ] **Auto-scroll downloads (`autoScrollDownloads`)** — Preferences toggle and per-list auto-scroll toggle in Batch/Selective Playlist views (`../ytDownloader/html/index.html`).
- [x] **Expanded Media audio format options** — Include `mp3`, `aac`, `wav`, `alac`, `flac` alongside `m4a`/`opus` in `crates/ytdl-app/src/prefs_view.rs`.
- [x] **Output template helpers** — Quick-insert tag chips (`%(title)s`, `%(uploader)s`, etc.), preset template buttons, and per-field Reset buttons.
- [ ] **Output template syntax highlighting** — Highlight template tags in the filename template fields (`../ytDownloader/html/index.html`, `../ytDownloader/src/preferences.js`).
- [x] **Structured Netscape cookie blocks & proxy fields** — Multi-block cookie editor (`+ Add Cookie Block`), `chromium`/`safari` browser options, structured proxy type/host/port/auth inputs, and "Learn more" links (`crates/ytdl-app/src/prefs_view.rs`).
- [x] **Dependencies tab parity** — `yt-dlp` release channel picker (`nightly`/`stable`/`master` in `crates/ytdl-core/src/binaries.rs`), `ffprobe` version badge, JS Runtime (`Node.js`) card, and external links (`yt-dlp/yt-dlp`, `ffmpeg.org`).
- [x] **Startup `yt-dlp` error fallback UI** — Retry / Browse / Use System / Download from GitHub / Quit actions if automatic startup `yt-dlp` download fails (`../ytDownloader/html/index.html`, `crates/ytdl-app/src/main.rs`).
- [x] **Persist active Video/Audio tab (`defaultWindow`)** — Remember the last-selected Video vs Audio tab in `crates/ytdl-app/src/home.rs` (`../ytDownloader/src/index.js`).
