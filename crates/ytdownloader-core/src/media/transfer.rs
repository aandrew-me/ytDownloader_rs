use super::*;
use crate::{
    binaries::BinaryPaths,
    http, subprocess,
    ytdlp::{ProgressEvent, new_command, sanitize_filename_part},
};
use reqwest::{blocking::Response, header};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

const NETWORK_MESSAGE: &str = "Media transfer failed. Restart playback and scan again.";
const NETWORK: YtdlError = YtdlError::Media(NETWORK_MESSAGE);
const ACCESS_MESSAGE: &str =
    "The site refused the media request. Restart playback or use Save as it plays.";
const ACCESS: YtdlError = YtdlError::Media(ACCESS_MESSAGE);
const DISK: YtdlError = YtdlError::Media(
    "Could not write the media file. Check the download folder and available space.",
);
const MUX: YtdlError = YtdlError::Media("FFmpeg could not combine the downloaded media tracks.");

fn check(cancel: &CancelHandle) -> Result<()> {
    if cancel.is_cancelled() {
        Err(YtdlError::Cancelled)
    } else if cancel.is_paused() {
        Err(YtdlError::Paused)
    } else {
        Ok(())
    }
}

fn cooldown(seconds: u64) -> ProgressEvent {
    ProgressEvent {
        status: Some(format!("Waiting to retry · {seconds}s")),
        ..Default::default()
    }
}

fn retry_seconds(value: Option<&str>) -> u64 {
    value
        .and_then(|s| {
            s.trim().parse::<u64>().ok().or_else(|| {
                let time = jiff::Timestamp::strptime(
                    "%a, %d %b %Y %H:%M:%S %z",
                    s.replace("GMT", "+0000"),
                )
                .ok()?;
                Some((time.as_second() - jiff::Timestamp::now().as_second()).max(0) as u64)
            })
        })
        .unwrap_or(3)
        .min(60)
}

fn stable_query(
    url: &Url,
) -> impl Iterator<Item = (std::borrow::Cow<'_, str>, std::borrow::Cow<'_, str>)> {
    url.query_pairs().filter(|(key, _)| {
        !matches!(
            key.to_ascii_lowercase().as_str(),
            "signature"
                | "sig"
                | "expires"
                | "exp"
                | "token"
                | "policy"
                | "key-pair-id"
                | "x-amz-signature"
                | "x-amz-date"
                | "x-amz-expires"
        )
    })
}

fn same_track(prior: &[Part], next: &[Part]) -> bool {
    prior.len() == next.len()
        && prior.iter().zip(next).all(|(a, b)| {
            a.range == b.range
                && a.duration_ms == b.duration_ms
                && a.url.origin() == b.url.origin()
                && a.url.path() == b.url.path()
                && stable_query(&a.url).eq(stable_query(&b.url))
        })
}

