//! Format selection and audio ranking ported from `src/renderer.js`.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use crate::utils::{format_bitrate, format_video_codec};

pub(crate) fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn deserialize_subtitle_map<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, Vec<SubtitleTrack>>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<BTreeMap<String, Option<Vec<SubtitleTrack>>>>::deserialize(deserializer)?;
    Ok(raw
        .unwrap_or_default()
        .into_iter()
        .map(|(k, v)| (k, v.unwrap_or_default()))
        .collect())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChapterInfo {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub start_time: Option<f64>,
    #[serde(default)]
    pub end_time: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubtitleTrack {
    #[serde(default)]
    pub ext: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaFormat {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub format_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub ext: String,
    #[serde(default)]
    pub vcodec: Option<String>,
    #[serde(default)]
    pub acodec: Option<String>,
    #[serde(default)]
    pub video_ext: Option<String>,
    #[serde(default)]
    pub audio_ext: Option<String>,
    #[serde(default)]
    pub format_note: Option<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub fps: Option<f64>,
    #[serde(default)]
    pub filesize: Option<u64>,
    #[serde(default)]
    pub filesize_approx: Option<u64>,
    #[serde(default)]
    pub tbr: Option<f64>,
    #[serde(default)]
    pub vbr: Option<f64>,
    #[serde(default)]
    pub abr: Option<f64>,
    #[serde(default)]
    pub asr: Option<u32>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub language_preference: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoMetadata {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub title: String,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub uploader: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub is_live: Option<bool>,
    #[serde(default)]
    pub live_status: Option<String>,
    #[serde(default)]
    pub extractor_key: Option<String>,
    #[serde(default)]
    pub webpage_url: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub formats: Vec<MediaFormat>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub chapters: Vec<ChapterInfo>,
    #[serde(default, deserialize_with = "deserialize_subtitle_map")]
    pub subtitles: BTreeMap<String, Vec<SubtitleTrack>>,
    #[serde(default, deserialize_with = "deserialize_subtitle_map")]
    pub automatic_captions: BTreeMap<String, Vec<SubtitleTrack>>,
}

impl MediaFormat {
    pub fn has_audio(&self) -> bool {
        self.acodec.as_deref() != Some("none")
    }

    pub fn has_video(&self) -> bool {
        self.video_ext.as_deref() != Some("none") && self.vcodec.as_deref() != Some("none")
    }

    pub fn is_audio_only(&self) -> bool {
        self.has_audio()
            && (self.vcodec.as_deref() == Some("none") || self.video_ext.as_deref() == Some("none"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFormatOption {
    pub format_id: String,
    pub ext: String,
    pub height: u32,
    pub vcodec: String,
    pub has_audio: bool,
    pub label: String,
    /// Value encoded in the original `format_id|ext|height|vcodec|hasAudio/noAudio` shape.
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFormatOption {
    pub format_id: String,
    pub ext: String,
    pub label: String,
    /// Value encoded as `format_id|ext` (or `none|none` for No Audio).
    pub value: String,
}

#[derive(Debug, Clone, Default)]
pub struct FormatSelection {
    pub video_options: Vec<VideoFormatOption>,
    pub default_video_index: Option<usize>,
    pub audio_options: Vec<AudioFormatOption>,
    pub default_audio_index: Option<usize>,
    pub audio_for_video_options: Vec<AudioFormatOption>,
    pub default_audio_for_video_index: Option<usize>,
}

fn format_display_size(format: &MediaFormat, duration: Option<f64>) -> String {
    let (size_mb, is_approx) = if let Some(bytes) = format.filesize.filter(|&b| b > 0) {
        (Some(bytes as f64 / 1_000_000.0), false)
    } else if let Some(bytes) = format.filesize_approx.filter(|&b| b > 0) {
        (Some(bytes as f64 / 1_000_000.0), true)
    } else if let (Some(dur), Some(tbr)) = (duration.filter(|&d| d > 0.0), format.tbr.filter(|&t| t > 0.0)) {
        (Some((dur * tbr) / 8192.0), true)
    } else {
        (None, false)
    };

    match size_mb {
        Some(mb) => format!("{}{mb:.2} MB", if is_approx { "~" } else { "" }),
        None => "Unknown size".to_string(),
    }
}

/// Scores audio-only formats for default selection (original language > codec > bitrate).
pub fn score_audio(format: &MediaFormat, preferred_ext: &str) -> f64 {
    let mut score = 0.0;
    let note = format.format_note.as_deref().unwrap_or("").to_ascii_lowercase();
    let lang = format.language.as_deref().unwrap_or("").to_ascii_lowercase();
    let raw_ext = format.ext.as_str();
    let ext = if raw_ext == "webm" { "opus" } else { raw_ext }.to_ascii_lowercase();

    let is_original = note.contains("original")
        || note.contains("(default)")
        || lang == "orig"
        || lang == "default"
        || format.language_preference.is_some_and(|p| p > 0);
    let is_dubbed = note.contains("dubbed")
        || format.language_preference.is_some_and(|p| p < 0);

    if is_original {
        score += 100_000.0;
    } else if !is_dubbed {
        score += 50_000.0;
    }

    if !preferred_ext.is_empty() {
        let clean_pref = preferred_ext.to_ascii_lowercase();
        if ext == clean_pref || raw_ext.eq_ignore_ascii_case(&clean_pref) {
            score += 5000.0;
        }
    }

    let bitrate = format.abr.or(format.tbr).unwrap_or(0.0);
    score += bitrate * 10.0;

    if note.contains("medium") {
        score += 300.0;
    } else if note.contains("high") {
        score += 500.0;
    } else if note.contains("low") {
        score += 100.0;
    } else if note.contains("ultralow") {
        score += 50.0;
    }

    if let Some(asr) = format.asr {
        score += (asr as f64 / 1000.0).round();
    }

    score
}

/// Builds video, standalone-audio, and audio-for-video dropdown options with smart defaults.
pub fn build_format_selection(
    meta: &VideoMetadata,
    preferred_height: u32,
    preferred_codec: &str,
    preferred_audio_ext: &str,
    show_more_formats: bool,
) -> FormatSelection {
    let formats = &meta.formats;

    let audio_pref = if preferred_audio_ext.eq_ignore_ascii_case("opus")
        || preferred_audio_ext.eq_ignore_ascii_case("webm")
    {
        "opus"
    } else {
        "m4a"
    };
    let best_audio_id = formats
        .iter()
        .filter(|f| f.is_audio_only() && (show_more_formats || f.ext != "webm"))
        .max_by(|a, b| {
            score_audio(a, audio_pref)
                .partial_cmp(&score_audio(b, audio_pref))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|f| f.format_id.as_str());

    let mut video_options = Vec::new();
    let mut audio_options = Vec::new();
    let mut best_video_rank = None;
    let mut default_video_index = None;
    let mut default_audio_index = None;

    for format in formats {
        let display_size = format_display_size(format, meta.duration);

        if format.has_video() {
            let vc = format.vcodec.as_deref().unwrap_or("");
            if !show_more_formats && (format.ext == "webm" || vc.starts_with("vp")) {
                continue;
            }

            let has_audio = format.has_audio();
            let height = format.height.unwrap_or(0);
            // The same quality setting applies to portrait and landscape video.
            let resolution = format
                .width
                .filter(|&width| width > 0)
                .unwrap_or(height)
                .min(height);
            let rank = (
                resolution > 0 && resolution <= preferred_height,
                !preferred_codec.is_empty() && vc.starts_with(preferred_codec),
                resolution,
            );
            if best_video_rank.is_none_or(|best| rank > best) {
                best_video_rank = Some(rank);
                default_video_index = Some(video_options.len());
            }

            let fps_suffix = if format.fps.is_some_and(|fps| (fps - 60.0).abs() < 0.5) {
                "60"
            } else {
                ""
            };
            let quality = if resolution > 0 {
                format!("{resolution}p{fps_suffix}")
            } else {
                "???p".to_string()
            };
            let vcodec_text = format_video_codec(format.vcodec.as_deref());
            let bitrate_text = format_bitrate(format.vbr.or(format.tbr));
            let audio_tag = if has_audio {
                match format.language.as_deref().filter(|l| !l.is_empty()) {
                    Some(lang) => format!(" • 🔊 {lang}"),
                    None => " • 🔊".to_string(),
                }
            } else {
                String::new()
            };

            let label = if show_more_formats {
                format!("{quality} • {} • {vcodec_text} • {bitrate_text} • {display_size}{audio_tag}", format.ext)
                    .replace(" •  • ", " • ")
            } else {
                format!("{quality} • {} • {display_size}{audio_tag}", format.ext)
            };

            let value = format!(
                "{}|{}|{height}|{vc}|{}",
                format.format_id,
                format.ext,
                if has_audio { "hasAudio" } else { "noAudio" }
            );

            video_options.push(VideoFormatOption {
                format_id: format.format_id.clone(),
                ext: format.ext.clone(),
                height,
                vcodec: vc.to_string(),
                has_audio,
                label,
                value,
            });
        } else if format.is_audio_only() {
            if !show_more_formats && format.ext == "webm" {
                continue;
            }

            let audio_ext = if format.ext == "webm" {
                "opus".to_string()
            } else {
                format.ext.clone()
            };
            let note = format
                .format_note
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Unknown quality");
            let lang_suffix = format
                .language
                .as_deref()
                .filter(|l| !l.is_empty())
                .map(|l| format!(" ({l})"))
                .unwrap_or_default();

            if best_audio_id == Some(format.format_id.as_str()) {
                default_audio_index = Some(audio_options.len());
            }

            audio_options.push(AudioFormatOption {
                format_id: format.format_id.clone(),
                ext: audio_ext.clone(),
                label: format!("{note}{lang_suffix} • {audio_ext} • {display_size}"),
                value: format!("{}|{audio_ext}", format.format_id),
            });
        }
    }

    let mut audio_for_video_options = audio_options.clone();
    let no_audio_idx = audio_for_video_options.len();
    audio_for_video_options.push(AudioFormatOption {
        format_id: "none".to_string(),
        ext: "none".to_string(),
        label: "No Audio".to_string(),
        value: "none|none".to_string(),
    });
    let default_audio_for_video_index = match default_video_index {
        Some(i) if !video_options[i].has_audio => default_audio_index.or(Some(no_audio_idx)),
        _ => Some(no_audio_idx),
    };

    FormatSelection {
        video_options,
        default_video_index,
        audio_options,
        default_audio_index,
        audio_for_video_options,
        default_audio_for_video_index,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleOption {
    pub key: String,
    pub label: String,
    pub is_manual: bool,
}

/// Builds sorted subtitle options, badge count, and preferred default index.
pub fn build_subtitle_options(meta: &VideoMetadata) -> (Vec<SubtitleOption>, usize, Option<usize>) {
    let manual = &meta.subtitles;
    let auto = &meta.automatic_captions;
    if manual.is_empty() && auto.is_empty() {
        return (Vec::new(), 0, None);
    }

    let mut all_keys: Vec<&String> = manual.keys().collect();
    for k in auto.keys() {
        if !manual.contains_key(k) {
            all_keys.push(k);
        }
    }

    let mut options: Vec<SubtitleOption> = all_keys
        .into_iter()
        .map(|key| {
            let is_manual = manual.contains_key(key);
            let raw_name = manual
                .get(key)
                .and_then(|v| v.first())
                .and_then(|t| t.name.as_deref())
                .or_else(|| {
                    auto.get(key)
                        .and_then(|v| v.first())
                        .and_then(|t| t.name.as_deref())
                })
                .filter(|s| !s.is_empty());

            let mut label = raw_name.unwrap_or(key).to_string();
            if !is_manual && !label.to_ascii_lowercase().contains("auto") {
                label.push_str(" (auto)");
            }
            SubtitleOption {
                key: key.clone(),
                label,
                is_manual,
            }
        })
        .collect();

    options.sort_by(|a, b| {
        b.is_manual
            .cmp(&a.is_manual)
            .then_with(|| a.label.cmp(&b.label))
    });

    let badge_count = if !manual.is_empty() {
        manual.len()
    } else {
        options.len()
    };

    if !manual.is_empty() {
        let all_label = if manual.len() > 1 {
            format!("All Subtitles ({})", manual.len())
        } else {
            "All Subtitles".to_string()
        };
        options.insert(
            0,
            SubtitleOption {
                key: "all".to_string(),
                label: all_label,
                is_manual: true,
            },
        );
    }

    let default_idx = options
        .iter()
        .position(|o| o.key == "en" && o.is_manual)
        .or_else(|| {
            options
                .iter()
                .position(|o| o.key.starts_with("en") && o.is_manual)
        })
        .or_else(|| options.iter().position(|o| o.key == "en"))
        .or_else(|| options.iter().position(|o| o.key != "all" && o.is_manual))
        .or_else(|| (!options.is_empty()).then_some(0));

    (options, badge_count, default_idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_preferred_1080_avc_and_original_m4a() {
        let meta = VideoMetadata {
            id: "abc".into(),
            title: "Sample".into(),
            duration: Some(100.0),
            formats: vec![
                MediaFormat {
                    format_id: "137".into(),
                    ext: "mp4".into(),
                    vcodec: Some("avc1.640028".into()),
                    acodec: Some("none".into()),
                    video_ext: Some("mp4".into()),
                    height: Some(1080),
                    fps: Some(30.0),
                    filesize: Some(50_000_000),
                    ..Default::default()
                },
                MediaFormat {
                    format_id: "140".into(),
                    ext: "m4a".into(),
                    vcodec: Some("none".into()),
                    acodec: Some("mp4a.40.2".into()),
                    video_ext: Some("none".into()),
                    format_note: Some("medium (default)".into()),
                    abr: Some(128.0),
                    ..Default::default()
                },
                MediaFormat {
                    format_id: "140-dub".into(),
                    ext: "m4a".into(),
                    vcodec: Some("none".into()),
                    acodec: Some("mp4a.40.2".into()),
                    video_ext: Some("none".into()),
                    format_note: Some("dubbed".into()),
                    abr: Some(192.0),
                    language_preference: Some(-1),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let sel = build_format_selection(&meta, 1080, "avc1", "m4a", false);
        assert_eq!(sel.video_options.len(), 1);
        assert_eq!(sel.default_video_index, Some(0));
        assert_eq!(sel.audio_options.len(), 2);
        assert_eq!(sel.default_audio_index, Some(0));
        assert_eq!(sel.default_audio_for_video_index, Some(0));
    }

    #[test]
    fn prefers_avc_and_original_m4a_for_portrait_video() {
        let mut meta: VideoMetadata = serde_json::from_str(
            r#"{"formats": [
                {"format_id": "135", "ext": "mp4", "width": 480, "height": 854, "vcodec": "avc1.4D401F", "acodec": "none"},
                {"format_id": "788", "ext": "mp4", "width": 608, "height": 1080, "vcodec": "av01.0.04M.08", "acodec": "none"},
                {"format_id": "137", "ext": "mp4", "width": 1080, "height": 1920, "vcodec": "avc1.640028", "acodec": "none"},
                {"format_id": "399", "ext": "mp4", "width": 1080, "height": 1920, "vcodec": "av01.0.08M.08", "acodec": "none"},
                {"format_id": "140-1", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "format_note": "original (default)", "abr": 130.0},
                {"format_id": "251-1", "ext": "webm", "vcodec": "none", "acodec": "opus", "format_note": "original (default)", "abr": 142.0}
            ]}"#,
        )
        .expect("format fixture");

        let selection = build_format_selection(&meta, 1080, "avc1", "m4a", true);
        assert_eq!(
            selection
                .default_video_index
                .map(|i| selection.video_options[i].format_id.as_str()),
            Some("137")
        );
        assert_eq!(
            selection
                .default_audio_for_video_index
                .map(|i| selection.audio_for_video_options[i].format_id.as_str()),
            Some("140-1")
        );

        meta.formats.remove(2);
        let selection = build_format_selection(&meta, 1080, "avc1", "m4a", true);
        assert_eq!(
            selection
                .default_video_index
                .map(|i| selection.video_options[i].format_id.as_str()),
            Some("135")
        );

        meta.formats.remove(0);
        let selection = build_format_selection(&meta, 1080, "avc1", "m4a", true);
        assert_eq!(
            selection
                .default_video_index
                .map(|i| selection.video_options[i].format_id.as_str()),
            Some("399")
        );
        assert_eq!(
            selection
                .default_audio_for_video_index
                .map(|i| selection.audio_for_video_options[i].ext.as_str()),
            Some("m4a")
        );
    }

    #[test]
    fn tolerates_explicit_null_sequences_and_maps_in_ytdlp_json() {
        let json = r#"{
            "id": null,
            "title": "Null Fields Video",
            "formats": [{"format_id": null, "ext": null}],
            "chapters": null,
            "subtitles": null,
            "automatic_captions": {"en": null}
        }"#;
        let meta: VideoMetadata = serde_json::from_str(json).expect("parses null fields");
        assert_eq!(meta.title, "Null Fields Video");
        assert!(meta.chapters.is_empty());
        assert!(meta.subtitles.is_empty());
        assert_eq!(meta.automatic_captions.get("en").map(Vec::len), Some(0));
        assert_eq!(meta.formats.len(), 1);
    }
}
