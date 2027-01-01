//! Discover direct media and streams without initiating any requests.

use serde_json::Value;
use std::sync::Arc;
use url::Url;
use ytdownloader_core::media::{BrowserMedia, MediaJob};

pub(crate) struct Selection {
    pub url: String,
    pub title: String,
    pub duration: f64,
    pub tag: String,
    pub job: MediaJob,
}

const MAX_SOURCES: usize = 24;
const MAX_URL_BYTES: usize = 4096;
const MAX_RESULT_BYTES: usize = 128 * 1024;

pub(crate) const SNAPSHOT_JS: &str = include_str!("browser_view/snapshot.js");

/// Deliberately no `Debug`: raw candidate URLs should not go to diagnostics.
#[derive(Clone)]
pub(crate) struct MediaCandidate {
    pub(crate) url: String,
    pub(crate) label: String,
    pub kind: String,
    pub title: String,
    pub duration: f64,
    pub media: Arc<BrowserMedia>,
    pub qualities: Vec<(usize, String)>,
    pub selected: usize,
    pub audio: Option<usize>,
    pub poster: Option<String>,
    pub hidden: bool,
    pub error: Option<String>,
    pub lost: bool,
    pub frame: u32,
    pub follow_id: Option<u32>,
    pub player: Option<(u32, u32)>,
}

impl MediaCandidate {
    pub fn audio_selection(&self, rows: &[Self]) -> Option<usize> {
        let quality = self.qualities.get(self.selected)?.0;
        let observed: Vec<_> = rows
            .iter()
            .filter(|r| r.kind == "HLS")
            .map(|r| r.url.clone())
            .collect();
        self.media.preferred_audio(quality, self.audio, &observed)
    }
}

pub(crate) fn http_url(raw: &str) -> Option<Url> {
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

fn media_kind(path: &str, mime: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".m3u8")
        || matches!(
            mime,
            "application/vnd.apple.mpegurl"
                | "application/x-mpegurl"
                | "application/mpegurl"
                | "audio/mpegurl"
                | "audio/x-mpegurl"
        )
    {
        return Some("HLS");
    }
    if lower.ends_with(".mpd") || mime == "application/dash+xml" {
        return Some("DASH");
    }
    file_kind(path).or(match mime {
        "video/mp4" => Some("MP4"),
        "video/webm" => Some("WEBM"),
        "video/quicktime" => Some("MOV"),
        "video/x-matroska" => Some("MKV"),
        "video/x-msvideo" => Some("AVI"),
        _ => None,
    })
}

pub(crate) fn allowed(page: &Url, url: &Url) -> bool {
    if url.fragment().is_some() || (page.scheme() == "https" && url.scheme() != "https") {
        return false;
    }
    if page.origin() == url.origin() {
        return true;
    }
    let Some(host) = url.domain() else {
        return false;
    };
    let host = host.trim_end_matches('.');
    host.contains('.') && !host.ends_with(".local") && !host.ends_with(".localhost")
}

