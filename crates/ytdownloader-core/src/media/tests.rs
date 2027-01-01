use super::*;
use crate::{binaries::BinaryPaths, ytdlp::new_command};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    sync::Arc,
    time::Duration,
};

#[test]
fn hls_resolves_ranges_and_rejects_incomplete_or_protected_input() {
    let base = Url::parse("https://cdn.example/path/master.m3u8").unwrap();
    let body = "#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4,\n#EXT-X-BYTERANGE:10@0\nclip.mp4\n#EXTINF:4,\n#EXT-X-BYTERANGE:5\nclip.mp4\n#EXT-X-ENDLIST\n";
    assert!(
        hls::parse(
            &base,
            &body.replace("#EXTINF:4,", "#EXT-X-KEY:METHOD=NONE\n#EXTINF:4,")
        )
        .is_ok()
    );
    let list = hls::parse(&base, body).unwrap();
    let Source::Parts(parts) = &list.tracks[0].source else {
        panic!()
    };
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].url.as_str(), "https://cdn.example/path/init.mp4");
    assert_eq!(parts[2].range, Some((10, 14)));
    assert!(hls::parse(&base, &body.replace("#EXT-X-ENDLIST", "")).is_err());
    assert!(
        hls::parse(
            &base,
            &body.replace(
                "#EXT-X-ENDLIST",
                "#EXT-X-KEY:METHOD=AES-128\n#EXT-X-ENDLIST"
            )
        )
        .is_err()
    );
    assert!(hls::parse(&base, &body.replace("10@0", "0@0")).is_err());
}

#[test]
fn dash_templates_are_bounded() {
    let url = Url::parse("https://example.test/media/index.mpd").unwrap();
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT4S"><Period><AdaptationSet mimeType="video/mp4">
    <Representation id="hi" bandwidth="1000"><BaseURL>../parts/</BaseURL>
    <SegmentTemplate initialization="init-$RepresentationID$.mp4" media="part-$Number%03d$-$Time$.m4s" startNumber="4">
    <SegmentTimeline><S t="0" d="2" r="-1"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
    let list = dash::parse(&url, xml).unwrap();
    let Source::Parts(parts) = &list.tracks[0].source else {
        panic!()
    };
    assert_eq!(parts.len(), 3);
    assert_eq!(
        parts[2].url.as_str(),
        "https://example.test/parts/part-005-2.m4s"
    );
    assert!(dash::parse(&url, &xml.replace("-1", "500000000")).is_err());
    assert!(dash::parse(&url, &xml.replace("static", "dynamic")).is_err());
    assert!(
        dash::parse(
            &url,
            &xml.replace("<Period>", "<Period><ContentProtection/>")
        )
        .is_err()
    );
}

#[test]
fn dash_inherits_partial_templates_and_offsets_negative_repeats() {
    let url = Url::parse("https://example.test/index.mpd").unwrap();
    let xml = r#"<MPD mediaPresentationDuration="PT4S"><Period>
    <SegmentTemplate timescale="1" presentationTimeOffset="100"/>
    <AdaptationSet mimeType="video/mp4">
    <SegmentTemplate media="$Time$.m4s"><SegmentTimeline><S t="100" d="2" r="-1"/></SegmentTimeline></SegmentTemplate>
    <Representation id="hi"><SegmentTemplate initialization="hi.mp4"/></Representation>
    </AdaptationSet></Period></MPD>"#;
    let list = dash::parse(&url, xml).unwrap();
    let Source::Parts(parts) = &list.tracks[0].source else {
        panic!()
    };
    assert_eq!(
        parts.iter().map(|p| p.url.path()).collect::<Vec<_>>(),
        ["/hi.mp4", "/100.m4s", "/102.m4s"]
    );
}

