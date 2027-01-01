use super::*;
use m3u8_rs::{AlternativeMediaType, ByteRange, Playlist};

pub(super) fn parse(base: &Url, text: &str) -> Result<Catalog> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with("#EXTM3U") {
        return Err(INVALID);
    }
    for line in text.lines() {
        match line.trim().split(':').next() {
            Some("#EXT-X-KEY") if line.trim() == "#EXT-X-KEY:METHOD=NONE" => continue,
            Some("#EXT-X-KEY" | "#EXT-X-SESSION-KEY") => return Err(PROTECTED),
            Some("#EXT-X-GAP" | "#EXT-X-DISCONTINUITY" | "#EXT-X-I-FRAMES-ONLY") => {
                return Err(INVALID);
            }
            _ => {}
        }
    }
    let mut catalog = Catalog::default();
    let playlist = m3u8_rs::parse_playlist_res(text.as_bytes()).map_err(|_| INVALID)?;
    match playlist {
        Playlist::MasterPlaylist(master) => {
            let mut audio: Vec<_> = master
                .alternatives
                .into_iter()
                .filter(|a| a.media_type == AlternativeMediaType::Audio && a.uri.is_some())
                .collect();
            audio.sort_by_key(|a| !a.default);
            for v in master.variants.into_iter().filter(|v| !v.is_i_frame) {
                let group = v.audio.filter(|g| audio.iter().any(|a| a.group_id == *g));
                let mut f = format("mp4", false);
                if let Some(r) = v.resolution {
                    f.width = r.width.try_into().ok();
                    f.height = r.height.try_into().ok();
                }
                f.tbr = Some(v.bandwidth as f64 / 1000.);
                f.vcodec = v
                    .codecs
                    .and_then(|s| s.split(',').next().map(str::to_owned));
                if group.is_some() {
                    f.acodec = Some("none".into());
                }
                catalog.add(f, Source::Playlist(join(base, &v.uri)?), group)?;
            }
            for a in audio {
                let mut f = format("m4a", true);
                f.format_note = Some(a.language.unwrap_or(a.name).chars().take(60).collect());
                catalog.add(
                    f,
                    Source::Playlist(join(base, &a.uri.ok_or(INVALID)?)?),
                    Some(a.group_id),
                )?;
            }
        }
        Playlist::MediaPlaylist(p) => {
            if !p.end_list {
                return Err(LIVE);
            }
            if p.segments.is_empty() || p.segments.len() > MAX_PARTS {
                return Err(INVALID);
            }
            let mut parts = Vec::new();
            let mut duration = 0.;
            for segment in p.segments {
                if segment
                    .key
                    .is_some_and(|key| key.method != m3u8_rs::KeyMethod::None)
                {
                    return Err(PROTECTED);
                }
                if segment.discontinuity || !segment.duration.is_finite() || segment.duration < 0. {
                    return Err(INVALID);
                }
                duration += f64::from(segment.duration);
                if let Some(map) = segment.map {
                    let init = part(base, &map.uri, map.byte_range, None)?;
                    if parts.is_empty() {
                        parts.push(init);
                    } else if parts.first() != Some(&init) {
                        return Err(INVALID);
                    }
                }
                let mut next = part(base, &segment.uri, segment.byte_range, parts.last())?;
                next.duration_ms = (f64::from(segment.duration) * 1000.).round() as u64;
                parts.push(next);
            }
            catalog.duration = Some(duration);
            catalog.add(format("mp4", false), Source::Parts(parts), None)?;
        }
    }
    Ok(catalog)
}

fn part(base: &Url, uri: &str, range: Option<ByteRange>, previous: Option<&Part>) -> Result<Part> {
    let url = join(base, uri)?;
    let range = if let Some(r) = range {
        let start = r
            .offset
            .or_else(|| previous.filter(|p| p.url == url)?.range?.1.checked_add(1))
            .ok_or(INVALID)?;
        Some((
            start,
            start
                .checked_add(r.length.checked_sub(1).ok_or(INVALID)?)
                .ok_or(INVALID)?,
        ))
    } else {
        None
    };
    Ok(Part {
        url,
        range,
        duration_ms: 0,
    })
}
