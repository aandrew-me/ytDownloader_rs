//! FFmpeg/FFprobe video compression engine and hardware encoder probing (`src/compressor.js` equivalent).

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::Deserialize;

use crate::binaries::BinaryPaths;
use crate::logs::{LogBuffer, LogLevel};
use crate::utils::time_to_seconds;
use crate::subprocess;
use crate::ytdlp::{CancelHandle, ProgressEvent, YtdlError, new_command, process_error, stream_output};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HardwareEncoders {
    pub qsv: bool,
    pub hevc_qsv: bool,
    pub amf: bool,
    pub hevc_amf: bool,
    pub nvenc: bool,
    pub hevc_nvenc: bool,
    pub vaapi: bool,
    pub hevc_vaapi: bool,
    pub videotoolbox: bool,
    pub hevc_videotoolbox: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CompressionQuality {
    Small,
    Balanced,
    High,
    CustomCrf(u8),
    TargetSizeMb(f64),
    TargetPercent(f64),
}

#[derive(Debug, Clone)]
pub struct CompressionSpec {
    pub input_path: PathBuf,
    pub input_size_bytes: u64,
    pub encoder: String,
    pub speed: String,
    pub quality: CompressionQuality,
    pub audio_format: String,
    pub extension: String,
    pub custom_output_dir: Option<PathBuf>,
    pub output_suffix: String,
}

#[derive(Debug, Clone, Default)]
pub struct BitratePlan {
    pub video_bps: Option<u64>,
    pub audio_bps: u64,
}

fn is_hevc_encoder(encoder: &str) -> bool {
    matches!(
        encoder,
        "x265" | "hevc_qsv" | "hevc_amf" | "hevc_nvenc" | "hevc_vaapi" | "hevc_videotoolbox"
    )
}

/// Computes the CRF/QP string for the chosen preset and encoder (`getCRFValue` in `compressor.js`).
pub fn compute_crf(quality: &CompressionQuality, encoder: &str) -> String {
    let hevc = is_hevc_encoder(encoder);
    match quality {
        CompressionQuality::Small => if hevc { "32" } else { "28" }.to_string(),
        CompressionQuality::Balanced => if hevc { "28" } else { "23" }.to_string(),
        CompressionQuality::High => if hevc { "23" } else { "18" }.to_string(),
        CompressionQuality::CustomCrf(crf) => (*crf).clamp(18, 51).to_string(),
        CompressionQuality::TargetSizeMb(_) | CompressionQuality::TargetPercent(_) => {
            if hevc { "28" } else { "23" }.to_string()
        }
    }
}

/// Generates an overwrite-safe output path (`generateOutputPath` in `compressor.js`).
pub fn generate_output_path(spec: &CompressionSpec) -> PathBuf {
    let parent = spec
        .custom_output_dir
        .as_deref()
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| spec.input_path.parent())
        .unwrap_or_else(|| Path::new("."));
    let stem = spec
        .input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let orig_ext = spec
        .input_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("mp4");

    let ext = match spec.extension.as_str() {
        "no-video" => {
            if spec.audio_format == "mp3" {
                "mp3"
            } else {
                "aac"
            }
        }
        "unchanged" => orig_ext,
        other if !other.is_empty() => other,
        _ => orig_ext,
    };

    let candidate = parent.join(format!("{stem}{}.{ext}", spec.output_suffix));
    let same_path = if cfg!(windows) || cfg!(target_os = "macos") {
        candidate
            .to_string_lossy()
            .eq_ignore_ascii_case(&spec.input_path.to_string_lossy())
    } else {
        candidate == spec.input_path
    };

    if same_path {
        parent.join(format!("{stem}_compressed.{ext}"))
    } else {
        candidate
    }
}

