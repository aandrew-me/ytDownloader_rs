# Remaining Porting Checklist (`../ytDownloader` → `ytdownloader_rust`)

Tracks features present in the reference Electron app (`../ytDownloader`) that are not yet ported or are deferred in `ytdownloader_rust`.

## UI Polish
- [x] **App-specific sidebar** — Replace the generic `gpui-kit` sidebar with a focused app component for the header, eight navigation items, collapse toggle, and theme footer; expose the collapse width and animation duration.

## OS & Desktop Shell Integrations
- [x] **System tray (`closeToTray`)** — Tray icon/menu (Open, Paste video link, Download playlist, Quit) and hide-to-tray on window close (`../ytDownloader/main.js`, `crates/ytdownloader-app/src/main.rs`).
- [x] **Global hotkey (`globalHotkeyEnabled` / `globalHotkeyAccelerator`)** — Global shortcut registration and shortcut recorder UI to focus window and paste clipboard URL (`../ytDownloader/main.js`, `../ytDownloader/src/preferences.js`, `crates/ytdownloader-app/src/main.rs`, `crates/ytdownloader-app/src/hotkey.rs`).
- [x] **Second-instance window-focus IPC** — Focus or restore the existing window on relaunch, including reopening from the tray on Wayland (`crates/ytdownloader-app/src/instance_activation.rs`, `crates/ytdownloader-app/src/main.rs`).
- [x] **In-app app auto-updater (`autoUpdate`, `updateChannel`)** — Startup and manual checks, Stable/Beta selection, signed downloads and restart and install for NSIS and AppImage, and a manual-update popup on macOS.
- [x] **Taskbar progress bar** — Mirror active downloads on the Windows taskbar, macOS Dock, and Unity-compatible Linux launchers (`crates/ytdownloader-app/src/taskbar_progress.rs`).
- [x] **Initial OS locale auto-detection** — Detect system locale on first run instead of defaulting directly to `"en"` (`crates/ytdownloader-core/src/config.rs`).
- [x] **Playlist completion notifications** — Notify when batch or selective playlist downloads finish; clicking the notification opens the download folder (`crates/ytdownloader-app/src/playlist_view.rs`, `crates/ytdownloader-app/src/notifications.rs`).

## Preferences & View Parity
- [x] **Localize Preferences view** — Wire `crates/ytdownloader-app/src/prefs_view.rs` labels/descriptions to `st.translations` instead of hardcoded English strings.
- [x] **UI Zoom (`zoomLevel`)** — 75%–200% interface scaling preference (`../ytDownloader/html/index.html`, `../ytDownloader/src/preferences.js`).
- [x] **RTL layout support (`rightToLeft`)** — Right-to-left layout mirroring for locales like `ar-SA` and `fa-IR`.
- [x] **Auto-scroll downloads (`autoScrollDownloads`)** — Smoothly reveal download cards on Home and in Batch and Selective Playlist, with a shared Preferences switch and a toggle in each Playlist mode. Compressor follows newly started jobs independently.
- [x] **Expanded Media audio format options** — Include `mp3`, `aac`, `wav`, `alac`, `flac` alongside `m4a`/`opus` in `crates/ytdownloader-app/src/prefs_view.rs`.
- [x] **Output template helpers** — Quick-insert tag chips (`%(title)s`, `%(uploader)s`, etc.), preset template buttons, and per-field Reset buttons.
- [ ] **Output template syntax highlighting** — Highlight template tags in the filename template fields (`../ytDownloader/html/index.html`, `../ytDownloader/src/preferences.js`).
- [x] **Structured Netscape cookie blocks & proxy fields** — Multi-block cookie editor (`+ Add Cookie Block`), `chromium`/`safari` browser options, structured proxy type/host/port/auth inputs, and "Learn more" links (`crates/ytdownloader-app/src/prefs_view.rs`).
- [x] **Dependencies tab parity** — `yt-dlp` release channel picker (`nightly`/`stable`/`master` in `crates/ytdownloader-core/src/binaries.rs`), `ffprobe` version badge, JS Runtime (`Node.js`) card, and external links (`yt-dlp/yt-dlp`, `ffmpeg.org`).
- [x] **Startup `yt-dlp` error fallback UI** — Retry / Browse / Use System / Download from GitHub / Quit actions if automatic startup `yt-dlp` download fails (`../ytDownloader/html/index.html`, `crates/ytdownloader-app/src/main.rs`).
- [x] **Persist active Video/Audio tab (`defaultWindow`)** — Remember the last-selected Video vs Audio tab in `crates/ytdownloader-app/src/home.rs` (`../ytDownloader/src/index.js`).
