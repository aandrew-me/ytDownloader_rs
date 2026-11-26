//! Formatting and media helper functions ported from `src/utils.js`.

/// Formats a byte count into a human-readable string (e.g. `"1.5 MB"`).
pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    const SIZES: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let bytes_f = bytes as f64;
    let idx = ((bytes_f.ln() / 1024_f64.ln()).floor() as usize).min(SIZES.len() - 1);
    let value = bytes_f / 1024_f64.powi(idx as i32);
    let rounded = (value * 100.0).round() / 100.0;
    format!("{rounded} {}", SIZES[idx])
}

/// Formats seconds into `H:MM:SS` or `MM:SS`.
pub fn format_time(duration: Option<f64>) -> String {
    let Some(seconds) = duration else {
        return String::new();
    };
    if !seconds.is_finite() || seconds < 0.0 {
        return "00:00".to_string();
    }
    let total = seconds as u64;
    let hrs = total / 3600;
    let mins = (total % 3600) / 60;
    let secs = total % 60;
    if hrs > 0 {
        format!("{hrs}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Converts `HH:MM:SS`, `MM:SS`, or `SS` (with optional decimals) into seconds.
pub fn time_to_seconds(time_str: &str) -> f64 {
    let trimmed = time_str.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    let parts: Vec<f64> = trimmed
        .split(':')
        .map(|p| p.parse::<f64>().unwrap_or(0.0))
        .collect();
    match parts.as_slice() {
        [h, m, s] => h * 3600.0 + m * 60.0 + s,
        [m, s] => m * 60.0 + s,
        [s] => *s,
        _ => 0.0,
    }
}

/// Maps raw yt-dlp video codec strings into friendly display names.
pub fn format_video_codec(codec: Option<&str>) -> String {
    let Some(codec) = codec else {
        return String::new();
    };
    if codec.is_empty() || codec == "none" {
        return String::new();
    }
    let lower = codec.to_ascii_lowercase();
    if lower.starts_with("avc1") || lower.starts_with("avc") || lower.starts_with("h264") {
        "H.264".to_string()
    } else if lower.starts_with("av01") || lower.starts_with("av1") {
        "AV1".to_string()
    } else if lower.starts_with("vp9") || lower.starts_with("vp09") {
        "VP9".to_string()
    } else if lower.starts_with("vp8") || lower.starts_with("vp08") {
        "VP8".to_string()
    } else if lower.starts_with("hev1")
        || lower.starts_with("hvc1")
        || lower.starts_with("hevc")
        || lower.starts_with("h265")
    {
        "H.265".to_string()
    } else if lower.starts_with("mp4v") {
        "MPEG-4".to_string()
    } else if lower.starts_with("prores") {
        "ProRes".to_string()
    } else if lower.starts_with("theora") {
        "Theora".to_string()
    } else {
        codec.split('.').next().unwrap_or(codec).to_string()
    }
}

/// Builds a yt-dlp format filter expression for the preferred video codec.
pub fn build_codec_filter(preferred_codec: Option<&str>) -> String {
    let codec = preferred_codec.filter(|c| !c.is_empty()).unwrap_or("avc1");
    if codec == "vp9" {
        "[vcodec~='(?i)^vp0?9']".to_string()
    } else {
        format!("[vcodec^={codec}]")
    }
}

/// Formats a bitrate in kbps into `"2500 kbps"`.
pub fn format_bitrate(bitrate: Option<f64>) -> String {
    let Some(num) = bitrate else {
        return String::new();
    };
    if !num.is_finite() || num <= 0.0 {
        return String::new();
    }
    format!("{} kbps", num.round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_video_codecs() {
        assert_eq!(format_video_codec(Some("avc1.640028")), "H.264");
        assert_eq!(format_video_codec(Some("avc3.640028")), "H.264");
        assert_eq!(format_video_codec(Some("av01.0.08M.08")), "AV1");
        assert_eq!(format_video_codec(Some("vp09.00.51.08")), "VP9");
        assert_eq!(format_video_codec(Some("vp08")), "VP8");
        assert_eq!(format_video_codec(Some("hev1.1.6.L93.B0")), "H.265");
        assert_eq!(format_video_codec(Some("mp4v.20.3")), "MPEG-4");
        assert_eq!(format_video_codec(Some("prores")), "ProRes");
        assert_eq!(format_video_codec(Some("theora")), "Theora");
        assert_eq!(format_video_codec(None), "");
        assert_eq!(format_video_codec(Some("none")), "");
        assert_eq!(format_video_codec(Some("custom_codec.123")), "custom_codec");
    }

    #[test]
    fn builds_codec_filters() {
        assert_eq!(build_codec_filter(Some("vp9")), "[vcodec~='(?i)^vp0?9']");
        assert_eq!(build_codec_filter(Some("avc1")), "[vcodec^=avc1]");
        assert_eq!(build_codec_filter(None), "[vcodec^=avc1]");
        assert_eq!(build_codec_filter(Some("")), "[vcodec^=avc1]");
    }

    #[test]
    fn parses_time_strings() {
        assert_eq!(time_to_seconds("01:23:45"), 5025.0);
        assert_eq!(time_to_seconds("10:20"), 620.0);
        assert_eq!(time_to_seconds("45"), 45.0);
        assert!((time_to_seconds("00:00:01.92") - 1.92).abs() < 1e-6);
        assert_eq!(time_to_seconds(""), 0.0);
    }

    #[test]
    fn formats_bytes_and_times() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_time(Some(90.0)), "01:30");
        assert_eq!(format_time(Some(3661.0)), "1:01:01");
    }
}