/// Computes target video and audio bitrates for Target Size (MB) or Target % modes.
pub fn compute_target_bitrates(
    quality: &CompressionQuality,
    duration_secs: f64,
    input_size_bytes: u64,
) -> BitratePlan {
    const OVERHEAD: f64 = 0.985;
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return BitratePlan {
            video_bps: None,
            audio_bps: 128_000,
        };
    }

    match *quality {
        CompressionQuality::TargetSizeMb(mb) if mb.is_finite() && mb > 0.0 => {
            let target_bytes = mb * 1024.0 * 1024.0 * OVERHEAD;
            let total_bps = (target_bytes * 8.0) / duration_secs;
            let audio_bps: u64 = if total_bps < 250_000.0 { 64_000 } else { 128_000 };
            let mut video_bps = total_bps - audio_bps as f64;
            if video_bps < 100_000.0 {
                video_bps = (total_bps * 0.8).max(50_000.0);
            }
            BitratePlan {
                video_bps: Some(video_bps.round() as u64),
                audio_bps,
            }
        }
        CompressionQuality::TargetPercent(pct)
            if pct.is_finite() && pct > 0.0 && pct <= 100.0 && input_size_bytes > 0 =>
        {
            let target_bytes = input_size_bytes as f64 * (pct / 100.0) * OVERHEAD;
            let total_bps = (target_bytes * 8.0) / duration_secs;
            let mut audio_bps: u64 = if total_bps < 250_000.0 { 64_000 } else { 128_000 };
            let mut video_bps = total_bps - audio_bps as f64;
            if video_bps < 100_000.0 {
                video_bps = (total_bps * 0.8).max(50_000.0);
                audio_bps = (total_bps - video_bps).max(32_000.0).round() as u64;
            }
            BitratePlan {
                video_bps: Some(video_bps.round() as u64),
                audio_bps,
            }
        }
        _ => BitratePlan {
            video_bps: None,
            audio_bps: 128_000,
        },
    }
}

/// Parses `ffmpeg -hide_banner -encoders` stdout into OS-filtered hardware encoder availability.
pub fn parse_available_encoders(stdout: &str) -> HardwareEncoders {
    let has = |name: &str| stdout.contains(name);
    if cfg!(target_os = "macos") {
        HardwareEncoders {
            videotoolbox: has("h264_videotoolbox"),
            hevc_videotoolbox: has("hevc_videotoolbox"),
            ..Default::default()
        }
    } else if cfg!(windows) {
        HardwareEncoders {
            qsv: has("h264_qsv"),
            hevc_qsv: has("hevc_qsv"),
            amf: has("h264_amf"),
            hevc_amf: has("hevc_amf"),
            nvenc: has("h264_nvenc"),
            hevc_nvenc: has("hevc_nvenc"),
            ..Default::default()
        }
    } else {
        HardwareEncoders {
            nvenc: has("h264_nvenc"),
            hevc_nvenc: has("hevc_nvenc"),
            vaapi: has("h264_vaapi"),
            hevc_vaapi: has("hevc_vaapi"),
            ..Default::default()
        }
    }
}

