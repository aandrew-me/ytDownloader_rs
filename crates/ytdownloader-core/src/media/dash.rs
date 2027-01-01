use super::*;
use dash_mpd_core::{BaseURL, Representation, SegmentTemplate};

fn resolve(base: &Url, urls: &[BaseURL]) -> Result<Url> {
    match urls.first() {
        Some(u) => join(base, u.base.trim()),
        None => Ok(base.clone()),
    }
}

fn part(base: &Url, link: Option<&str>, range: Option<&str>) -> Result<Part> {
    let url = join(base, link.unwrap_or(""))?;
    let range = if let Some(raw) = range {
        let (a, b) = raw.split_once('-').ok_or(INVALID)?;
        let start = a.parse::<u64>().map_err(|_| INVALID)?;
        let end = b.parse::<u64>().map_err(|_| INVALID)?;
        if end < start || end == u64::MAX {
            return Err(INVALID);
        }
        Some((start, end))
    } else {
        None
    };
    Ok(Part {
        url,
        range,
        duration_ms: 0,
    })
}

pub(super) fn parse(base: &Url, text: &str) -> Result<Catalog> {
    if text.contains("<!DOCTYPE") || text.contains("ContentProtection") {
        return Err(PROTECTED);
    }
    let mpd = dash_mpd_core::parse(text).map_err(|_| INVALID)?;
    if mpd.mpdtype.as_deref() == Some("dynamic") {
        return Err(LIVE);
    }
    let [period] = mpd.periods.as_slice() else {
        return Err(INVALID);
    };
    let root = resolve(&resolve(base, &mpd.base_url)?, &period.BaseURL)?;
    let duration = period
        .duration
        .or(mpd.mediaPresentationDuration)
        .map(|d| d.as_secs_f64());
    let mut catalog = Catalog {
        duration,
        ..Default::default()
    };
    let mut budget = MAX_PARTS;
    for set in &period.adaptations {
        let parent = resolve(&root, &set.BaseURL)?;
        for rep in &set.representations {
            let kind = rep
                .contentType
                .as_ref()
                .or(set.contentType.as_ref())
                .or(rep.mimeType.as_ref())
                .or(set.mimeType.as_ref())
                .map(String::as_str)
                .unwrap_or("");
            let audio = kind.starts_with("audio");
            if !audio && !kind.starts_with("video") && rep.height.is_none() {
                continue;
            }
            let url = resolve(&parent, &rep.BaseURL)?;
            let parts = if let Some(list) = rep
                .SegmentList
                .as_ref()
                .or(set.SegmentList.as_ref())
                .or(period.SegmentList.as_ref())
            {
                if list.segment_urls.is_empty() || list.segment_urls.len() > budget {
                    return Err(INVALID);
                }
                let mut parts = vec![];
                if let Some(init) = &list.Initialization {
                    parts.push(part(
                        &url,
                        init.sourceURL.as_deref(),
                        init.range.as_deref(),
                    )?);
                }
                for item in &list.segment_urls {
                    parts.push(part(
                        &url,
                        item.media.as_deref(),
                        item.mediaRange.as_deref(),
                    )?);
                }
                parts
            } else if let Some(t) = [
                rep.SegmentTemplate.as_ref(),
                set.SegmentTemplate.as_ref(),
                period.SegmentTemplate.as_ref(),
            ]
            .into_iter()
            .flatten()
            .cloned()
            .reduce(inherit_template)
            {
                expand(&url, &t, rep, duration, budget)?
            } else if !rep.BaseURL.is_empty() {
                vec![Part {
                    url,
                    range: None,
                    duration_ms: 0,
                }]
            } else {
                return Err(INVALID);
            };
            budget = budget.checked_sub(parts.len()).ok_or(INVALID)?;
            let ext = if rep
                .mimeType
                .as_ref()
                .or(set.mimeType.as_ref())
                .is_some_and(|s| s.ends_with("webm"))
            {
                "webm"
            } else if audio {
                "m4a"
            } else {
                "mp4"
            };
            let mut f = format(ext, audio);
            f.tbr = rep.bandwidth.map(|b| b as f64 / 1000.);
            let codec = rep.codecs.clone().or_else(|| set.codecs.clone());
            if audio {
                f.acodec = codec;
                f.abr = f.tbr;
                f.format_note = set.lang.clone().or(f.format_note);
            } else {
                f.vcodec = codec;
                f.acodec = Some("none".into());
                f.width = rep.width.or(set.width).and_then(|v| v.try_into().ok());
                f.height = rep.height.or(set.height).and_then(|v| v.try_into().ok());
            }
            catalog.add(f, Source::Parts(parts), None)?;
        }
    }
    Ok(catalog)
}