impl BrowserMedia {
    fn request(
        &self,
        part: &Part,
        hosts: &HashSet<Origin>,
        proxy: &ProxyPolicy,
        cancel: &CancelHandle,
        mut waiting: impl FnMut(u64),
    ) -> Result<Response> {
        let mut retries = 0;
        let mut url = part.url.clone();
        for _ in 0..=5 {
            check(cancel)?;
            if (!self.allowed.contains(&url.origin()) && !hosts.contains(&url.origin()))
                || (self.url.scheme() == "https" && url.scheme() != "https")
            {
                return Err(YtdlError::Media(
                    "Start playback so the browser can verify the media host, then scan again.",
                ));
            }
            let origin = self.page.ascii_serialization();
            let mut request = http::pooled_get(url.as_str(), proxy, http::Redirects::None)
                .map_err(|_| NETWORK)?
                .header(header::ACCEPT_ENCODING, "identity");
            // Look up each redirect independently. Only native request observations
            // can supply full referrers, never values from frame IPC.
            if let Some(headers) = self.observations.headers.get(url.as_str()) {
                for (name, value) in [
                    (header::REFERER, &headers.referer),
                    (header::ORIGIN, &headers.origin),
                    (header::USER_AGENT, &headers.agent),
                ] {
                    if !value.is_empty() {
                        request = request.header(name, value);
                    }
                }
            } else {
                request = request.header(header::USER_AGENT, &self.agent);
                if url.origin() == part.url.origin() {
                    request = request.header(header::REFERER, format!("{origin}/"));
                    if url.origin() != self.page {
                        request = request.header(header::ORIGIN, &origin);
                    }
                }
            }
            if let Some(value) = self.cookies.get().and_then(|lookup| lookup(&url)) {
                let mut cookie = header::HeaderValue::from_str(&value).map_err(|_| ACCESS)?;
                cookie.set_sensitive(true);
                request = request.header(header::COOKIE, cookie);
            }
            if let Some((a, b)) = part.range {
                request = request.header(header::RANGE, format!("bytes={a}-{b}"));
            }
            let response = request.send().map_err(|_| NETWORK)?;
            match response.status().as_u16() {
                301 | 302 | 303 | 307 | 308 => {
                    let target = response
                        .headers()
                        .get(header::LOCATION)
                        .and_then(|h| h.to_str().ok())
                        .ok_or(NETWORK)?;
                    url = join(&url, target)?;
                }
                429 | 503 if retries < 2 => {
                    let seconds = retry_seconds(
                        response
                            .headers()
                            .get(header::RETRY_AFTER)
                            .and_then(|v| v.to_str().ok()),
                    );
                    drop(response);
                    retries += 1;
                    for second in (1..=seconds).rev() {
                        waiting(second);
                        for _ in 0..10 {
                            check(cancel)?;
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                }
                status @ 400..=599 => return Err(YtdlError::MediaHttp { status, part: 0 }),
                200 if part.range.is_none() => return Ok(response),
                206 if part.range.is_some() => {
                    let (a, b) = part.range.ok_or(INVALID)?;
                    let range = response
                        .headers()
                        .get(header::CONTENT_RANGE)
                        .and_then(|h| h.to_str().ok())
                        .ok_or(NETWORK)?;
                    if !range.starts_with(&format!("bytes {a}-{b}/")) {
                        return Err(NETWORK);
                    }
                    return Ok(response);
                }
                _ => return Err(NETWORK),
            }
        }
        Err(NETWORK)
    }

    pub(super) fn manifest(
        &self,
        url: &Url,
        proxy: &ProxyPolicy,
        cancel: &CancelHandle,
        waiting: impl FnMut(u64),
    ) -> Result<(Url, String)> {
        check(cancel)?;
        if self.allowed.contains(&url.origin())
            && let Some(text) = self.observations.manifests.get(url.as_str())
        {
            return Ok((url.clone(), text.clone()));
        }
        self.fresh_manifest(url, proxy, cancel, waiting)
    }

    fn fresh_manifest(
        &self,
        url: &Url,
        proxy: &ProxyPolicy,
        cancel: &CancelHandle,
        waiting: impl FnMut(u64),
    ) -> Result<(Url, String)> {
        let response = self.request(
            &Part {
                duration_ms: 0,
                url: url.clone(),
                range: None,
            },
            &HashSet::new(),
            proxy,
            cancel,
            waiting,
        )?;
        let url = response.url().clone();
        let data = http::read_limited(response, 4 * 1024 * 1024).map_err(|_| NETWORK)?;
        Ok((url, String::from_utf8(data).map_err(|_| INVALID)?))
    }

    fn parts(
        &self,
        track: &Track,
        proxy: &ProxyPolicy,
        cancel: &CancelHandle,
        waiting: impl FnMut(u64),
    ) -> Result<Vec<Part>> {
        match &track.source {
            Source::File => Ok(vec![Part {
                duration_ms: 0,
                url: self.url.clone(),
                range: None,
            }]),
            Source::Parts(parts) => Ok(parts.clone()),
            Source::Playlist(url) => {
                let (base, text) = self.manifest(url, proxy, cancel, waiting)?;
                match hls::parse(&base, &text)?.tracks.pop().map(|t| t.source) {
                    Some(Source::Parts(parts)) => Ok(parts),
                    _ => Err(INVALID),
                }
            }
        }
    }

    fn download_part(
        &self,
        part: &Part,
        hosts: &HashSet<Origin>,
        file: &mut File,
        proxy: &ProxyPolicy,
        cancel: &CancelHandle,
        mut report: impl FnMut(f32, Option<u64>),
    ) -> Result<()> {
        let start = file.stream_position().map_err(|_| DISK)?;
        for attempt in 0..3 {
            check(cancel)?;
            if attempt > 0 {
                file.set_len(start).map_err(|_| DISK)?;
                file.seek(SeekFrom::Start(start)).map_err(|_| DISK)?;
                std::thread::sleep(Duration::from_millis(250 * attempt));
            }
            let mut response =
                match self.request(part, hosts, proxy, cancel, |s| report(0., Some(s))) {
                    Err(YtdlError::Media(NETWORK_MESSAGE)) => continue,
                    other => other?,
                };
            if response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|s| s.starts_with("text/html") || s.starts_with("application/json"))
            {
                return Err(ACCESS);
            }
            let size = part
                .range
                .map(|(a, b)| b - a + 1)
                .or_else(|| response.content_length());
            let mut buf = vec![0; 128 * 1024];
            let mut written = 0u64;
            loop {
                check(cancel)?;
                match response.read(&mut buf) {
                    Ok(0) if written > 0 && size.is_none_or(|n| n == written) => return Ok(()),
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        written += n as u64;
                        if size.is_some_and(|s| written > s) {
                            return Err(NETWORK);
                        }
                        file.write_all(&buf[..n]).map_err(|_| DISK)?;
                        if let Some(total) = size {
                            report(written as f32 / total as f32, None);
                        }
                    }
                }
            }
        }
        Err(NETWORK)
    }
}