/// Probes `ffmpeg -hide_banner -encoders` for available hardware encoders on this host.
pub fn probe_hardware_encoders(binaries: &BinaryPaths) -> HardwareEncoders {
    let Some(ffmpeg) = binaries.ffmpeg.as_deref() else {
        return HardwareEncoders::default();
    };
    let Ok(out) = subprocess::capture(
        new_command(ffmpeg).args(["-hide_banner", "-encoders"]).stdin(Stdio::null()),
        &CancelHandle::new(),
    ) else {
        return HardwareEncoders::default();
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_available_encoders(&stdout)
}

#[derive(Default, Deserialize)]
struct MediaProbe {
    #[serde(default)]
    streams: Vec<VideoStreamProbe>,
    format: Option<FormatProbe>,
}

#[derive(Deserialize)]
struct VideoStreamProbe {
    codec_name: Option<String>,
}

#[derive(Deserialize)]
struct FormatProbe {
    duration: Option<String>,
}

impl MediaProbe {
    fn duration(&self) -> Option<f64> {
        self.format.as_ref()?.duration.as_deref()?.parse::<f64>().ok()
            .filter(|&value| value.is_finite() && value > 0.0)
    }

    fn codec(&self) -> String {
        self.streams.first().and_then(|stream| stream.codec_name.as_deref())
            .filter(|codec| !codec.is_empty())
            .unwrap_or("h264")
            .to_ascii_lowercase()
    }
}

fn probe_media(
    binaries: &BinaryPaths,
    input: &Path,
    duration: bool,
    codec: bool,
    cancel: &CancelHandle,
) -> Option<MediaProbe> {
    let entries = match (duration, codec) {
        (true, true) => "stream=codec_name:format=duration",
        (true, false) => "format=duration",
        (false, true) => "stream=codec_name",
        (false, false) => return None,
    };
    let mut command = new_command(binaries.ffprobe.as_deref()?);
    command.args(["-v", "error"]);
    if codec {
        command.args(["-select_streams", "v:0"]);
    }
    let output = subprocess::capture(
        command.args(["-show_entries", entries, "-of", "json"])
            .arg(input).stdin(Stdio::null()),
        cancel,
    ).ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

/// Probes input media duration in seconds via ffprobe.
pub fn probe_video_duration(binaries: &BinaryPaths, input: &Path) -> Option<f64> {
    probe_media(binaries, input, true, false, &CancelHandle::new())?.duration()
}

/// Probes the primary video stream codec, falling back to H.264.
pub fn probe_video_codec(binaries: &BinaryPaths, input: &Path) -> String {
    probe_media(binaries, input, false, true, &CancelHandle::new()).unwrap_or_default().codec()
}

fn nvenc_preset(speed: &str) -> &'static str {
    match speed {
        "fast" => "p3",
        "slow" => "p5",
        _ => "p4",
    }
}

fn amf_quality(speed: &str) -> &'static str {
    match speed {
        "fast" => "speed",
        "slow" => "quality",
        _ => "balanced",
    }
}

/// Resolves `"auto"` encoder using probed input codec (`buildFFmpegArgs` in `compressor.js`).
pub fn resolve_auto_encoder(encoder: &str, probed_codec: &str) -> String {
    if encoder != "auto" {
        return encoder.to_string();
    }
    if matches!(probed_codec, "hevc" | "h265" | "av1" | "av01" | "vp9") {
        "x265".to_string()
    } else {
        "x264".to_string()
    }
}