#[test]
fn only_matched_track_urls_add_native_hosts() {
    let base = Url::parse("https://example.test/playlist.m3u8").unwrap();
    let mut media = BrowserMedia::new(
        base.clone(),
        base.origin(),
        "HLS".into(),
        String::new(),
        vec![],
    );
    let part = Part {
        duration_ms: 0,
        url: Url::parse("https://cdn.test/segment.ts").unwrap(),
        range: None,
    };
    let other = Url::parse("https://other.test/segment.ts").unwrap();
    media.set_observed_segments(Arc::new(HashSet::from([part.url.clone(), other])));
    assert_eq!(
        media.segment_hosts(std::slice::from_ref(&part)),
        HashSet::from([part.url.origin()])
    );
    assert!(
        media
            .segment_hosts(&[Part {
                duration_ms: 0,
                url: Url::parse("https://cdn.test/unrelated.ts").unwrap(),
                range: None
            }])
            .is_empty()
    );
}

#[derive(Default)]
struct Follow(std::sync::Mutex<Vec<String>>, bool);
impl Playback for Follow {
    fn stopping(&self) -> bool {
        self.1 && self.0.lock().unwrap().len() > 1
    }
    fn follows_hls(&self) -> bool {
        true
    }
    fn begin(&self, _: &CancelHandle) -> Result<()> {
        self.0.lock().unwrap().push("start".into());
        Ok(())
    }
    fn wait_for(&self, url: &Url, range: Option<(u64, u64)>, _: &CancelHandle) -> Result<()> {
        assert!(range.is_none());
        self.0.lock().unwrap().push(url.path().into());
        Ok(())
    }
    fn finish(&self) {
        self.0.lock().unwrap().push("stop".into());
    }
    fn save(
        &self,
        _: &Path,
        _: &CancelHandle,
        _: &mut dyn FnMut(crate::ytdlp::ProgressEvent),
    ) -> Result<Vec<std::path::PathBuf>> {
        Err(INVALID)
    }
}

fn serve(
    dir: &Path,
) -> (
    String,
    std::sync::mpsc::Sender<()>,
    std::thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let dir = dir.to_owned();
    let (tx, rx) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        while matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
            let Ok((mut socket, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut buf = [0; 8192];
            let n = socket.read(&mut buf).unwrap();
            let request = String::from_utf8_lossy(&buf[..n]).to_lowercase();
            assert!(request.contains("referer: http://example.test/"));
            assert!(request.contains("origin: http://example.test"));
            assert!(request.contains("user-agent: browser-fixture"));
            let path = request.split_whitespace().nth(1).unwrap();
            let name = path.trim_start_matches('/').split('?').next().unwrap();
            assert!(!name.contains('/') && !name.contains(".."));
            if matches!(name, "clip.mp4" | "master.m3u8" | "stream.mpd") {
                assert!(path.ends_with("?sig=demo"));
            }
            if path == "/video0.ts?sig=expired" {
                write!(
                    socket,
                    "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
                continue;
            }
            let data = fs::read(dir.join(name)).unwrap();
            if let Some(range) = request
                .lines()
                .find_map(|line| line.strip_prefix("range: bytes="))
            {
                let (a, b) = range.split_once('-').unwrap();
                let (a, b) = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap());
                write!(socket,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {a}-{b}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",data.len(),b-a+1).unwrap();
                socket.write_all(&data[a..=b]).unwrap();
                continue;
            }
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            )
            .unwrap();
            socket.write_all(&data).unwrap();
        }
    });
    (addr, tx, thread)
}

