//! A local stand-in for yt-dlp. Any unexpected invocation fails the worker test.
use std::{env, fs, path::Path};

fn main() -> std::io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    assert_eq!(&args[..3], ["--ignore-config", "--proxy", ""]);
    assert_eq!(args[args.len() - 2], "--");
    let url = &args[args.len() - 1];
    if args.iter().any(|a| a == "--dump-single-json") {
        assert_eq!(url, "https://www.youtube.com/@sample/videos");
        assert!(args.iter().any(|a| a == "--flat-playlist"));
        println!(r#"{{"title":"Sample","entries":[{{"id":"a1234567890","title":"Clip"}}]}}"#);
    } else {
        assert_eq!(url, "https://www.youtube.com/watch?v=a1234567890");
        assert!(args.iter().any(|a| a == "--no-overwrites"));
        assert!(args.iter().any(|a| a == "after_move:%(filepath)j"));
        assert!(
            args.iter()
                .any(|a| a == "%(title).160s [a1234567890].%(ext)s")
        );
        let output = args
            .windows(2)
            .find(|p| p[0] == "-P")
            .ok_or_else(|| std::io::Error::other("missing -P"))?;
        let path = Path::new(&output[1]).join("Clip [a1234567890].mp4");
        fs::write(&path, b"local fixture")?;
        println!("{:?}", path.to_string_lossy());
    }
    Ok(())
}