/// Builds the complete `ffmpeg` CLI argument list matching `compressor.js`.
pub fn build_ffmpeg_args(
    spec: &CompressionSpec,
    resolved_encoder: &str,
    duration_secs: Option<f64>,
    output_path: &Path,
) -> Vec<String> {
    let mut args = vec![
        "-hide_banner".to_string(),
        "-n".to_string(),
        "-stats".to_string(),
        "-i".to_string(),
        spec.input_path.to_string_lossy().into_owned(),
    ];

    let plan = compute_target_bitrates(
        &spec.quality,
        duration_secs.unwrap_or(0.0),
        spec.input_size_bytes,
    );
    let quality = compute_crf(&spec.quality, resolved_encoder);
    let speed = if spec.speed.is_empty() {
        "medium"
    } else {
        spec.speed.as_str()
    };

    if spec.extension != "no-video" {
        match resolved_encoder {
            "copy" => {
                args.extend(["-c:v".into(), "copy".into()]);
            }
            "x264" => {
                args.extend([
                    "-c:v".into(),
                    "libx264".into(),
                    "-preset".into(),
                    speed.into(),
                    "-vf".into(),
                    "format=yuv420p".into(),
                ]);
                if let Some(vbps) = plan.video_bps {
                    args.extend(["-b:v".into(), vbps.to_string()]);
                } else {
                    args.extend(["-crf".into(), quality]);
                }
            }
            "x265" => {
                args.extend([
                    "-c:v".into(),
                    "libx265".into(),
                    "-vf".into(),
                    "format=yuv420p".into(),
                    "-preset".into(),
                    speed.into(),
                ]);
                if let Some(vbps) = plan.video_bps {
                    args.extend(["-b:v".into(), vbps.to_string()]);
                } else {
                    args.extend(["-crf".into(), quality]);
                }
            }
            "qsv" | "hevc_qsv" => {
                let codec = if resolved_encoder == "qsv" {
                    "h264_qsv"
                } else {
                    "hevc_qsv"
                };
                args.extend([
                    "-c:v".into(),
                    codec.into(),
                    "-vf".into(),
                    "format=yuv420p".into(),
                    "-preset".into(),
                    speed.into(),
                ]);
                if speed == "medium" {
                    args.extend([
                        "-extbrc".into(),
                        "1".into(),
                        "-adaptive_i".into(),
                        "1".into(),
                        "-adaptive_b".into(),
                        "1".into(),
                    ]);
                } else if speed == "slow" {
                    args.extend([
                        "-extbrc".into(),
                        "1".into(),
                        "-look_ahead_depth".into(),
                        "40".into(),
                        "-adaptive_i".into(),
                        "1".into(),
                        "-adaptive_b".into(),
                        "1".into(),
                        "-rdo".into(),
                        "1".into(),
                        "-mbbrc".into(),
                        "1".into(),
                    ]);
                }
                if let Some(vbps) = plan.video_bps {
                    args.extend([
                        "-b:v".into(),
                        vbps.to_string(),
                        "-rc_mode".into(),
                        "vbr".into(),
                    ]);
                } else {
                    args.extend(["-global_quality".into(), quality]);
                }
            }
            "vaapi" | "hevc_vaapi" => {
                let codec = if resolved_encoder == "vaapi" {
                    "h264_vaapi"
                } else {
                    "hevc_vaapi"
                };
                args.extend([
                    "-vaapi_device".into(),
                    "/dev/dri/renderD128".into(),
                    "-vf".into(),
                    "format=nv12,hwupload".into(),
                    "-c:v".into(),
                    codec.into(),
                ]);
                if speed == "medium" {
                    args.extend(["-async_depth".into(), "4".into()]);
                } else if speed == "slow" {
                    args.extend(["-async_depth".into(), "4".into(), "-b_depth".into(), "2".into()]);
                }
                if let Some(vbps) = plan.video_bps {
                    args.extend([
                        "-rc_mode".into(),
                        "VBR".into(),
                        "-b:v".into(),
                        vbps.to_string(),
                    ]);
                } else {
                    args.extend(["-qp".into(), quality]);
                }
            }
            "nvenc" | "hevc_nvenc" => {
                let codec = if resolved_encoder == "nvenc" {
                    "h264_nvenc"
                } else {
                    "hevc_nvenc"
                };
                args.extend([
                    "-c:v".into(),
                    codec.into(),
                    "-vf".into(),
                    "format=yuv420p".into(),
                    "-preset".into(),
                    nvenc_preset(speed).into(),
                ]);
                if speed == "medium" {
                    args.extend(["-spatial_aq".into(), "1".into(), "-aq-strength".into(), "8".into()]);
                } else if speed == "slow" {
                    args.extend([
                        "-spatial_aq".into(),
                        "1".into(),
                        "-temporal_aq".into(),
                        "1".into(),
                        "-aq-strength".into(),
                        "8".into(),
                        "-rc-lookahead".into(),
                        "32".into(),
                    ]);
                }
                if let Some(vbps) = plan.video_bps {
                    args.extend(["-rc".into(), "vbr_hq".into(), "-b:v".into(), vbps.to_string()]);
                    if speed == "medium" {
                        args.extend(["-multipass".into(), "qres".into()]);
                    } else if speed == "slow" {
                        args.extend(["-multipass".into(), "fullres".into()]);
                    }
                } else {
                    args.extend(["-rc".into(), "vbr".into(), "-cq".into(), quality]);
                }
            }
            "amf" | "hevc_amf" => {
                let is_hevc = resolved_encoder == "hevc_amf";
                let codec = if is_hevc { "hevc_amf" } else { "h264_amf" };
                args.extend([
                    "-c:v".into(),
                    codec.into(),
                    "-vf".into(),
                    "format=yuv420p".into(),
                    "-quality".into(),
                    amf_quality(speed).into(),
                ]);
                if speed == "medium" {
                    args.extend(["-vbaq".into(), "true".into()]);
                } else if speed == "slow" {
                    args.extend([
                        "-usage".into(),
                        "high_quality".into(),
                        "-preanalysis".into(),
                        "true".into(),
                        "-preencode".into(),
                        "true".into(),
                        "-vbaq".into(),
                        "true".into(),
                        "-pa_lookahead_buffer_depth".into(),
                        "41".into(),
                        "-pa_paq_mode".into(),
                        "caq".into(),
                        "-pa_taq_mode".into(),
                        "2".into(),
                        "-pa_scene_change_detection_enable".into(),
                        "true".into(),
                        "-pa_high_motion_quality_boost_mode".into(),
                        "auto".into(),
                    ]);
                }
                if let Some(vbps) = plan.video_bps {
                    args.extend([
                        "-rc".into(),
                        if speed == "fast" { "cbr" } else { "hqcbr" }.into(),
                        "-b:v".into(),
                        vbps.to_string(),
                    ]);
                } else if is_hevc {
                    args.extend([
                        "-rc".into(),
                        "cqp".into(),
                        "-qp_i".into(),
                        quality.clone(),
                        "-qp_p".into(),
                        quality,
                    ]);
                } else {
                    args.extend([
                        "-rc".into(),
                        "cqp".into(),
                        "-qp_i".into(),
                        quality.clone(),
                        "-qp_p".into(),
                        quality.clone(),
                        "-qp_b".into(),
                        quality,
                    ]);
                }
            }
            "videotoolbox" | "hevc_videotoolbox" => {
                let codec = if resolved_encoder == "videotoolbox" {
                    "h264_videotoolbox"
                } else {
                    "hevc_videotoolbox"
                };
                args.extend([
                    "-c:v".into(),
                    codec.into(),
                    "-vf".into(),
                    "format=yuv420p".into(),
                ]);
                if let Some(vbps) = plan.video_bps {
                    args.extend(["-b:v".into(), vbps.to_string()]);
                } else {
                    args.extend(["-q:v".into(), quality]);
                }
            }
            _ => {
                args.extend([
                    "-c:v".into(),
                    "libx264".into(),
                    "-preset".into(),
                    speed.into(),
                    "-vf".into(),
                    "format=yuv420p".into(),
                    "-crf".into(),
                    quality,
                ]);
            }
        }
    }

    if spec.extension == "no-video" {
        let afmt = if spec.audio_format == "copy" {
            "aac"
        } else {
            spec.audio_format.as_str()
        };
        args.extend(["-vn".into(), "-c:a".into(), afmt.into()]);
        if afmt != "copy" {
            args.extend(["-b:a".into(), format!("{}k", plan.audio_bps / 1000)]);
        }
    } else {
        let afmt = if plan.video_bps.is_some() && spec.audio_format == "copy" {
            "aac"
        } else {
            spec.audio_format.as_str()
        };
        args.extend(["-c:a".into(), afmt.into()]);
        if afmt != "copy" {
            args.extend(["-b:a".into(), format!("{}k", plan.audio_bps / 1000)]);
        }
    }

    args.push(output_path.to_string_lossy().into_owned());
    args
}