#[test]
fn native_downloads_without_extractor() {
    let fixture = tempfile::tempdir().unwrap();
    let downloads = tempfile::tempdir().unwrap();
    let dir = fixture.path();

    let ffmpeg = Path::new("ffmpeg");
    let installed = new_command(ffmpeg).arg("-version").output().is_ok()
        && new_command(Path::new("ffprobe"))
            .arg("-version")
            .output()
            .is_ok();
    if !installed {
        return;
    }
    let mut sources = vec![("clip.mp4", "MP4")];
    if installed {
        for (container, name) in [
            ("mp4", "clip.mp4"),
            ("hls", "video.m3u8"),
            ("dash", "stream.mpd"),
        ] {
            let out = new_command(ffmpeg)
                .current_dir(dir)
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=size=160x90:rate=10",
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=r=44100:cl=stereo",
                    "-t",
                    "2",
                    "-c:v",
                    "libx264",
                    "-c:a",
                    "aac",
                    "-f",
                    container,
                    name,
                ])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        fs::write(
            dir.join("master.m3u8"),
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=210000,RESOLUTION=160x90\nvideo.m3u8\n",
        )
        .unwrap();
        sources.extend([("master.m3u8", "HLS"), ("stream.mpd", "DASH")]);
    }
    let (addr, tx, thread) = serve(dir);
    let bins = BinaryPaths {
        ffprobe: Some("ffprobe".into()),
        ffmpeg: Some(ffmpeg.into()),
        ..Default::default()
    };
    let proxy = ProxyPolicy::Direct;
    for (name, kind) in sources {
        let media = Arc::new(BrowserMedia::new(
            Url::parse(&format!("{addr}/{name}?sig=demo")).unwrap(),
            Url::parse("http://example.test/watch?secret=1")
                .unwrap()
                .origin(),
            kind.into(),
            "browser-fixture".into(),
            vec![],
        ));
        let meta = media.inspect(&proxy).unwrap();
        let quality = meta
            .formats
            .iter()
            .position(MediaFormat::has_video)
            .unwrap();
        let job = MediaJob {
            media,
            quality,
            playback: None,
            audio: None,
            template: None,
        };
        if kind == "HLS" {
            let follow = Arc::new(Follow::default());
            let mut playback = job.clone();
            playback.playback = Some(follow.clone());
            assert_eq!(
                job.media.playing_quality(&[format!("{addr}/video.m3u8")]),
                Some(quality)
            );
            playback
                .run(
                    &bins,
                    &proxy,
                    downloads.path(),
                    "follow",
                    &CancelHandle::new(),
                    |_| {},
                )
                .unwrap();
            assert_eq!(*follow.0.lock().unwrap(), ["start", "/video0.ts", "stop"]);
        }
        let stopped = CancelHandle::new();
        stopped.cancel();
        assert!(matches!(
            job.run(&bins, &proxy, downloads.path(), "movie", &stopped, |_| {}),
            Err(YtdlError::Cancelled)
        ));
        let path = job
            .run(
                &bins,
                &proxy,
                downloads.path(),
                "movie",
                &CancelHandle::new(),
                |_| {},
            )
            .unwrap();
        if kind == "MP4" {
            assert_eq!(
                fs::read(path).unwrap(),
                fs::read(dir.join("clip.mp4")).unwrap()
            );
        } else {
            let result = new_command(Path::new("ffprobe"))
                .args(["-v", "error", "-show_entries", "stream=codec_type"])
                .arg(path)
                .output()
                .unwrap();
            let tracks = String::from_utf8_lossy(&result.stdout);
            assert!(
                tracks.contains("video") && tracks.contains("audio"),
                "{kind}: {tracks}"
            );
        }
    }
    let more = tempfile::tempdir().unwrap();
    let run = |kind: &str, name: &str, player: Option<Arc<dyn Playback>>, cached: Option<&str>| {
        let url = Url::parse(&format!("{addr}/{name}")).unwrap();
        let mut media = BrowserMedia::new(
            url.clone(),
            Url::parse("http://example.test/").unwrap().origin(),
            kind.into(),
            "browser-fixture".into(),
            vec![],
        );
        if let Some(body) = cached {
            let mut observed = Observations::default();
            observed.manifests.insert(url.to_string(), body.into());
            media.set_observations(Arc::new(observed));
        }
        let job = MediaJob {
            media: Arc::new(media),
            quality: 0,
            audio: None,
            playback: player,
            template: Some("%(title)s-%(resolution)s.%(ext)s".into()),
        };
        job.run(
            &bins,
            &proxy,
            more.path(),
            "clip",
            &CancelHandle::new(),
            |_| {},
        )
    };
    fs::write(dir.join("invalid.mp4"), b"not media").unwrap();
    assert!(run("MP4", "invalid.mp4", None, None).is_err());
    assert_eq!(fs::read_dir(more.path()).unwrap().count(), 0);
    let list = fs::read_to_string(dir.join("video.m3u8")).unwrap();
    let stale = list.replace("video0.ts", "video0.ts?sig=expired");
    let refreshed = run("HLS", "video.m3u8", None, Some(&stale)).unwrap();
    assert!(refreshed.ends_with("clip-90p.mp4"));
    let partial_list = list.replace("#EXT-X-ENDLIST", "#EXTINF:2,\nmissing.ts\n#EXT-X-ENDLIST");
    let follow = Arc::new(Follow(Default::default(), true));
    let partial = run(
        "HLS",
        "video.m3u8",
        Some(follow.clone()),
        Some(&partial_list),
    )
    .unwrap();
    assert!(partial.ends_with("clip-90p (1).mp4"));
    assert_eq!(*follow.0.lock().unwrap(), ["start", "/video0.ts", "stop"]);
    let entries = fs::read_dir(downloads.path()).unwrap().count();
    assert_eq!(entries, 4);
    assert_eq!(
        fs::read(downloads.path().join("movie.mp4")).unwrap(),
        fs::read(dir.join("clip.mp4")).unwrap()
    );
    tx.send(()).unwrap();
    thread.join().unwrap();
}

