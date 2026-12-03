# AGENTS.md — ytDownloader Rust (`ytdownloader_rust`)

Pure-Rust desktop port of `../ytDownloader` using `gpui-kit` (`gpui-pre` + `gpui-component` + `gpui-base`) while keeping `yt-dlp` and `ffmpeg`/`ffprobe` as external subprocesses.

## Workspace & Hard Rules
- **Cross-platform parity**: This app targets Windows, macOS, and Linux. Every feature implemented must support all three platforms (never leave macOS/Linux as silent no-op stubs without explicit `cfg`-gated cross-platform equivalents).
- **Reference repo isolation**: `../ytDownloader` is read-only reference — **never modify it**.
- **Crate split**:
  - `crates/ytdl-core`: pure parsing, format selection (`formats.rs`), playlist/search (`playlist.rs`), compressor (`compressor.rs`), `yt-dlp` orchestration (`ytdlp.rs`), binary discovery (`binaries.rs`), config/proxy (`config.rs`), history (`history.rs`), logs (`logs.rs`), i18n (`i18n.rs`, 23 embedded locales), JS↔Rust parity tests (`tests/js_parity.rs`). Never `unwrap()`, `expect()`, or `panic!` on user input, file I/O, or subprocess output.
  - `crates/ytdl-app`: GPUI desktop shell & views (`main.rs`, `home.rs`, `search_view.rs`, `playlist_view.rs`, `compressor_view.rs`, `history_view.rs`, `prefs_view.rs`, `logs_view.rs`, `about_view.rs`, `themes.rs`), plus embedded assets (`assets.rs`), proxied thumbnail HTTP client (`http_img.rs`), eased scrolling (`smooth_scroll.rs`), system tray (`tray.rs`), and shared state (`app_state.rs`).
- **On-disk compatibility**: Keep `ytdownloader.json`, `download_history.json` (800-item cap), and `cookies.txt` schemas compatible with `../ytDownloader`, preserving unknown Electron fields (`#[serde(flatten)] extra`).
- **Windows subprocesses**: Spawn `yt-dlp`, `ffmpeg`, `ffprobe`, `curl`, and `reg` with `.creation_flags(0x0800_0000)` (`CREATE_NO_WINDOW`) and terminate process trees on cancel/exit (`taskkill /pid <pid> /T /F` in `ytdlp.rs`).

## Architecture & GPUI Gotchas
- **Remote thumbnails (`CurlHttpClient`)**: `gpui_kit::application()` defaults to `NullHttpClient`. `main.rs` wires `http_img::CurlHttpClient` via `.with_http_client(...)` using OS `curl` (`http://`/`https://` only, 10 MB cap). `AppState::load()` and `AppState::save()` call `http_img::set_proxy_policy(...)` so thumbnails obey `"system"`, `"custom"`, and `"none"` (`socks5://` is rewritten to `socks5h://` for remote DNS). Shared helpers `assets::is_http_url` and `assets::thumbnail_img` provide `images/thumb.png` loading/error fallbacks.
- **System proxy detection**: `AppConfig::effective_proxy()` resolves env vars (`HTTPS_PROXY`/`HTTP_PROXY`/`ALL_PROXY`) and Windows WinINET registry (`HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` via `reg query`). `AppState.resolved_proxy` caches this on `load()`/`save()` — **never call `effective_proxy()` inside `render()`**.
- **Explicit `null` in `yt-dlp -j` JSON**: `yt-dlp` emits `"chapters": null`, `"subtitles": null`, etc. `#[serde(default)]` alone fails on explicit `null`; keep using `formats::deserialize_null_default` and `deserialize_subtitle_map` on `VideoMetadata`, `MediaFormat`, and `playlist.rs` raw structs.
- **Smooth scroll & text wrapping**: Views use `.smooth_y_scrollbar()` (`smooth_scroll.rs`). Flex parents of wrapping text/headers (especially `main.rs` shell content + `logs_view.rs`) require `.min_w_0()` (and `.min_h_0().overflow_hidden()` on outer view containers) plus `.whitespace_normal()`, or wide children push header buttons off-screen.
- **Fonts & icons**: `assets::AppAssets` serves `crates/ytdl-app/assets/` (`Inter.ttf`, `Ubuntu-Regular.ttf`, `JetBrainsMono-Regular.ttf`, PNGs, inline `AppIcon` SVGs) and falls back to `gpui_kit::assets::AllAssets`.
- **`#[gpui_kit::test]` UI tests**: Configured via `[dev-dependencies] gpui-kit = { features = ["test-support"] }`. Plain `div().id(...)` elements are only queryable with `window.find` / `window.try_find` if `.test_support()` is attached; `ElementSnapshot` has no `.exists()` (use `window.try_find(...).is_some()`). Windows has no GPUI headless pixel renderer.

## Differential app updates

The release workflow publishes a signed manifest that includes the size and SHA-256 of each NSIS and AppImage block map. The updater uses the installed AppImage or a cached NSIS installer to download only missing byte ranges when the savings are sufficient. It falls back to the full signed package when needed.

NSIS keeps one installer copy beside the installed app (about 54 MB for current builds) and removes it on uninstall. Existing NSIS installations without this cache download one full update to create it.

## Deferred OS Extras (`shortcut:` Markers)
- System tray (`closeToTray`, Windows implemented in `tray.rs`; macOS/Linux parity pending) & global hotkey (`main.rs`)
- Second-instance window-focus IPC (`config.rs`, currently advisory lock file only)
- OS desktop completion notifications (playlist)

## Verification Commands (PowerShell)
```powershell
cargo test --workspace; if ($?) { cargo clippy --workspace -- -D warnings }; if ($?) { cargo build -p ytdl-app }
```
`ytdl-core/tests/js_parity.rs` (`js_utils_parity`) executes `../ytDownloader/src/utils.js` with `node` when both are present.