/// Parses an `ffmpeg` stderr line (`Duration:` or `time=... speed=...`) into duration & progress updates.
pub fn parse_ffmpeg_progress_line(
    line: &str,
    known_duration_secs: &mut Option<f64>,
) -> Option<ProgressEvent> {
    if let Some(dur_idx) = line.find("Duration:") {
        let after = line[dur_idx + "Duration:".len()..].trim_start();
        let tok = after
            .split(|c: char| c == ',' || c.is_whitespace())
            .next()
            .unwrap_or("");
        if tok.contains(':') {
            let secs = time_to_seconds(tok);
            if secs > 0.0 {
                *known_duration_secs = Some(secs);
            }
        }
    }

    let time_idx = line.rfind("time=")?;
    let after_time = line[time_idx + "time=".len()..].trim_start();
    let time_tok = after_time.split_whitespace().next()?;
    if !time_tok.contains(':') {
        return None;
    }
    let current_secs = time_to_seconds(time_tok);
    let speed = line.rfind("speed=").and_then(|s_idx| {
        let tok = line[s_idx + "speed=".len()..].split_whitespace().next()?;
        if tok == "N/A" || tok.is_empty() {
            None
        } else if tok.ends_with('x') {
            Some(tok.to_string())
        } else {
            Some(format!("{tok}x"))
        }
    });

    if let Some(total) = (*known_duration_secs).filter(|&d| d > 0.0) {
        let pct = ((current_secs / total) * 100.0).clamp(0.0, 100.0) as f32;
        Some(ProgressEvent {
            percent: Some(pct),
            speed,
            status: Some(format!("Compressing {}%", pct.round() as u32)),
            ..Default::default()
        })
    } else {
        Some(ProgressEvent {
            speed,
            status: Some(format!("Compressing... {time_tok}")),
            ..Default::default()
        })
    }
}