/// Revalidate page-controlled data and bind the snapshot to the committed URL.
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
    let agent = data["agent"]
        .as_str()
        .filter(|s| {
            s.len() <= 512 && s.is_ascii() && !s.chars().any(char::is_control) && !s.is_empty()
        })
        .unwrap_or("Mozilla/5.0");
    let title = data["title"]
        .as_str()
        .unwrap_or_default()
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(140)
        .collect::<String>();
    let title = if title.is_empty() || title.contains("://") {
        page.host_str().unwrap_or("Video").to_owned()
    } else {
        title
    };
    let origins: Vec<_> = data["origins"]
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
        .filter_map(|v| http_url(v.as_str()?))
        .filter(|u| allowed(&page, u))
        .map(|u| u.origin())
        .collect();
    let make = |url: &Url, kind: &str, label: String, duration: f64, player| MediaCandidate {
        url: url.to_string(),
        kind: kind.into(),
        title: title.clone(),
        label,
        duration,
        lost: false,
        frame: 0,
        follow_id: None,
        player,
        media: Arc::new(BrowserMedia::new(
            url.clone(),
            page.origin(),
            kind.into(),
            agent.into(),
            origins.clone(),
        )),
        qualities: vec![],
        selected: 0,
        audio: None,
        poster: None,
        hidden: false,
        error: None,
    };
    for (i, source) in sources.iter().take(MAX_SOURCES).enumerate() {
        let Some(url) = source.as_str().and_then(http_url) else {
            continue;
        };
        if !allowed(&page, &url) {
            continue;
        }
        // Don't hand off URL-encoded credentials or path parameters masquerading
        // as a file, or browser-specific temporary links. Allow percent-encoded
        // spaces and Unicode filenames, not escaped ASCII delimiters/controls.
        if !plain_file_path(url.path()) {
            continue;
        }
        let mime = data
            .get("types")
            .and_then(|v| v.get(i))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(format) = media_kind(url.path(), mime) else {
            continue;
        };
        if candidates.iter().any(|c| c.url == url.as_str()) {
            continue;
        }
        let info = media_info(data.get("details").and_then(|v| v.get(i)));
        let label = format!("{}{info}", url.host_str().unwrap_or_default());
        let duration = data["details"]
            .get(i)
            .and_then(|d| d.get(2))
            .and_then(Value::as_f64)
            .unwrap_or(0.);
        let mut candidate = make(&url, format, label, duration, None);
        candidate.poster = data["details"][i][4]
            .as_str()
            .and_then(http_url)
            .filter(|u| {
                u.origin() == page.origin() && u.query().is_none() && u.fragment().is_none()
            })
            .map(String::from);
        if format == "HLS" {
            candidate.follow_id = data["details"][i][3]
                .as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .filter(|id| *id != 0);
        }
        candidates.push(candidate);
    }
    for entry in data["players"].as_array().into_iter().flatten().take(8) {
        let number = |i: usize| {
            entry
                .get(i)
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
        };
        let (
            Some(frame @ 0..=19),
            Some(id @ 1..),
            Some(height @ 1..=32768),
            Some(duration @ 1..=604800),
        ) = (number(0), number(1), number(3), number(4))
        else {
            continue;
        };
        let label = format!(
            "{} · {}:{:02}:{:02} · {height}p",
            page.host_str().unwrap_or_default(),
            duration / 3600,
            duration / 60 % 60,
            duration % 60
        );
        let mut player = make(&page, "MSE", label, duration as f64, Some((frame, id)));
        player.lost = entry.get(5).and_then(Value::as_bool).unwrap_or_default();
        candidates.push(player);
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
        assert_eq!(entries[0].label, "example.test");
        assert_eq!(entries[1].url, "https://example.test/%D0%BC.webm");
        assert_eq!(entries[2].kind, "OPUS");
    }

    #[test]
    fn rejects_credentials_unsafe_targets_and_segments() {
        let result = scan(json!([
            "https://127.0.0.1/video.mp4",
            "https://localhost/video.mp4",
            "file:///tmp/one.mp4",
            "blob:https://example.test/track",
            "https://example.test/x.mp4#secret",
            "https://someone:password@example.test/x.mp4",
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
    fn signed_cdn_files_and_streams_keep_query_only_in_target() {
        let data = json!({"page":PAGE,"sources":[
            "https://cdn.example.test/v.mp4?token=private",
            "https://cdn.example.test/master.M3U8?token=private",
            "https://example.test/movie.mpd",
            "https://cdn.example.test/play?id=private"
        ], "types":["","","","application/vnd.apple.mpegurl"]});
        let found = parse_snapshot(PAGE, &data.to_string());
        assert_eq!(found.len(), 4);
        for (item, kind) in found.iter().zip(["MP4", "HLS", "DASH", "HLS"]) {
            assert_eq!(item.kind, kind);
            assert!(!item.label.contains("private"));
        }
        assert!(found[1].url.ends_with("?token=private"));
    }

    #[test]
    fn labels_use_only_numeric_player_metadata() {
        let data = json!({"page":PAGE,"sources":["https://example.test/a.mp4","https://example.test/b.mp3"],
            "details":[[1280,720,94],["spoof","title",99999999999_u64]]});
        let found = parse_snapshot(PAGE, &data.to_string());
        assert_eq!(found[0].label, "example.test · 1280×720 · 1:34");
        assert_eq!(found[1].label, "example.test");
    }

    #[test]
    fn webview_scripts_collect_players_and_network_manifests() {
        // Run the actual injected scripts with synthetic browser APIs, offline.
        let script = format!(
            r#"
            global.window = global;
            global.location = {{href: "{PAGE}"}};
            const video = {{
                currentSrc: "https://cdn.example.test/movie.mp4?sig=private",
                videoWidth: 1280, videoHeight: 720, duration: 64,
                getAttribute: () => null, children: []
            }};
            global.document = {{
                defaultView: window, baseURI: location.href,
                getElementsByTagName: tag => tag === "video" ? [video] : []
            }};
            global.PerformanceObserver = class {{
                constructor(callback) {{ global.observe = callback; }}
                observe() {{}}
            }};
            global.fetch = async url => ({{url, ok: true,
                headers: {{get: () => "application/dash+xml; charset=utf-8"}}
            }});
            global.XMLHttpRequest = class {{
                addEventListener(_, callback) {{ this.callback = callback; }}
                send() {{ this.status = 200; this.callback(); }}
                getResponseHeader() {{ return "application/vnd.apple.mpegurl"; }}
            }};
            {}
            observe({{ getEntries: () => [
                {{name: video.currentSrc}},
                {{name: "https://cdn.example.test/master.m3u8?sig=private"}},
                {{name: "https://cdn.example.test/segment-1.mp4"}},
                {{name: "https://cdn.example.test/chunk.m4s", contentType: "video/mp4"}}
            ] }});
            const request = new XMLHttpRequest();
            request.responseURL = "https://cdn.example.test/play";
            request.send();
            fetch("https://cdn.example.test/dash").then(() => {{
                const snapshot = {};
                console.log(JSON.stringify(snapshot));
            }});
            "#,
            include_str!("browser_view/observe.js"),
            SNAPSHOT_JS
        );
        let output = match std::process::Command::new("node")
            .args(["-e", &script])
            .output()
        {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            result => result.unwrap(),
        };
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let found = parse_snapshot(PAGE, &String::from_utf8_lossy(&output.stdout));
        assert_eq!(found.len(), 4);
        assert!(
            found[0]
                .label
                .starts_with("cdn.example.test · 1280×720 · 1:04")
        );
        assert!(found[1].kind.starts_with("HLS"));
        assert!(found[2].kind.starts_with("HLS"));
        assert!(found[3].kind.starts_with("DASH"));
    }

    #[test]
    fn playback_drains_original_tracks_and_restores_the_player() {
        let script = [
            r#"const assert = require("node:assert/strict");
            global.window = global;
            global.addEventListener = () => {};
            global.document = {addEventListener(){}, querySelectorAll(){return [video]}};
            global.SourceBuffer = class {
                addEventListener(name,fn){this[name]=fn;}
                appendBuffer(){}
                get buffered(){return {length:1,start:()=>0,end:()=>10}}
            };
            global.MediaSource = class {
                sourceBuffers = [];
                addSourceBuffer(){const b=new SourceBuffer();this.sourceBuffers.push(b);return b;}
            };
            URL.createObjectURL = () => "blob:test";"#,
            include_str!("browser_view/playback.js"),
            r#"const source = new MediaSource();
            const video = {currentSrc: URL.createObjectURL(source), videoHeight:720, videoWidth:1280,
                duration:10, muted:false, playbackRate:1, paused:false, play:async()=>{}};
            source.addSourceBuffer("video/mp4").appendBuffer(new Uint8Array(280000).fill(42));
            source.addSourceBuffer("audio/mp4").appendBuffer(new Uint8Array([1,2,3]));
            source.sourceBuffers.forEach(b=>b.update());
            assert.deepEqual(__ytdPlayback("list"),[[1,1280,720,10,false]]);
            assert.equal(__ytdPlayback("start",1).audio,true);
            assert.equal(video.muted,true);
            assert.equal(video.playbackRate,20);
            let size=0;
            for(let i=0;i<2;i++) size+=Buffer.from(__ytdPlayback("take",1).data,"base64").length;
            assert.equal(size,280000);
            assert.equal(__ytdPlayback("take",1).data,"AQID");
            assert.equal(__ytdPlayback("take",1).done,true);
            __ytdPlayback("stop",1);
            assert.equal(video.muted,false);
            assert.equal(video.playbackRate,1);
            // The player resumed at five seconds. Rewind and emit the earlier
            // fragments before those already buffered at the resume point.
            const resumed=new MediaSource();
            video.currentSrc=URL.createObjectURL(resumed);
            video.currentTime=5;
            const track=resumed.addSourceBuffer("video/mp4");
            let from=5;
            Object.defineProperty(track,"buffered",{get:()=>({length:1,start:()=>from,end:()=>10})});
            track.appendBuffer(new Uint8Array([2]));
            track.update();
            assert.equal(__ytdPlayback("list")[0][0],2);
            __ytdPlayback("start",2);
            assert.equal(video.currentTime,0);
            from=0;
            track.appendBuffer(new Uint8Array([1]));
            track.update();
            assert.equal(__ytdPlayback("take",2).data,"AQ==");
            assert.equal(__ytdPlayback("take",2).data,"Ag==");
            assert.equal(__ytdPlayback("take",2).done,true);
            __ytdPlayback("stop",2);
            const first = {...video, localName:"video", currentSrc:"https://cdn.test/a.m3u8",
                paused:true, pause(){}, muted:false, playbackRate:1};
            const second = {...first, paused:false, currentSrc:"https://cdn.test/b.m3u8"};
            document.querySelectorAll = () => [first,second];
            const handle = __ytdHandle(first);
            let rate = 1;
            Object.defineProperty(first, "playbackRate", { get:()=>rate, set:v=>{if(v>16)throw Error();rate=Math.min(v,8);} });
            assert.deepEqual(__ytdPlayback("follow",handle,10),{rate:8});
            assert.equal(first.muted,true);
            assert.equal(second.muted,false);
            assert.equal(__ytdPlayback("follow",handle,11),null);
            __ytdPlayback("restore",handle,11);
            assert.equal(first.muted,true);
            __ytdPlayback("restore",handle,10);
            assert.equal(first.muted,false);
            first.currentSrc = second.currentSrc;
            assert.equal(__ytdPlayback("follow",handle,12),null);"#,
        ].join("\n");
        let result = std::process::Command::new("node")
            .args(["-e", &script])
            .output();
        if let Err(e) = &result
            && e.kind() == std::io::ErrorKind::NotFound
        {
            return;
        }
        let output = result.unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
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
