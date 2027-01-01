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

#[derive(Default)]
struct Follow(std::sync::Mutex<Vec<String>>);
impl Playback for Follow {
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
            let data = fs::read(dir.join(name)).unwrap();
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
    fs::write(dir.join("clip.mp4"), b"direct fixture").unwrap();
    let ffmpeg = Path::new("ffmpeg");
    let installed = new_command(ffmpeg).arg("-version").output().is_ok()
        && new_command(Path::new("ffprobe"))
            .arg("-version")
            .output()
            .is_ok();
    let mut sources = vec![("clip.mp4", "MP4")];
    if installed {
        for (container, name) in [("hls", "video.m3u8"), ("dash", "stream.mpd")] {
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
            assert_eq!(fs::read(path).unwrap(), b"direct fixture");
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
    let entries = fs::read_dir(downloads.path()).unwrap().count();
    assert_eq!(entries, if installed { 4 } else { 1 });
    assert_eq!(
        fs::read(downloads.path().join("movie.mp4")).unwrap(),
        b"direct fixture"
    );
    tx.send(()).unwrap();
    thread.join().unwrap();
}