#[test]
fn webm_capture_preserves_vp8_and_audio_with_long_duplicate_names() {
    struct Capture;
    impl Playback for Capture {
        fn save(
            &self,
            dir: &Path,
            _: &CancelHandle,
            _: &mut dyn FnMut(crate::ytdlp::ProgressEvent),
        ) -> Result<Vec<std::path::PathBuf>> {
            let video = dir.join("video.webm");
            let result = new_command(Path::new("ffmpeg"))
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=size=64x64:rate=5",
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc",
                    "-t",
                    "1",
                    "-c:v",
                    "libvpx",
                    "-c:a",
                    "libopus",
                ])
                .arg(&video)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            Ok(vec![video])
        }
    }
    if ["ffmpeg", "ffprobe"].iter().any(|name| {
        new_command(Path::new(name))
            .arg("-version")
            .output()
            .is_err()
    }) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let url = Url::parse("https://example.test/").unwrap();
    let job = MediaJob {
        media: Arc::new(BrowserMedia::new(
            url.clone(),
            url.origin(),
            "MSE".into(),
            String::new(),
            vec![],
        )),
        playback: Some(Arc::new(Capture)),
        quality: 0,
        audio: None,
        template: None,
    };
    let bins = BinaryPaths {
        ffprobe: Some("ffprobe".into()),
        ffmpeg: Some("ffmpeg".into()),
        ..Default::default()
    };
    for suffix in [".webm", " (1).webm"] {
        let path = job
            .run(
                &bins,
                &ProxyPolicy::Direct,
                dir.path(),
                &"界".repeat(140),
                &CancelHandle::new(),
                |_| {},
            )
            .unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(name.len() <= 255 && name.ends_with(suffix));
        let result = new_command(Path::new("ffprobe"))
            .args(["-v", "error", "-show_entries", "stream=codec_name"])
            .arg(path)
            .output()
            .unwrap();
        let streams = String::from_utf8_lossy(&result.stdout);
        assert!(
            streams.contains("vp8") && streams.contains("opus"),
            "{streams}"
        );
    }
}

#[test]
fn captured_manifest_works_without_a_second_request() {
    let url = Url::parse("https://example.invalid/single-use").unwrap();
    let mut media = BrowserMedia::new(
        url.clone(),
        url.origin(),
        "HLS".into(),
        "test".into(),
        vec![],
    );
    let mut observations = Observations::default();
    observations.manifests.insert(
        url.to_string(),
        "#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXTINF:5,\nclip.ts\n#EXT-X-ENDLIST\n".into(),
    );
    media.set_observations(Arc::new(observations));
    assert_eq!(
        media.inspect(&ProxyPolicy::Direct).unwrap().duration,
        Some(5.)
    );
}

