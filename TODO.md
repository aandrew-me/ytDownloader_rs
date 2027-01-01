# Browser media parity

Track the 21 remaining gaps between the Rust app and the Electron app for detected files, HLS, DASH and **Save as it plays**. Keep Wry, the Rust download engine and local FFmpeg processing. Only **Download this page** uses yt-dlp in the browser workflow.

An unchecked item may already have partial support. Check it off once the behavior is verified on Windows, Linux and macOS, with any platform limitations documented.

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
