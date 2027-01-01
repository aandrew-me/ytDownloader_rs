# Browser media parity

Track 21 parity checks between the Rust app and the Electron app for detected files, HLS, DASH and **Save as it plays**. Keep Wry, the Rust download engine and local FFmpeg processing. Only **Download this page** uses yt-dlp in the browser workflow.

An unchecked item may already have partial support. Check it off once the behavior is verified on Windows, Linux and macOS, with any platform limitations documented.

## Implementation and verification status

The Rust implementation now covers parts of all four sections. The boxes below stay open until the three platform checks pass.

| Area | Covered by Windows tests | Remaining checks and limits |
| --- | --- | --- |
| Browser | WebView2 discovers an extensionless HLS response in nested cross-origin frames and reads its body. Cookie tests cover host, scheme, port and path changes. | Run WebKitGTK and WKWebView with real players. Only cookies eligible for the loaded HTTPS page are considered, with a second scope check on every request. CDN sign-ins and cookies scoped only to a media path may be unavailable. |
| Recovery | Fixtures exercise a cached playlist, a 403 with a refreshed segment signature, bounded Retry-After, cancellation and writes without duplication. | Refresh is limited to one new HLS media playlist per track. Expired master links and DASH refresh remain open. Check the fallback picker after page extraction and format errors. |
| Picker | Tests cover master playlist membership, default and observed audio, manual override, bitrate estimates and downloading the selected audio. | Verify toolbar counts after navigation, estimates when no duration is reported, and poster fallback. Posters are restricted to same-origin URLs without a query or fragment. |
| Playback | Injected script tests cover rate fallback, restoration and resumed MSE. FFmpeg fixtures exercise partial HLS output and separate audio and video byte ranges. | Exercise Stop and save during MSE playback, cancellation during a seek, and browser and Downloads progress together on each platform. |
| Output | Local fixtures exercise direct file preservation, HLS, DASH, VP8 WebM, template fields, collisions and rejection of invalid input. | FFprobe is required for detected media. Check truncated but decodable files, uncommon codecs and localized failure details. Some progress and error text still uses English. |

WebView2 can retain up to 16 playlist responses of 512 KiB each per document. The shared script can reuse smaller readable same-origin fetch and XHR playlists from the top page. WebKitGTK observes resource completion and available request headers. WKWebView relies on frame scripts. Worker traffic, native player requests and original headers can be invisible to those scripts.

## 1. Browser integration and download reliability

- [ ] **Native network detection.** Keep the existing WebView2 response listener, add WebKitGTK resource observation and improve WKWebView frame detection. Test extensionless manifests, nested players, redirects and navigation between pages.
- [ ] **Browser session cookies.** Honor the site's sign-in setting for detected media. Use matching private-session cookies only when enabled. Recheck scope on redirects and keep cookies out of files, history and logs.
- [ ] **Original request headers.** Preserve the player's observed Referer, Origin and User-Agent per request, including embedded players. Prevent headers from leaking across unrelated origins.
- [ ] **Original playlist responses.** Reuse bounded copies of playlists already received by the player when permitted. Test a single-use HLS URL that rejects a second request. Clear cached data on navigation.
- [ ] **Expired signed URLs.** Refresh a failed playlist once per track. Verify the replacement describes the same media before resuming at the failed segment.
- [ ] **Rate-limit recovery.** Honor Retry-After with a bounded, cancellable cooldown. Show the remaining wait and avoid duplicate writes on retry.
- [ ] **Automatic fallback.** Offer **Detected media** after eligible page extraction or format errors, including a forbidden response during playback. Let the user choose the source before downloading.

## 2. Save as it plays