#[derive(Clone)]
pub struct MediaJob {
    pub media: Arc<BrowserMedia>,
    pub quality: usize,
    pub audio: Option<usize>,
    pub template: Option<String>,
    pub playback: Option<Arc<dyn Playback>>,
}

pub trait Playback: Send + Sync {
    /// HLS follows browser requests in playlist order, independently of MSE.
    fn follows_hls(&self) -> bool {
        false
    }
    fn begin(&self, _cancel: &CancelHandle) -> Result<()> {
        Err(INVALID)
    }
    fn wait_for(
        &self,
        _url: &Url,
        _range: Option<(u64, u64)>,
        _cancel: &CancelHandle,
    ) -> Result<()> {
        Err(INVALID)
    }
    fn finish(&self) {}
    fn stopping(&self) -> bool {
        false
    }
    fn set_position(&self, _ms: u64) {}
    fn rate(&self) -> u64 {
        1
    }
    fn progress(&self, _event: &ProgressEvent) {}

    fn save(
        &self,
        folder: &Path,
        cancel: &CancelHandle,
        report: &mut dyn FnMut(ProgressEvent),
    ) -> Result<Vec<PathBuf>>;
}

struct Restore<'a>(&'a dyn Playback);
impl Drop for Restore<'_> {
    fn drop(&mut self) {
        self.0.finish();
    }
}

