# GPUI Readability Refactors

Follow the [GPUI Code Readability rules](AGENTS.md#gpui-code-readability) for desktop views. Use named elements and focused render helpers so each view's main regions and their order are easy to scan. Reuse styling where it serves the same purpose, and preserve layout, appearance, and behavior.

## View checklist

- [x] [Home](crates/ytdownloader-app/src/home.rs) — Organize the page controls, media and advanced options, download cards, and details dialog. Use this refactor as the reference for the other views.
- [x] [Playlist](crates/ytdownloader-app/src/playlist_view.rs) — Make the header, mode controls, and active mode easy to find in `render()`. Flatten the nested batch and selective sections while preserving scroll reveal, list virtualization, and right-to-left layout.
- [x] [Compressor](crates/ytdownloader-app/src/compressor_view.rs) — Extract the file controls, compression settings, and job list as named regions. Keep preset cards and progress or error actions easy to locate.
- [x] [Preferences](crates/ytdownloader-app/src/prefs_view.rs) — Extract substantial sections by tab and keep the search and tab selection logic visible where the page is composed. Reuse the existing setting-row and section-card helpers.
- [x] [App shell](crates/ytdownloader-app/src/main.rs) — Clarify sidebar, active view, and startup or update overlay composition. Keep view activation, focus, and overlay order intact.
- [x] [Search](crates/ytdownloader-app/src/search_view.rs) — Name the query controls and results region. Reuse the existing result-card helper and preserve loading and empty states.
- [x] [History](crates/ytdownloader-app/src/history_view.rs) — Extract the header and its actions from the main render chain. Keep the existing stats and virtualized list helpers in place.
- [x] [Logs](crates/ytdownloader-app/src/logs_view.rs) — Make the header, actions, and scrolling log area easy to find. Keep straightforward elements inline.
- [ ] [About](crates/ytdownloader-app/src/about_view.rs) — Review the smaller view for deeply nested regions. Keep straightforward elements inline.

## Verification

For each completed view, run the relevant existing UI tests and check the interactions touched by the refactor. Use the [workspace verification commands](AGENTS.md#verification-commands-powershell) before marking the refactor complete.