// Nearest definition wins independently for each field used by expand.
fn inherit_template(mut child: SegmentTemplate, parent: SegmentTemplate) -> SegmentTemplate {
    child.media = child.media.or(parent.media);
    child.initialization = child.initialization.or(parent.initialization);
    child.startNumber = child.startNumber.or(parent.startNumber);
    child.timescale = child.timescale.or(parent.timescale);
    child.duration = child.duration.or(parent.duration);
    child.presentationTimeOffset = child
        .presentationTimeOffset
        .or(parent.presentationTimeOffset);
    child.SegmentTimeline = child.SegmentTimeline.or(parent.SegmentTimeline);
    child
}

fn expand(
    base: &Url,
    t: &SegmentTemplate,
    rep: &Representation,
    duration: Option<f64>,
    budget: usize,
) -> Result<Vec<Part>> {
    let mut parts = vec![];
    let mut number = t.startNumber.unwrap_or(1);
    let mut time = 0u64;
    let media = t.media.as_deref().ok_or(INVALID)?;
    let scale = t.timescale.unwrap_or(1);
    if scale == 0 {
        return Err(INVALID);
    }
    let end = duration.map(|s| (s * scale as f64).ceil() as u64);
    if let Some(init) = &t.initialization {
        parts.push(template_part(base, init, rep, number, time)?);
    }
    let init_count = parts.len();
    let mut append = |start: u64, step: u64, count: u64| -> Result<u64> {
        if step == 0 || count > budget.saturating_sub(parts.len()) as u64 {
            return Err(INVALID);
        }
        let mut pos = start;
        for _ in 0..count {
            parts.push(template_part(base, media, rep, number, pos)?);
            pos = pos.checked_add(step).ok_or(INVALID)?;
            number = number.checked_add(1).ok_or(INVALID)?;
        }
        Ok(pos)
    };
    if let Some(timeline) = &t.SegmentTimeline {
        for (i, s) in timeline.segments.iter().enumerate() {
            time = s.t.unwrap_or(time);
            if s.d == 0 {
                return Err(INVALID);
            }
            let count = match s.r.unwrap_or(0) {
                -1 => timeline
                    .segments
                    .get(i + 1)
                    .and_then(|next| next.t)
                    .or_else(|| end?.checked_add(t.presentationTimeOffset.unwrap_or(0)))
                    .ok_or(INVALID)?
                    .checked_sub(time)
                    .ok_or(INVALID)?
                    .div_ceil(s.d),
                n if n >= 0 => n as u64 + 1,
                _ => return Err(INVALID),
            };
            time = append(time, s.d, count)?;
        }
    } else {
        let d = t.duration.ok_or(INVALID)? as u64;
        if d == 0 {
            return Err(INVALID);
        }
        append(0, d, end.ok_or(INVALID)?.div_ceil(d))?;
    }
    if parts.len() == init_count {
        return Err(INVALID);
    }
    Ok(parts)
}

fn template_part(
    base: &Url,
    template: &str,
    rep: &Representation,
    number: u64,
    time: u64,
) -> Result<Part> {
    let mut path = String::new();
    for (i, token) in template.split('$').enumerate() {
        if i % 2 == 0 {
            path.push_str(token);
        } else if token.is_empty() {
            path.push('$');
        } else if token == "RepresentationID" {
            path.push_str(rep.id.as_deref().ok_or(INVALID)?);
        } else {
            let (key, width) = match token.split_once("%0") {
                Some((key, pad)) => (
                    key,
                    pad.strip_suffix('d')
                        .ok_or(INVALID)?
                        .parse::<usize>()
                        .map_err(|_| INVALID)?,
                ),
                None => (token, 0),
            };
            if width > 20 {
                return Err(INVALID);
            }
            let value = match key {
                "Number" => number,
                "Time" => time,
                "Bandwidth" => rep.bandwidth.ok_or(INVALID)?,
                _ => return Err(INVALID),
            };
            path.push_str(&format!("{value:0width$}"));
        }
        if path.len() > 4096 {
            return Err(INVALID);
        }
    }
    part(base, Some(&path), None)
}
