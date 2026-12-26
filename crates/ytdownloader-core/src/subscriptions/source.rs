//! Source normalization and portable entry IDs shared with the Electron app.
use percent_encoding::percent_decode_str;
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::LazyLock;
use url::Url;

use super::Entry;

pub(super) const UNSUPPORTED: &str = "subscriptionUnsupportedSource";

fn youtube(host: &str) -> bool {
    matches!(
        host.trim_end_matches('.'),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com"
    )
}

pub(super) fn item_url(raw: &str) -> Option<Url> {
    let raw = raw.trim();
    let (scheme, _) = raw.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.username().is_empty() && url.password().is_none() && url.has_host()).then_some(url)
}

fn simple_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

pub(super) fn valid_id(id: &str) -> bool {
    (id.len() == 11 && simple_id(id))
        || id.strip_prefix("source-").is_some_and(|s| {
            s.len() == 32
                && s.bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        })
}

pub fn normalize_source(raw: &str) -> Result<String, String> {
    let mut input = raw.trim().to_owned();
    if input.is_empty() {
        return Err("urlRequired".into());
    }
    if youtube(
        &input
            .split('/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase(),
    ) {
        input = format!("https://{input}");
    }
    let authority = input
        .split_once("://")
        .and_then(|(_, tail)| tail.split(['/', '?', '#', '\\']).next())
        .ok_or(UNSUPPORTED)?;
    if authority.is_empty() || authority.contains(['@', ':']) {
        return Err(UNSUPPORTED.into());
    }
    let url = item_url(&input).ok_or(UNSUPPORTED)?;
    let host = url.host_str().ok_or(UNSUPPORTED)?;
    if !youtube(host) && host != "youtu.be" {
        return Ok(url.into());
    }
    if let Some((_, list)) = url.query_pairs().find(|(k, _)| k == "list") {
        if !simple_id(&list) {
            return Err(UNSUPPORTED.into());
        }
        return Ok(format!("https://www.youtube.com/playlist?list={list}"));
    }
    if host == "youtu.be" {
        return Err(UNSUPPORTED.into());
    }
    let parts = url
        .path()
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| percent_decode_str(s).decode_utf8().map_err(|_| UNSUPPORTED))
        .collect::<Result<Vec<_>, _>>()?;
    let mut segments = parts.iter().map(|s| s.as_ref());
    let first = segments.next().ok_or(UNSUPPORTED)?;
    let channel = if let Some(handle) = first.strip_prefix('@') {
        static HANDLE: LazyLock<Result<Regex, regex::Error>> =
            LazyLock::new(|| Regex::new(r"^[\p{L}\p{M}\p{N}._-]+$"));
        if !HANDLE.as_ref().is_ok_and(|re| re.is_match(handle)) {
            return Err(UNSUPPORTED.into());
        }
        first.to_string()
    } else if matches!(first, "user" | "c" | "channel") {
        let name = segments.next().ok_or(UNSUPPORTED)?;
        if !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        {
            return Err(UNSUPPORTED.into());
        }
        format!("{first}/{name}")
    } else {
        return Err(UNSUPPORTED.into());
    };
    let tab = match segments.next() {
        None | Some("featured") => String::new(),
        Some(tab @ ("videos" | "shorts" | "streams")) => format!("/{tab}"),
        _ => return Err(UNSUPPORTED.into()),
    };
    if segments.next().is_some() {
        return Err(UNSUPPORTED.into());
    }
    let mut canonical = Url::parse("https://www.youtube.com").map_err(|_| UNSUPPORTED)?;
    canonical.set_path(&format!("/{channel}{tab}"));
    Ok(canonical.into())
}

pub(super) fn listing_url(source: &str) -> Result<(String, bool), String> {
    let mut url = item_url(source).ok_or(UNSUPPORTED)?;
    let yt = youtube(url.host_str().unwrap_or_default());
    if yt && url.path() != "/playlist" {
        let path = url.path();
        let bare = if path.starts_with("/@") { 1 } else { 2 };
        if path.matches('/').count() == bare {
            url.set_path(&format!("{path}/videos"))
        }
    }
    Ok((url.into(), yt))
}

