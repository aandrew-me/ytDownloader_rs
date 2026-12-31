//! On-demand discovery of ordinary, same-origin files named by media elements.
//!
//! This deliberately does not observe arbitrary network traffic, run a privileged
//! JS bridge, follow URLs, or inspect encrypted playback. A scan only produces
//! choices; nothing is fetched until the user picks a choice in the native UI.

use serde_json::Value;
use url::Url;

const MAX_SOURCES: usize = 24;
const MAX_URL_BYTES: usize = 4096;
const MAX_RESULT_BYTES: usize = 128 * 1024;

/// The return value is JSON-serialized by Wry's `evaluate_script_with_callback`.
/// No scripts or selectors from the page are evaluated in the native process.
/// Limit both document traversal and result size; don't cross frame boundaries.
pub(crate) const SNAPSHOT_JS: &str = r#"(() => {
    const page = location.href;
    if (page.length > 4096) return null;
    const sources = [];
    const details = [];
    const seen = new Set();
    const add = (raw, player) => {
        if (!raw || raw.length > 4096 || sources.length >= 24) return;
        try {
            const u = new URL(raw, document.baseURI);
            if (u.origin !== location.origin || !/^https?:$/.test(u.protocol) ||
                u.username || u.password || u.search || u.hash ||
                !/\.(?:mp4|m4v|webm|mov|mkv|avi|mp3|m4a|aac|ogg|ogv|oga|opus|flac|wav)$/i.test(u.pathname) ||
                seen.has(u.href) || u.href.length > 4096) return;
            seen.add(u.href); sources.push(u.href);
            // Metadata only describes currentSrc, not every <source> offered by a player.
            details.push(player ? [
                Math.trunc(player.videoWidth || 0), Math.trunc(player.videoHeight || 0),
                Number.isFinite(player.duration) ? Math.trunc(player.duration) : 0
            ] : null);
        } catch (_) { /* An empty or malformed source is not actionable. */ }
    };
    for (const tag of ['video', 'audio']) {
        const players = document.getElementsByTagName(tag);
        for (let i = 0; i < Math.min(players.length, 32) && sources.length < 24; i++) {
            const player = players[i];
            if (player.mediaKeys || player.webkitKeys || player.srcObject ||
                /^(?:blob:|data:)/i.test(player.currentSrc)) continue;
            add(player.currentSrc, player);
            add(player.getAttribute('src'));
            const children = player.children;
            for (let j = 0; j < Math.min(children.length, 32); j++) {
                if (children[j].localName === 'source') add(children[j].getAttribute('src'));
            }
        }
    }
    return { page, sources, details };
})()"#;

/// Deliberately no `Debug`: raw candidate URLs should not go to diagnostics.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct MediaCandidate {
    pub(crate) url: String,
    pub(crate) label: String,
}

fn http_url(raw: &str) -> Option<Url> {
    // Reject rather than let WHATWG parsing repair malformed or confusing input.
    if raw.is_empty()
        || raw.len() > MAX_URL_BYTES
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let (scheme, rest) = raw.split_once("://")?;
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.host().is_some() && url.username().is_empty() && url.password().is_none()).then_some(url)
}

fn file_kind(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('/').next()?.rsplit_once('.')?.1;
    [
        "MP4", "M4V", "WEBM", "MOV", "MKV", "AVI", "MP3", "M4A", "AAC", "OGG", "OGV", "OGA",
        "OPUS", "FLAC", "WAV",
    ]
    .into_iter()
    .find(|f| ext.eq_ignore_ascii_case(f))
}

/// All page-controlled data is checked again by Rust. Bind both the scan to
/// the page it came from and every candidate to that origin. The owning view
/// additionally invalidates pending callbacks on navigation or disposal.
pub(crate) fn parse_snapshot(page_url: &str, result: &str) -> Vec<MediaCandidate> {
    if result.len() > MAX_RESULT_BYTES {
        return vec![];
    }
    let Some(page) = http_url(page_url) else {
        return vec![];
    };
    let Ok(data) = serde_json::from_str::<Value>(result) else {
        return vec![];
    };
    if data
        .get("page")
        .and_then(Value::as_str)
        .and_then(http_url)
        .as_ref()
        != Some(&page)
    {
        return vec![];
    }
    let Some(sources) = data.get("sources").and_then(Value::as_array) else {
        return vec![];
    };
    let mut candidates: Vec<MediaCandidate> = Vec::new();
    for (i, source) in sources.iter().take(MAX_SOURCES).enumerate() {
        let Some(url) = source.as_str().and_then(http_url) else {
            continue;
        };
        if url.origin() != page.origin() || url.query().is_some() || url.fragment().is_some() {
            continue;
        }
        // Don't hand off URL-encoded credentials or path parameters masquerading
        // as a file, or browser-specific temporary links. Allow percent-encoded
        // spaces and Unicode filenames, not escaped ASCII delimiters/controls.
        if !plain_file_path(url.path()) {
            continue;
        }
        let Some(format) = file_kind(url.path()) else {
            continue;
        };
        if candidates.iter().any(|c| c.url == url.as_str()) {
            continue;
        }
        let info = media_info(data.get("details").and_then(|v| v.get(i)));
        let label = format!(
            "{format}{info} · {} · #{}",
            url.host_str().unwrap_or_default(),
            candidates.len() + 1
        );
        candidates.push(MediaCandidate {
            url: url.to_string(),
            label,
        });
    }
    candidates
}