impl MediaJob {
    pub fn run(
        &self,
        binaries: &BinaryPaths,
        proxy: &ProxyPolicy,
        dir: &Path,
        title: &str,
        cancel: &CancelHandle,
        mut report: impl FnMut(ProgressEvent),
    ) -> Result<PathBuf> {
        check(cancel)?;
        fs::create_dir_all(dir).map_err(|_| DISK)?;
        let temp = tempfile::Builder::new()
            .prefix(".yt-media-")
            .tempdir_in(dir)
            .map_err(|_| DISK)?;
        report(ProgressEvent {
            status: Some("Downloading…".into()),
            ..Default::default()
        });
        let mut report = |event: ProgressEvent| {
            if let Some(player) = &self.playback {
                player.progress(&event);
            }
            report(event);
        };
        let mut inputs = vec![];
        // MSE can carry WebM codecs such as VP8 which MP4 cannot mux.
        let mut ext = String::from("mkv");
        let mut expected_duration = None;
        let mut partial = false;
        let mut direct = false;
        if let Some(playback) = &self.playback
            && !playback.follows_hls()
        {
            inputs = playback.save(temp.path(), cancel, &mut report)?;
        } else {
            if self.media.catalog.get().is_none() {
                self.media
                    .inspect_with_cancel(proxy, cancel, |s| report(cooldown(s)))?;
            }
            let catalog = self.media.catalog.get().ok_or(INVALID)?;
            let selected = catalog.tracks.get(self.quality).ok_or(INVALID)?;
            expected_duration = catalog.duration;
            direct = matches!(selected.source, Source::File);
            ext.clone_from(&selected.format.ext);
            let mut sources = vec![&selected.source];
            let mut tracks = vec![
                self.media
                    .parts(selected, proxy, cancel, |s| report(cooldown(s)))?,
            ];
            if !selected.format.has_audio()
                && let Some(id) = self.media.preferred_audio(self.quality, self.audio, &[])
                && let Some(audio) = catalog.tracks.get(id)
            {
                sources.push(&audio.source);
                tracks.push(
                    self.media
                        .parts(audio, proxy, cancel, |s| report(cooldown(s)))?,
                );
                if ext == "webm" && audio.format.ext != "webm" {
                    ext = "mkv".into();
                }
            }
            if self.media.kind == "HLS" {
                expected_duration = tracks
                    .iter()
                    .map(|t| t.iter().map(|p| p.duration_ms as f64 / 1000.).sum::<f64>())
                    .reduce(f64::min);
            }
            let follow = self.playback.as_deref();
            if let Some(player) = follow {
                if self.media.kind != "HLS" {
                    return Err(INVALID);
                }
                player.begin(cancel)?;
            }
            let _restore = follow.map(Restore);
            let total = tracks.iter().map(Vec::len).sum::<usize>() as f32;
            let mut done = 0.;
            let mut files = Vec::new();
            for _ in &tracks {
                let path = temp.path().join(format!("track{}", inputs.len()));
                files.push(File::create(&path).map_err(|_| DISK)?);
                inputs.push(path);
            }
            // Consume both renditions as playback advances, before the
            // browser's bounded request history evicts early audio.
            let hosts: Vec<_> = tracks
                .iter()
                .map(|parts| self.media.segment_hosts(parts))
                .collect();
            let mut refreshed = vec![false; tracks.len()];
            let mut times = vec![0u64; tracks.len()];
            let timed = tracks.iter().all(|t| t.iter().any(|p| p.duration_ms > 0));
            let mut positions = vec![0usize; tracks.len()];
            while let Some(index) = (0..tracks.len())
                .filter(|&i| positions[i] < tracks[i].len())
                .min_by_key(|&i| {
                    if timed {
                        times[i]
                    } else {
                        (positions[i] as u64 * MAX_PARTS as u64) / tracks[i].len() as u64
                    }
                })
            {
                let part = &tracks[index][positions[index]];
                let can_stop = timed && times.iter().all(|&t| t > 0);
                if can_stop && follow.is_some_and(Playback::stopping) {
                    partial = true;
                    break;
                }
                if let Some(player) = follow {
                    player.set_position(times[index]);
                    report(ProgressEvent {
                        status: Some(format!(
                            "{}× · {}/{} · {}s · Waiting",
                            player.rate(),
                            done as usize,
                            total as usize,
                            times[index] / 1000
                        )),
                        percent: Some(99. * done / total),
                        ..Default::default()
                    });
                }
                if let Some(player) = follow {
                    player.wait_for(&part.url, part.range, cancel)?;
                    if can_stop && player.stopping() {
                        partial = true;
                        break;
                    }
                }
                let result = self.media.download_part(
                    part,
                    &hosts[index],
                    &mut files[index],
                    proxy,
                    cancel,
                    |fraction, wait| {
                        report(ProgressEvent {
                            status: Some(wait.map_or_else(
                                || format!("Downloading {}/{}", done as usize + 1, total as usize),
                                |s| format!("Waiting to retry · {s}s"),
                            )),
                            percent: Some(99. * (done + fraction) / total),
                            ..Default::default()
                        })
                    },
                );
                if matches!(
                    result,
                    Err(YtdlError::MediaHttp {
                        status: 401 | 403 | 410,
                        ..
                    })
                ) && !refreshed[index]
                    && self.media.kind == "HLS"
                {
                    refreshed[index] = true;
                    let url = match sources[index] {
                        Source::Playlist(url) => url,
                        _ => &self.media.url,
                    };
                    let (base, text) = self
                        .media
                        .fresh_manifest(url, proxy, cancel, |s| report(cooldown(s)))?;
                    let Some(Source::Parts(next)) =
                        hls::parse(&base, &text)?.tracks.pop().map(|t| t.source)
                    else {
                        return Err(INVALID);
                    };
                    if !same_track(&tracks[index], &next) {
                        return Err(INVALID);
                    }
                    tracks[index] = next;
                    continue;
                }
                result.map_err(|err| match err {
                    YtdlError::MediaHttp { status, .. } => YtdlError::MediaHttp {
                        status,
                        part: positions[index] + 1,
                    },
                    other => other,
                })?;
                times[index] = times[index].saturating_add(part.duration_ms);
                positions[index] += 1;
                done += 1.;
            }
        }
        check(cancel)?;
        let info = inputs
            .iter()
            .map(|path| probe(binaries, path, cancel))
            .collect::<Result<Vec<_>>>()?;
        let first = info.first().ok_or(INVALID)?;
        let audio = info.iter().find_map(|p| p.audio.as_deref());
        if (self.media.is_audio() && audio.is_none())
            || (!self.media.is_audio() && first.video.is_none())
            || (inputs.len() == 2 && info[1].audio.is_none())
        {
            return Err(INCOMPLETE);
        }
        if direct {
            if first.container.contains("matroska")
                && !matches!(ext.as_str(), "webm" | "mkv" | "opus")
            {
                ext = "mkv".into();
            }
            if first.container.contains("mov")
                && !matches!(ext.as_str(), "mp4" | "m4a" | "mov" | "m4v")
            {
                ext = "mp4".into();
            }
        } else {
            ext = match (first.video.as_deref(), audio) {
                (Some("vp8" | "vp9" | "av1"), None | Some("opus" | "vorbis")) => "webm",
                (
                    Some("h264" | "hevc" | "av1" | "mpeg4"),
                    None | Some("aac" | "mp3" | "alac" | "ac3" | "eac3"),
                ) => "mp4",
                _ => "mkv",
            }
            .into();
        }
        let output = if direct {
            inputs.pop().ok_or(INVALID)?
        } else {
            report(ProgressEvent {
                status: Some("Merging…".into()),
                ..Default::default()
            });
            let file = temp.path().join(format!("output.{ext}"));
            mux(
                binaries,
                &inputs,
                &file,
                cancel,
                partial || self.playback.as_ref().is_some_and(|p| p.stopping()),
            )?;
            let result = probe(binaries, &file, cancel)?;
            if result.video != first.video || (audio.is_some() && result.audio.is_none()) {
                return Err(INCOMPLETE);
            }
            let shared = info.iter().filter_map(|p| p.duration).reduce(f64::min);
            let expected = if partial {
                shared
            } else {
                expected_duration.or(shared)
            };
            if let Some(duration) = expected
                && duration > 0.
                && result
                    .duration
                    .is_none_or(|t| t + (duration * 0.02).clamp(0.25, 2.) < duration)
            {
                return Err(INCOMPLETE);
            }
            file
        };
        check(cancel)?;
        let resolution = first.height.map(|h| format!("{h}p")).unwrap_or_default();
        let host = self.media.url.host_str().unwrap_or_default();
        let template = self
            .template
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("%(title)s");
        let stem = template.strip_suffix(".%(ext)s").unwrap_or(template);
        let name = stem
            .replace("%(webpage_url_domain)s", host)
            .replace("%(host)s", host)
            .replace("%(resolution)s", &resolution)
            .replace("%(height)s", resolution.trim_end_matches('p'))
            .replace("%(ext)s", &ext)
            .replace("%(title)s", title);
        let title = sanitize_filename_part(&name);
        let title = title
            .trim_matches([' ', '.'])
            .chars()
            .take(120)
            .collect::<String>();
        let stem = if title.is_empty() { "Video" } else { &title };
        let mut output = tempfile::TempPath::try_from_path(output).map_err(|_| DISK)?;
        for i in 0..10000 {
            let suffix = if i == 0 {
                String::new()
            } else {
                format!(" ({i})")
            };
            let limit = 255usize.saturating_sub(suffix.len() + 1 + ext.len());
            let stem = stem[..stem.floor_char_boundary(limit)].trim_end_matches([' ', '.']);
            let path = dir.join(format!("{stem}{suffix}.{ext}"));
            match output.persist_noclobber(&path) {
                Ok(()) => return Ok(path),
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => output = e.path,
                Err(_) => return Err(DISK),
            }
        }
        Err(DISK)
    }
}

