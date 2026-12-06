//! Cross-language JS ↔ Rust behavioral parity checks against `../ytDownloader/src/utils.js`.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use ytdownloader_core::args::{filter_playlist_args, parse_custom_args};
use ytdownloader_core::utils::{format_bytes, format_time, format_video_codec, time_to_seconds};

#[derive(Deserialize)]
struct JsParityOutput {
    bytes: Vec<String>,
    times: Vec<String>,
    secs: Vec<f64>,
    codecs: Vec<String>,
    parsed_args: Vec<Vec<String>>,
    filtered_args: Vec<Vec<String>>,
}

fn find_utils_js() -> Option<PathBuf> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let p = manifest.join("../../../ytDownloader/src/utils.js");
    p.is_file().then_some(p)
}

#[test]
fn js_utils_parity() {
    let Some(utils_path) = find_utils_js() else {
        eprintln!("skipping js_utils_parity: ../ytDownloader/src/utils.js not found");
        return;
    };
    if Command::new("node").arg("--version").output().is_err() {
        eprintln!("skipping js_utils_parity: node binary not found in PATH");
        return;
    }

    let utils_url = url::Url::from_file_path(&utils_path)
        .expect("utils.js path converts to file URL")
        .to_string();

    let script = format!(
        r#"import {{ formatBytes, formatTime, timeToSeconds, formatVideoCodec, parseCustomArgs, filterPlaylistArgs }} from {utils_url:?};
const byteInputs = [0, 512, 1024, 1572864, 1073741824];
const timeInputs = [0, 9, 65, 3661];
const secInputs = ["45", "12:34", "1:02:03"];
const codecInputs = ["avc1.640028", "av01.0.08M.08", "vp09.00.51.08", "hev1.1.6.L150", "none", ""];
const argInputs = [
  "",
  "--sponsorblock-remove all --embed-chapters",
  '--paths "C:\\Users\\Alice\\My Videos\\" --cookies \'my file.txt\'',
  "-o \"ignored.mp4\" --rate-limit 5M --no-playlist -I1:5 -f best"
];
const parsedArgs = argInputs.map(parseCustomArgs);
const filteredArgs = parsedArgs.map(filterPlaylistArgs);
console.log(JSON.stringify({{
  bytes: byteInputs.map(formatBytes),
  times: timeInputs.map(formatTime),
  secs: secInputs.map(timeToSeconds),
  codecs: codecInputs.map(formatVideoCodec),
  parsed_args: parsedArgs,
  filtered_args: filteredArgs
}}));"#
    );

    let out = Command::new("node")
        .args(["--input-type=module", "-e", &script])
        .output()
        .expect("node executes JS parity script");
    assert!(
        out.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let js: JsParityOutput =
        serde_json::from_slice(&out.stdout).expect("valid JSON from node parity script");

    assert_eq!(
        [0_u64, 512, 1024, 1_572_864, 1_073_741_824]
            .into_iter()
            .map(format_bytes)
            .collect::<Vec<_>>(),
        js.bytes
    );
    assert_eq!(
        [0_f64, 9.0, 65.0, 3661.0]
            .into_iter()
            .map(|t| format_time(Some(t)))
            .collect::<Vec<_>>(),
        js.times
    );
    assert_eq!(
        ["45", "12:34", "1:02:03"]
            .into_iter()
            .map(time_to_seconds)
            .collect::<Vec<_>>(),
        js.secs
    );
    assert_eq!(
        ["avc1.640028", "av01.0.08M.08", "vp09.00.51.08", "hev1.1.6.L150", "none", ""]
            .into_iter()
            .map(|c| format_video_codec(Some(c)))
            .collect::<Vec<_>>(),
        js.codecs
    );

    let arg_inputs = [
        "",
        "--sponsorblock-remove all --embed-chapters",
        r#"--paths "C:\Users\Alice\My Videos\" --cookies 'my file.txt'"#,
        r#"-o "ignored.mp4" --rate-limit 5M --no-playlist -I1:5 -f best"#,
    ];
    let rust_parsed: Vec<Vec<String>> = arg_inputs.into_iter().map(parse_custom_args).collect();
    assert_eq!(rust_parsed, js.parsed_args);

    let rust_filtered: Vec<Vec<String>> = rust_parsed.iter().map(|a| filter_playlist_args(a)).collect();
    assert_eq!(rust_filtered, js.filtered_args);
}