#[test]
fn master_audio_respects_observation_manual_selection_and_group() {
    let url = Url::parse("https://cdn.test/master.m3u8").unwrap();
    let media = BrowserMedia::new(
        url.clone(),
        url.origin(),
        "HLS".into(),
        "test".into(),
        vec![],
    );
    let master = r#"#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="English",DEFAULT=YES,URI="en.m3u8"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="French",DEFAULT=NO,URI="fr.m3u8"
#EXT-X-STREAM-INF:BANDWIDTH=800000,AUDIO="a"
video.m3u8
"#;
    let _ = media.catalog.set(hls::parse(&url, master).unwrap());
    assert_eq!(media.preferred_audio(0, None, &[]), Some(1));
    let observed = ["https://cdn.test/fr.m3u8".to_string()];
    assert_eq!(media.preferred_audio(0, None, &observed), Some(2));
    assert_eq!(media.preferred_audio(0, Some(1), &observed), Some(1));
    assert_eq!(media.preferred_audio(0, Some(9), &observed), Some(2));
    assert_eq!(media.estimated_bytes(0, 60.), Some(6_000_000));
    assert_eq!(media.children().count(), 3);
}

#[test]
fn separate_hls_byte_ranges_preserve_sync_and_manual_audio() {
    let ffmpeg = Path::new("ffmpeg");
    let ffprobe = Path::new("ffprobe");
    if [ffmpeg, ffprobe]
        .iter()
        .any(|bin| new_command(bin).arg("-version").output().is_err())
    {
        return;
    }
    let fixture = tempfile::tempdir().unwrap();
    let dir = fixture.path();
    for (source, codec, name) in [
        ("color=size=160x90:rate=10", "libx264", "visual.m3u8"),
        ("anullsrc=r=44100:cl=stereo", "aac", "sound.m3u8"),
    ] {
        let result = new_command(ffmpeg)
            .current_dir(dir)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                source,
                "-t",
                "3",
                "-c",
                codec,
                "-g",
                "10",
                "-f",
                "hls",
                "-hls_time",
                "1",
                "-hls_flags",
                "single_file",
                name,
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            fs::read_to_string(dir.join(name))
                .unwrap()
                .contains("#EXT-X-BYTERANGE")
        );
    }
    fs::write(
        dir.join("multi.m3u8"),
        r#"#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="Other",DEFAULT=YES,URI="not-selected.m3u8"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="Selected",DEFAULT=NO,URI="sound.m3u8"
#EXT-X-STREAM-INF:BANDWIDTH=200000,AUDIO="a"
visual.m3u8
"#,
    )
    .unwrap();
    let (addr, stop, server) = serve(dir);
    let media = BrowserMedia::new(
        Url::parse(&format!("{addr}/multi.m3u8")).unwrap(),
        Url::parse("http://example.test/").unwrap().origin(),
        "HLS".into(),
        "browser-fixture".into(),
        vec![],
    );
    let job = MediaJob {
        media: Arc::new(media),
        quality: 0,
        audio: Some(2),
        template: None,
        playback: None,
    };
    let bins = BinaryPaths {
        ffmpeg: Some(ffmpeg.into()),
        ffprobe: Some(ffprobe.into()),
        ..Default::default()
    };
    let output = job
        .run(
            &bins,
            &ProxyPolicy::Direct,
            dir,
            "combined",
            &CancelHandle::new(),
            |_| {},
        )
        .unwrap();
    stop.send(()).unwrap();
    server.join().unwrap();
    let probe = new_command(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(output)
        .output()
        .unwrap();
    assert!(probe.status.success());
    let durations = String::from_utf8_lossy(&probe.stdout)
        .lines()
        .filter_map(|s| s.parse::<f64>().ok())
        .collect::<Vec<_>>();
    assert_eq!(durations.len(), 2);
    assert!((durations[0] - durations[1]).abs() < 0.15 && durations[0] >= 2.9);
}
