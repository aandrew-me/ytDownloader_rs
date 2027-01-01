//! Browser media uses native HTTP and local files only. Neither inspection nor
//! transfer invokes an extractor or passes remote URLs to a subprocess.
mod dash;
mod hls;
#[cfg(test)]
mod tests;
mod transfer;
pub use transfer::{MediaJob, Playback};

use crate::config::ProxyPolicy;
use crate::formats::MediaFormat;
use crate::ytdlp::{CancelHandle, YtdlError};
use std::{
    collections::HashSet,
    sync::{Arc, OnceLock},
};
use url::{Origin, Url};

type Result<T> = std::result::Result<T, YtdlError>;
const MAX_PARTS: usize = 100_000;
const MAX_TRACKS: usize = 200;
const INVALID: YtdlError = YtdlError::Media("Unsupported or incomplete media manifest.");
const PROTECTED: YtdlError = YtdlError::Media("Encrypted or protected streams are not supported.");
const LIVE: YtdlError =
    YtdlError::Media("This stream is still live. Choose a completed recording.");

pub struct MediaOptions {
    pub duration: Option<f64>,
    pub formats: Vec<MediaFormat>,
}

pub struct BrowserMedia {
    url: Url,
    page: Origin,
    kind: String,
    agent: String,
    allowed: Vec<Origin>,
    observed_segments: Arc<HashSet<Url>>,
    catalog: OnceLock<Catalog>,
}

#[derive(Default)]
struct Catalog {
    tracks: Vec<Track>,
    duration: Option<f64>,
}

struct Track {
    format: MediaFormat,
    source: Source,
    group: Option<String>,
}

enum Source {
    File,
    Playlist(Url),
    Parts(Vec<Part>),
}

#[derive(PartialEq, Clone)]
struct Part {
    url: Url,
    // Inclusive HTTP byte positions.
    range: Option<(u64, u64)>,
}

fn join(base: &Url, link: &str) -> Result<Url> {
    let url = base.join(link).map_err(|_| INVALID)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.as_str().len() > 8192
    {
        return Err(INVALID);
    }
    Ok(url)
}

fn format(ext: &str, audio: bool) -> MediaFormat {
    MediaFormat {
        ext: ext.into(),
        vcodec: audio.then(|| "none".into()),
        format_note: audio.then(|| "Audio".into()),
        ..Default::default()
    }
}

impl Catalog {
    fn add(
        &mut self,
        mut format: MediaFormat,
        source: Source,
        group: Option<String>,
    ) -> Result<()> {
        if self.tracks.len() >= MAX_TRACKS {
            return Err(INVALID);
        }
        format.format_id = self.tracks.len().to_string();
        self.tracks.push(Track {
            format,
            source,
            group,
        });
        Ok(())
    }
}

impl BrowserMedia {
    pub fn set_observed_segments(&mut self, urls: Arc<HashSet<Url>>) {
        self.observed_segments = urls;
    }

    fn segment_hosts(&self, parts: &[Part]) -> HashSet<Origin> {
        parts
            .iter()
            .filter(|part| self.observed_segments.contains(&part.url))
            .map(|part| part.url.origin())
            .collect()
    }

    pub fn is_audio(&self) -> bool {
        matches!(
            self.kind.to_ascii_lowercase().as_str(),
            "mp3" | "m4a" | "aac" | "ogg" | "oga" | "opus" | "flac" | "wav"
        )
    }

    pub fn new(
        url: Url,
        page: Origin,
        kind: String,
        agent: String,
        mut allowed: Vec<Origin>,
    ) -> Self {
        allowed.push(url.origin());
        Self {
            url,
            page,
            kind,
            agent,
            allowed,
            observed_segments: Default::default(),
            catalog: OnceLock::new(),
        }
    }

    /// Prefer the last rendition actually requested by this player.
    pub fn playing_quality(&self, observed: &[String]) -> Option<usize> {
        let catalog = self.catalog.get()?;
        observed.iter().rev().find_map(|url| {
            catalog.tracks.iter().position(|track| {
                !track.format.is_audio_only()
                    && matches!(&track.source,Source::Playlist(link) if link.as_str()==url)
            })
        })
    }

    pub fn audio_label(&self, quality: usize) -> Option<&str> {
        let tracks = &self.catalog.get()?.tracks;
        let selected = tracks.get(quality)?;
        if selected.format.has_audio() {
            return None;
        }
        tracks
            .iter()
            .find(|a| a.format.is_audio_only() && a.group == selected.group)?
            .format
            .format_note
            .as_deref()
            .filter(|s| {
                s.len() <= 60 && !s.contains(['/', '?']) && !s.chars().any(char::is_control)
            })
    }

    pub fn inspect(&self, proxy: &ProxyPolicy) -> Result<MediaOptions> {
        let mut catalog = Catalog::default();
        let ext = self.kind.to_ascii_lowercase();
        match ext.as_str() {
            "hls" | "dash" => {
                let (base, text) = self.manifest(&self.url, proxy, &CancelHandle::new())?;
                catalog = if ext == "hls" {
                    hls::parse(&base, &text)?
                } else {
                    dash::parse(&base, &text)?
                };
            }
            _ => {
                if !matches!(
                    ext.as_str(),
                    "mp4"
                        | "m4v"
                        | "webm"
                        | "mov"
                        | "mkv"
                        | "avi"
                        | "mp3"
                        | "m4a"
                        | "aac"
                        | "ogg"
                        | "ogv"
                        | "oga"
                        | "opus"
                        | "flac"
                        | "wav"
                ) {
                    return Err(INVALID);
                }
                let audio = self.is_audio();
                catalog.add(format(&ext, audio), Source::File, None)?;
            }
        }
        if catalog.tracks.is_empty() {
            return Err(INVALID);
        }
        let catalog = self.catalog.get_or_init(|| catalog);
        Ok(MediaOptions {
            duration: catalog.duration,
            formats: catalog.tracks.iter().map(|t| t.format.clone()).collect(),
        })
    }
}