/// Compresses a single media file synchronously via `ffmpeg`, streaming progress updates.
pub fn compress_file(
    binaries: &BinaryPaths,
    spec: &CompressionSpec,
    cancel: &CancelHandle,
    logs: Option<&LogBuffer>,
    mut on_progress: impl FnMut(ProgressEvent),
) -> Result<PathBuf, YtdlError> {
    let ffmpeg = binaries.ffmpeg.as_deref().ok_or_else(|| {
        YtdlError::ProcessFailed("FFmpeg binary not found. Configure FFmpeg in Preferences.".into())
    })?;

    let needs_duration = matches!(
        spec.quality,
        CompressionQuality::TargetSizeMb(_) | CompressionQuality::TargetPercent(_)
    );
    let probe = probe_media(binaries, &spec.input_path, needs_duration, spec.encoder == "auto", cancel)
        .unwrap_or_default();
    if cancel.is_cancelled() {
        return Err(YtdlError::Cancelled);
    }
    let mut duration_secs = probe.duration();
    let resolved_encoder = resolve_auto_encoder(&spec.encoder, &probe.codec());

    let output_path = generate_output_path(spec);
    let parent = output_path.parent().filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let parent = std::path::absolute(parent)?;
    // Use a private staging directory on the destination volume. An interrupted
    // conversion must not leave a partial result or replace an existing file.
    let staging = tempfile::Builder::new().prefix(".yt-compress-").tempdir_in(parent)?;
    let mut staged = staging.path().join("output");
    if let Some(ext) = output_path.extension() {
        staged.set_extension(ext);
    }
    let args = build_ffmpeg_args(spec, &resolved_encoder, duration_secs, &staged);

    if let Some(log) = logs {
        log.push(LogLevel::Info, "ffmpeg", "Starting compression");
    }

    let mut command = new_command(ffmpeg);
    command.args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = cancel.spawn(&mut command).map_err(|error| process_error(cancel, error))?;
    let result = stream_output(&mut child, true, |_, line| {
        if cancel.is_cancelled() {
            return false;
        }
        if let Some(event) = parse_ffmpeg_progress_line(line, &mut duration_secs) {
            on_progress(event);
        }
        true
    });
    if cancel.is_cancelled() {
        return Err(YtdlError::Cancelled);
    }
    let (status, stderr_text) = result?;

    if !status.success() {
        let msg = stderr_text.trim();
        if let Some(log) = logs && !msg.is_empty() {
            log.push(LogLevel::Error, "ffmpeg", msg);
        }
        return Err(YtdlError::ProcessFailed(if msg.is_empty() {
            format!("FFmpeg exited with status {status}")
        } else {
            msg.to_string()
        }));
    }

    persist_compressed_output(tempfile::TempPath::try_from_path(staged)?, &output_path, cancel)
}

