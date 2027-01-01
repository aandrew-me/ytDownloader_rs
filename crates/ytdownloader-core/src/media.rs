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

#[derive(Default, Clone)]
pub struct Observations {
    pub sizes: std::collections::HashMap<String, u64>,
    pub headers: std::collections::HashMap<String, RequestHeaders>,
    pub manifests: std::collections::HashMap<String, String>,
}

#[derive(Clone)]
pub struct RequestHeaders {
    pub referer: String,
    pub origin: String,
    pub agent: String,
}

pub type CookieLookup = Arc<dyn Fn(&Url) -> Option<String> + Send + Sync>;

pub struct BrowserMedia {
    observations: Arc<Observations>,
    cookies: OnceLock<CookieLookup>,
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
    duration_ms: u64,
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
    pub fn set_observations(&mut self, observations: Arc<Observations>) {
        self.observations = observations;
    }

    pub fn set_cookies(&self, lookup: CookieLookup) {
        let _ = self.cookies.set(lookup);
    }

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

    pub fn kind(&self) -> &str {
        &self.kind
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
            observations: Default::default(),
            cookies: OnceLock::new(),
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

    pub fn children(&self) -> impl Iterator<Item = &str> {
        self.catalog
            .get()
            .into_iter()
            .flat_map(|catalog| &catalog.tracks)
            .flat_map(|track| {
                let (playlist, parts) = match &track.source {
                    Source::Playlist(url) => (Some(url.as_str()), &[][..]),
                    Source::Parts(parts) => (None, parts.as_slice()),
                    Source::File => (None, &[][..]),
                };
                playlist
                    .into_iter()
                    .chain(parts.iter().map(|p| p.url.as_str()))
            })
    }

    pub fn audio_choices(&self, quality: usize) -> Vec<(usize, String)> {
        let Some(catalog) = self.catalog.get() else {
            return vec![];
        };
        let Some(selected) = catalog.tracks.get(quality) else {
            return vec![];
        };
        if selected.format.has_audio() {
            return vec![];
        }
        catalog
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, track)| track.format.is_audio_only() && track.group == selected.group)
            .map(|(i, track)| {
                let label = track
                    .format
                    .format_note
                    .as_deref()
                    .filter(|s| {
                        !s.is_empty()
                            && s.len() <= 60
                            && !s.contains(['/', '?'])
                            && !s.chars().any(char::is_control)
                    })
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Audio {}", i + 1));
                (i, label)
            })
            .collect()
    }

    pub fn preferred_audio(
        &self,
        quality: usize,
        manual: Option<usize>,
        observed: &[String],
    ) -> Option<usize> {
        let choices = self.audio_choices(quality);
        let tracks = &self.catalog.get()?.tracks;
        manual.filter(|id|choices.iter().any(|(i,_)|i==id)).or_else(||observed.iter().rev().find_map(|url|choices.iter().find(|(i,_)|matches!(&tracks[*i].source,Source::Playlist(link) if link.as_str()==url)).map(|c|c.0))).or_else(||choices.first().map(|c|c.0))
    }

    pub fn known_bytes(&self) -> Option<u64> {
        self.observations.sizes.get(self.url.as_str()).copied()
    }

    pub fn estimated_bytes(&self, quality: usize, duration: f64) -> Option<u64> {
        let rate = self.catalog.get()?.tracks.get(quality)?.format.tbr?;
        let size = duration * rate * 125.;
        (size.is_finite() && size > 0.).then_some(size as u64)
    }

    pub fn inspect(&self, proxy: &ProxyPolicy) -> Result<MediaOptions> {
        self.inspect_with_cancel(proxy, &CancelHandle::new(), |_| {})
    }

    pub fn inspect_with_cancel(
        &self,
        proxy: &ProxyPolicy,
        cancel: &CancelHandle,
        waiting: impl FnMut(u64),
    ) -> Result<MediaOptions> {
        let mut catalog = Catalog::default();
        let ext = self.kind.to_ascii_lowercase();
        match ext.as_str() {
            "hls" | "dash" => {
                let (base, text) = self.manifest(&self.url, proxy, cancel, waiting)?;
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