fn mux(
    binaries: &BinaryPaths,
    inputs: &[PathBuf],
    file: &Path,
    cancel: &CancelHandle,
    trim: bool,
) -> Result<()> {
    let ffmpeg = binaries
        .ffmpeg
        .as_deref()
        .ok_or(YtdlError::Media("Install FFmpeg to merge media tracks."))?;
    let mut cmd = new_command(ffmpeg);
    cmd.args(["-nostdin", "-v", "error", "-n"]);
    for input in inputs {
        cmd.args([
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "mov,matroska,webm,mpegts,aac,mp3,mpeg,ogg,flac",
            "-i",
        ])
        .arg(input);
    }
    if inputs.len() == 2 {
        cmd.args(["-map", "0:v:0", "-map", "1:a:0"]);
        if trim {
            cmd.arg("-shortest");
        }
    }
    cmd.args(["-c", "copy"]).arg(file).stdin(Stdio::null());
    let output = subprocess::capture(&mut cmd, cancel).map_err(|_| MUX)?;
    check(cancel)?;
    if !output.status.success() || !file.metadata().is_ok_and(|m| m.len() > 0) {
        return Err(MUX);
    }
    Ok(())
}

const INCOMPLETE: YtdlError = YtdlError::Media(
    "The media is incomplete or missing a required track. Restart playback and scan again.",
);