- [ ] **Adaptive speed.** Replace fixed 3× playback with the main app's sequence of 20×, 16×, 12×, 8×, 4×, 2× and 1×. Verify the accepted rate and restore player settings on completion, failure and cancellation.
- [ ] **Earliest missing segment.** Use observed URLs and byte ranges to find the first gap across HLS audio and video. Seek back only as far as necessary. Preserve existing MSE rewind recovery.
- [ ] **Synchronized tracks.** Advance the audio or video track with the least playable time first. Commit only complete segments and verify synchronization.
- [ ] **Stop and save.** Allow the user to keep a playable partial recording once enough data is available. Trim separate tracks to their shared duration. Keep Cancel as a distinct action that discards temporary data.
- [ ] **Browser progress.** Show the accepted playback rate, percentage, saved position, total duration or segment count, and waiting status in the browser. Keep the Downloads view in sync.

## 3. Detected media picker

- [ ] **Duplicate filtering.** Hide child playlists, audio renditions and segments already represented by a master playlist. Keep standalone files and update the toolbar count.
- [ ] **Audio track selector.** List available languages or track names for the chosen quality. Pass the selected track through to the download worker.
- [ ] **Automatic audio selection.** Prefer the last audio rendition requested by the player, then the manifest default. Preserve a valid manual selection when quality changes.
- [ ] **Estimated size.** Show the known file size or an estimate from duration and bitrate. Mark estimates clearly and omit unavailable values.
- [ ] **Thumbnail previews.** Use an available poster or thumbnail and fall back to the existing media type badge.

## 4. Output and diagnostics

- [ ] **FFprobe validation.** Check local inputs and completed files for expected tracks and duration. Reject incomplete output before publishing it.
- [ ] **Container selection.** Choose MP4, WebM or MKV using the actual codecs and container. Preserve compatible direct files and avoid unnecessary transcoding.
- [ ] **Filename templates.** Apply the configured naming template to detected media using available title, host, resolution and extension fields. Preserve filename sanitization and collision handling.
- [ ] **Failure details.** Show localized errors with the media type, quality, HTTP status, failed playlist or segment position and retry guidance. Redact signed URLs and credentials.

## Platform notes

| Platform | Implementation and checks |
| --- | --- |
| Windows | Extend WebView2 frame and response hooks. Handle unavailable response bodies and rerun the hidden WebView2 test. |
| Linux | Use WebKitGTK resource signals and response data where available. Verify frame reporting and playback with the installed codecs. |
| macOS | Use WKWebView cookie APIs and frame scripts. Standard HTTPS traffic cannot be intercepted through a custom URL scheme handler. Document requests the app cannot observe. |

## Verification

Use local fixtures for direct video, HLS with separate audio and byte ranges, DASH, and resumed MSE playback. Include cross-origin frames, rejected requests, expiring links, rate limits, cancellation and navigation. Verify output with FFprobe. Keep protected media and live manifests outside this checklist.

Run the workspace checks from the repository root.

```sh
cargo test --workspace
cargo clippy --workspace -- -D warnings
cargo build -p ytdownloader-app
```

Run the native browser test separately on Windows with WebView2 installed.

```sh
cargo test -p ytdownloader-app webview2_cross_origin_media -- --ignored
```

The PR workflow also runs the native picker with a disposable profile on all three platforms. The loopback fixture exposes a video only inside a nested frame and rejects a second request for the extensionless HLS playlist. Both download choices must become available without invoking yt-dlp.

```sh
cargo build --locked -p ytdownloader-app --features gpui-kit/driver
# Windows
python scripts/smoke_browser.py --media target/debug/ytdownloader-rs.exe
# Linux
xvfb-run -a /usr/bin/python3 scripts/smoke_browser.py --media target/debug/ytdownloader-rs
# macOS
python3 scripts/smoke_browser.py --media target/debug/ytdownloader-rs
```

CI requires Node.js, FFprobe and FFmpeg with libx264, AAC, libvpx and libopus. The playback tests simulate an unresponsive player during cancellation and an early stop during a split video append. The native picker check does not exercise live playback or verify the saved file on its own.