pub(super) fn youtube_id(raw: &str) -> Option<String> {
    let url = if raw.contains("://") {
        item_url(raw)?
    } else {
        item_url(&format!("https://{raw}"))?
    };
    let host = url.host_str()?;
    let mut path = url.path_segments()?.filter(|s| !s.is_empty());
    let first = path.next()?;
    let id = if host == "youtu.be" {
        first.to_owned()
    } else if youtube(host) || matches!(host, "youtube-nocookie.com" | "www.youtube-nocookie.com") {
        match first {
            "watch" => url.query_pairs().find(|(k, _)| k == "v")?.1.into_owned(),
            "shorts" | "embed" | "live" | "v" => path.next()?.to_owned(),
            _ => return None,
        }
    } else {
        return None;
    };
    simple_id(&id).then_some(id)
}

fn watch(id: &str) -> String {
    format!("https://www.youtube.com/watch?v={id}")
}

pub(super) fn backup_url(source: &str, entry: &Entry) -> Option<String> {
    if !valid_id(&entry.id) {
        return None;
    }
    if entry.id.len() == 11 {
        if youtube(item_url(source)?.host_str()?) {
            return Some(watch(&entry.id));
        }
        if youtube_id(&entry.url).as_ref() != Some(&entry.id) {
            return None;
        }
    }
    Some(item_url(&entry.url)?.into())
}

pub(super) struct Listing {
    pub complete: bool,
    pub title: String,
    pub entries: Vec<Entry>,
}

pub(super) fn parse_listing(bytes: &[u8], yt: bool) -> Result<Listing, String> {
    let data: Value = serde_json::from_slice(bytes).map_err(|_| "checkFailed")?;
    let mut stack: Vec<_> = data["entries"]
        .as_array()
        .ok_or(UNSUPPORTED)?
        .iter()
        .rev()
        .collect();
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let mut unresolved = false;
    let mut skipped = false;
    while let Some(item) = stack.pop() {
        if item.is_null() {
            skipped = true;
            continue;
        }
        if let Some(children) = item["entries"].as_array() {
            stack.extend(children.iter().rev());
            continue;
        }
        if matches!(
            item["live_status"].as_str(),
            Some("is_live" | "is_upcoming")
        ) || matches!(
            item["availability"].as_str(),
            Some("private" | "needs_auth" | "premium_only" | "subscriber_only")
        ) {
            skipped = true;
            continue;
        }
        let raw = match &item["id"] {
            Value::String(s) => s.trim().to_owned(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        };
        if raw.is_empty() || matches!(item["_type"].as_str(), Some("playlist" | "multi_video")) {
            unresolved = true;
            continue;
        }
        let url = ["webpage_url", "url"]
            .iter()
            .find_map(|k| item[k].as_str().and_then(item_url));
        let (id, url) = if raw.len() == 11
            && simple_id(&raw)
            && (item["ie_key"] == "Youtube"
                || (yt && item["ie_key"].as_str().is_none_or(str::is_empty) && url.is_none())
                || url.as_ref().and_then(Url::host_str).is_some_and(youtube))
        {
            (raw.clone(), watch(&raw))
        } else if let Some(url) = url {
            let key = serde_json::to_vec(&[url.host_str().unwrap_or_default(), &raw])
                .map_err(|_| UNSUPPORTED)?;
            let digest = crate::updater::hex_digest(Sha256::digest(key));
            (format!("source-{}", &digest[..32]), url.into())
        } else {
            unresolved = true;
            continue;
        };
        if seen.insert(id.clone()) {
            let title = item["title"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(&raw)
                .to_owned();
            entries.push(Entry {
                id,
                title,
                url,
                unverified: false,
                selected: false,
            });
        }
    }
    if entries.is_empty() && unresolved {
        return Err(UNSUPPORTED.into());
    }
    Ok(Listing {
        complete: !unresolved && !skipped,
        title: data["title"].as_str().unwrap_or_default().to_owned(),
        entries,
    })
}