#[derive(Default)]
struct Probe {
    video: Option<String>,
    audio: Option<String>,
    height: Option<u64>,
    duration: Option<f64>,
    container: String,
}

fn probe(binaries: &BinaryPaths, path: &Path, cancel: &CancelHandle) -> Result<Probe> {
    check(cancel)?;
    let binary = binaries.ffprobe.as_deref().ok_or(YtdlError::Media(
        "Install FFprobe to verify downloaded media.",
    ))?;
    let mut cmd = new_command(binary);
    cmd.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "mov,matroska,webm,mpegts,aac,mp3,mpeg,ogg,flac,wav,avi",
        "-show_entries",
        "format=duration,format_name:stream=codec_type,codec_name,height",
        "-of",
        "json",
        "-i",
    ])
    .arg(path)
    .stdin(Stdio::null());
    let result = subprocess::capture(&mut cmd, cancel).map_err(|_| INCOMPLETE)?;
    check(cancel)?;
    if !result.status.success() {
        return Err(INCOMPLETE);
    }
    let json: serde_json::Value = serde_json::from_slice(&result.stdout).map_err(|_| INCOMPLETE)?;
    let mut info = Probe {
        container: json["format"]["format_name"]
            .as_str()
            .unwrap_or_default()
            .into(),
        duration: json["format"]["duration"]
            .as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|s| s.is_finite() && *s > 0.),
        ..Default::default()
    };
    for stream in json["streams"].as_array().ok_or(INCOMPLETE)? {
        let Some(codec) = stream["codec_name"].as_str() else {
            continue;
        };
        match stream["codec_type"].as_str() {
            Some("video") if info.video.is_none() => {
                info.video = Some(codec.into());
                info.height = stream["height"].as_u64();
            }
            Some("audio") if info.audio.is_none() => info.audio = Some(codec.into()),
            _ => {}
        }
    }
    Ok(info)
}