/// Only numeric metadata from a loaded media player is used in the native UI.
fn media_info(details: Option<&Value>) -> String {
    let get = |i: usize| details.and_then(|v| v.get(i)).and_then(Value::as_u64);
    let mut label = String::new();
    if let (Some(w @ 1..=32768), Some(h @ 1..=32768)) = (get(0), get(1)) {
        label.push_str(&format!(" · {w}×{h}"));
    }
    if let Some(s @ 1..=604800) = get(2) {
        label.push_str(&format!(" · {}:{:02}", s / 60, s % 60));
    }
    label
}

fn plain_file_path(path: &str) -> bool {
    let mut bytes = path.bytes();
    while let Some(c) = bytes.next() {
        if c == b'%' {
            let (Some(a), Some(b)) = (bytes.next(), bytes.next()) else {
                return false;
            };
            let (Some(hi), Some(lo)) = ((a as char).to_digit(16), (b as char).to_digit(16)) else {
                return false;
            };
            let decoded = (hi << 4) + lo;
            if decoded != 32 && decoded < 128 {
                return false;
            }
        } else if !(c.is_ascii_alphanumeric() || b"/-_.~".contains(&c)) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PAGE: &str = "https://example.test/watch?v=id";
    fn scan(entries: Value) -> Vec<MediaCandidate> {
        parse_snapshot(PAGE, &json!({"page": PAGE, "sources":entries}).to_string())
    }

    #[test]
    fn accepts_canonical_same_origin_media_and_deduplicates() {
        let entries = scan(json!([
            "https://example.test/a%20b.MP4",
            "https://EXAMPLE.test:443/a%20b.MP4",
            "https://example.test/%D0%BC.webm",
            "https://example.test/clip.opus"
        ]));
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].label, "MP4 · example.test · #1");
        assert_eq!(entries[1].url, "https://example.test/%D0%BC.webm");
        assert_eq!(entries[2].label, "OPUS · example.test · #3");
    }

    #[test]
    fn rejects_secrets_unrelated_origins_and_streams() {
        let result = scan(json!([
            "file:///tmp/one.mp4",
            "blob:https://example.test/track",
            "https://example.test/x.mp4?token=private",
            "https://example.test/x.mp4#secret",
            "https://example.test/x.mpd",
            "https://example.test/x.m3u8",
            "https://someone:password@example.test/x.mp4",
            "https://other.example.test/a.mp4",
            "https://example.test:444/a.mp4",
            "http://example.test/a.mp4",
            "https://example.test/;token=private/a.mp4",
            "https://example.test/a%3Ftoken%3Dprivate.mp4",
            "https://example.test/a%252Ftoken.mp4",
            "https://example.test/\nmedia.mp4",
            "https://example.test/segment.m4s",
            "https://example.test/video.mp4/not-a-file",
            null,
            {},
            "   https://example.test/file.mp4"
        ]));
        assert!(result.is_empty());
    }

    #[test]
    fn labels_use_only_numeric_player_metadata() {
        let data = json!({"page":PAGE,"sources":["https://example.test/a.mp4","https://example.test/b.mp3"],
            "details":[[1280,720,94],["spoof","title",99999999999_u64]]});
        let found = parse_snapshot(PAGE, &data.to_string());
        assert_eq!(found[0].label, "MP4 · 1280×720 · 1:34 · example.test · #1");
        assert_eq!(found[1].label, "MP3 · example.test · #2");
    }

    #[test]
    fn snapshot_is_bound_to_exact_page_and_limited() {
        let objects: Vec<String> = (0..100)
            .map(|i| format!("https://example.test/{i}.mp4"))
            .collect();
        let raw = json!({"page": PAGE, "sources":objects}).to_string();
        assert_eq!(parse_snapshot(PAGE, &raw).len(), MAX_SOURCES);
        assert!(parse_snapshot("https://example.test/watch?v=other", &raw).is_empty());
        assert!(parse_snapshot(PAGE, &"x".repeat(MAX_RESULT_BYTES + 1)).is_empty());
        for bad in ["null", "{}", "[]", "invalid", "{\"sources\":\"file\"}"] {
            assert!(parse_snapshot(PAGE, bad).is_empty());
        }
    }
}