fn persist_compressed_output(
    mut staged: tempfile::TempPath,
    candidate: &Path,
    cancel: &CancelHandle,
) -> Result<PathBuf, YtdlError> {
    for number in 1..=10_000 {
        if cancel.is_cancelled() {
            return Err(YtdlError::Cancelled);
        }
        let target = if number == 1 {
            candidate.to_path_buf()
        } else {
            let mut filename = candidate.file_stem().unwrap_or_default().to_owned();
            filename.push(format!(" ({number})"));
            if let Some(extension) = candidate.extension() {
                filename.push(".");
                filename.push(extension);
            }
            candidate.with_file_name(filename)
        };
        match staged.persist_noclobber(&target) {
            Ok(()) => return Ok(target),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                staged = error.path;
            }
            Err(error) => {
                return Err(YtdlError::ProcessFailed(format!(
                    "Could not save compressed output: {}", error.error
                )));
            }
        }
    }
    Err(YtdlError::ProcessFailed("No unique filename available for compressed output".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_crf_and_target_bitrates() {
        assert_eq!(compute_crf(&CompressionQuality::Small, "x264"), "28");
        assert_eq!(compute_crf(&CompressionQuality::Small, "hevc_nvenc"), "32");
        assert_eq!(compute_crf(&CompressionQuality::Balanced, "x265"), "28");
        assert_eq!(compute_crf(&CompressionQuality::CustomCrf(12), "x264"), "18");

        let plan = compute_target_bitrates(&CompressionQuality::TargetSizeMb(10.0), 100.0, 50_000_000);
        assert!(plan.video_bps.is_some());
        assert_eq!(plan.audio_bps, 128_000);

        let tight = compute_target_bitrates(&CompressionQuality::TargetPercent(5.0), 200.0, 2_000_000);
        assert!(tight.video_bps.unwrap_or(0) >= 50_000);
        assert!(tight.audio_bps >= 32_000);
    }

    #[test]
    fn guards_overwrite_on_output_path_and_handles_no_video() {
        let spec = CompressionSpec {
            input_path: PathBuf::from("C:\\Videos\\clip.mp4"),
            input_size_bytes: 10_000_000,
            encoder: "x264".into(),
            speed: "medium".into(),
            quality: CompressionQuality::Balanced,
            audio_format: "copy".into(),
            extension: "unchanged".into(),
            custom_output_dir: None,
            output_suffix: String::new(),
        };
        assert_eq!(
            generate_output_path(&spec),
            PathBuf::from("C:\\Videos\\clip_compressed.mp4")
        );

        let audio_only = CompressionSpec {
            extension: "no-video".into(),
            audio_format: "mp3".into(),
            output_suffix: "_audio".into(),
            ..spec
        };
        assert_eq!(
            generate_output_path(&audio_only),
            PathBuf::from("C:\\Videos\\clip_audio.mp3")
        );
    }

    #[test]
    fn builds_ffmpeg_args_and_parses_progress_lines() {
        let spec = CompressionSpec {
            input_path: PathBuf::from("clip.mp4"),
            input_size_bytes: 20_000_000,
            encoder: "nvenc".into(),
            speed: "slow".into(),
            quality: CompressionQuality::High,
            audio_format: "aac".into(),
            extension: "mp4".into(),
            custom_output_dir: None,
            output_suffix: "_compressed".into(),
        };
        let args = build_ffmpeg_args(&spec, "nvenc", None, Path::new("clip_compressed.mp4"));
        assert!(args.contains(&"h264_nvenc".to_string()));
        assert!(args.contains(&"p5".to_string()));
        assert!(args.contains(&"-cq".to_string()));
        assert!(args.contains(&"18".to_string()));
        assert!(args.contains(&"aac".to_string()));

        let mut dur = None;
        assert!(parse_ffmpeg_progress_line("  Duration: 00:02:00.00, start: 0.0", &mut dur).is_none());
        assert_eq!(dur, Some(120.0));
        let ev = parse_ffmpeg_progress_line("frame= 90 fps=30 time=00:00:30.00 speed=2.5x", &mut dur)
            .expect("progress event");
        assert_eq!(ev.percent, Some(25.0));
        assert_eq!(ev.speed.as_deref(), Some("2.5x"));
    }
    #[test]
    fn completed_outputs_never_replace_existing_files() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let candidate = folder.path().join("clip_compressed.mp4");
        std::fs::write(&candidate, b"existing")?;
        for (contents, name) in [(b"first", "clip_compressed (2).mp4"), (b"other", "clip_compressed (3).mp4")] {
            let staged = tempfile::NamedTempFile::new_in(folder.path())?.into_temp_path();
            std::fs::write(&staged, contents)?;
            let output = persist_compressed_output(staged, &candidate, &CancelHandle::new())?;
            assert_eq!(output, folder.path().join(name));
            assert_eq!(std::fs::read(output)?, contents);
        }
        let cancelled = CancelHandle::new();
        cancelled.cancel();
        let staged = tempfile::NamedTempFile::new_in(folder.path())?.into_temp_path();
        assert!(matches!(persist_compressed_output(staged, &candidate, &cancelled), Err(YtdlError::Cancelled)));
        assert_eq!(std::fs::read(candidate)?, b"existing");
        assert_eq!(folder.path().read_dir()?.count(), 3);
        Ok(())
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe on PATH"]
    fn ffmpeg_round_trip_preserves_two_same_stem_inputs_and_outputs() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let bins = BinaryPaths {
            ffmpeg: Some(PathBuf::from("ffmpeg")),
            ffprobe: Some(PathBuf::from("ffprobe")),
            ..Default::default()
        };
        for (container, dimensions, expected) in [
            ("mp4", "32x32", "clip_compressed.mp4"),
            ("mkv", "64x64", "clip_compressed (2).mp4"),
        ] {
            let input_path = folder.path().join(format!("clip.{container}"));
            let status = new_command(Path::new("ffmpeg"))
                .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
                .arg(format!("color=size={dimensions}:rate=5"))
                .args(["-t", "1", "-c:v", "libx264"])
                .arg(&input_path)
                .status()?;
            assert!(status.success());
            let spec = CompressionSpec {
                input_size_bytes: std::fs::metadata(&input_path)?.len(),
                input_path,
                encoder: "auto".into(),
                speed: "medium".into(),
                quality: CompressionQuality::TargetSizeMb(1.0),
                audio_format: "copy".into(),
                extension: "mp4".into(),
                custom_output_dir: None,
                output_suffix: "_compressed".into(),
            };
            let output = compress_file(&bins, &spec, &CancelHandle::new(), None, |_| {})?;
            assert_eq!(output, folder.path().join(expected));
            // Exercise the combined codec/duration probe and read both outputs.
            let probe = probe_media(&bins, &output, true, true, &CancelHandle::new()).expect("ffprobe output");
            assert_eq!(probe.codec(), "h264");
            assert!((probe.duration().expect("duration") - 1.0).abs() < 0.25);
            let video_size = new_command(Path::new("ffprobe"))
                .args(["-v", "error", "-select_streams", "v:0", "-show_entries",
                    "stream=width,height", "-of", "csv=p=0:s=x"])
                .arg(&output)
                .output()?;
            assert!(video_size.status.success());
            assert_eq!(String::from_utf8_lossy(&video_size.stdout).trim(), dimensions);
        }
        assert_eq!(folder.path().read_dir()?.count(), 4);
        Ok(())
    }

}