#[test]
fn retry_after_is_bounded() {
    assert_eq!(retry_seconds(Some("90")), 60);
    assert_eq!(retry_seconds(Some("0")), 0);
    assert_eq!(retry_seconds(Some("Sun, 06 Nov 1994 08:49:37 GMT")), 0);
}

#[cfg(test)]
mod retry_tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn rate_limit_cancels_or_writes_only_the_successful_body() {
        for abort in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url =
                Url::parse(&format!("http://{}/clip", listener.local_addr().unwrap())).unwrap();
            let server = std::thread::spawn(move || {
                for status in ["429 Too Many Requests", "200 OK"] {
                    let (mut socket, _) = listener.accept().unwrap();
                    let mut buf = [0; 4096];
                    let n = socket.read(&mut buf).unwrap();
                    assert!(
                        String::from_utf8_lossy(&buf[..n])
                            .to_ascii_lowercase()
                            .contains("referer: https://player.test/watch")
                    );
                    let wait = if abort { 60 } else { 0 };
                    write!(socket,"HTTP/1.1 {status}\r\nConnection: close\r\nRetry-After: {wait}\r\nContent-Length: 4\r\n\r\nbody").unwrap();
                    if abort {
                        break;
                    }
                }
            });
            let mut media = BrowserMedia::new(
                url.clone(),
                url.origin(),
                "MP4".into(),
                "fixture".into(),
                vec![],
            );
            let mut observations = Observations::default();
            observations.headers.insert(
                url.to_string(),
                RequestHeaders {
                    referer: "https://player.test/watch".into(),
                    origin: String::new(),
                    agent: "fixture".into(),
                },
            );
            media.set_observations(Arc::new(observations));
            let cancel = CancelHandle::new();
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(b"prefix").unwrap();
            let result = media.download_part(
                &Part {
                    url,
                    range: None,
                    duration_ms: 0,
                },
                &HashSet::new(),
                &mut file,
                &ProxyPolicy::Direct,
                &cancel,
                |_, wait| {
                    if wait.is_some() {
                        cancel.cancel()
                    }
                },
            );
            server.join().unwrap();
            if abort {
                assert!(matches!(result, Err(YtdlError::Cancelled)));
            } else {
                result.unwrap();
            }
            file.rewind().unwrap();
            let mut output = String::new();
            file.read_to_string(&mut output).unwrap();
            assert_eq!(output, if abort { "prefix" } else { "prefixbody" });
        }
    }

    #[test]
    fn signed_refresh_requires_matching_ranges_paths_and_timing() {
        let part = Part {
            url: Url::parse("https://cdn.test/segment?sig=old").unwrap(),
            range: Some((10, 20)),
            duration_ms: 2000,
        };
        let mut next = part.clone();
        next.url.set_query(Some("sig=new"));
        let test = |p: &Part| same_track(std::slice::from_ref(&part), std::slice::from_ref(p));
        assert!(test(&next));
        next.url.set_query(Some("asset=another"));
        assert!(!test(&next));
        next.url.set_query(Some("sig=new"));
        next.duration_ms = 1200;
        assert!(!test(&next));
        next.duration_ms = 2000;
        next.range = None;
        assert!(!test(&next));
        next.range = part.range;
        next.url.set_path("/other");
        assert!(!test(&next));
    }
}
