//! Video Compressor view (`html/index.html` `#view-compressor` & `src/compressor.js` equivalent).

use std::path::PathBuf;
#[cfg(windows)]
use std::process::Command;

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{Select, SelectItem, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    Disableable as _, Icon, IconName, IndexPath, Sizable as _, Size, StyledExt as _,
    WindowExt as _, v_flex,
};
use gpui_kit::{
    Anchor, App, AppContext as _, ClipboardItem, Context, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div,
    prelude::FluentBuilder as _, px, rgb,
};
use ytdownloader_core::compressor::{
    CompressionQuality, CompressionSpec, HardwareEncoders, compress_file, probe_hardware_encoders,
};
use ytdownloader_core::i18n::Translations;
use ytdownloader_core::logs::{LogBuffer, LogLevel};
use ytdownloader_core::utils::format_bytes;
use ytdownloader_core::ytdlp::{CancelHandle, YtdlError, reveal_in_file_manager};

use crate::app_state::{AppState, h_flex_dir};
use crate::progress_bar::ProgressBar;
use crate::worker_progress::{ProgressThrottle, WORKER_CHANNEL_CAPACITY};
use crate::smooth_scroll::{AutoScroll, SmoothScrollElement as _, reveal_child};
use crate::themes::{ThemePalette, active_palette_or, hsla};

#[derive(Clone)]
struct SelectOpt {
    title: SharedString,
    value: String,
}

impl SelectItem for SelectOpt {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .child(self.title())
            .child(crate::app_state::select_option_cursor())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QualityPresetKind {
    Small,
    Balanced,
    High,
    Custom,
    TargetSize,
    TargetPercent,
}

#[derive(Clone)]
struct SelectedFile {
    path: PathBuf,
    name: String,
    size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CompressStatus {
    Queued,
    Running,
    Completed(PathBuf),
    Cancelled,
    Failed(String),
}

#[derive(Clone)]
struct CompressionJobRow {
    filename: String,
    percent: f32,
    status_text: String,
    status: CompressStatus,
    show_error_details: bool,
}

pub struct CompressorView {
    state: Entity<AppState>,
    files: Vec<SelectedFile>,
    quality_preset: QualityPresetKind,
    crf_value: u8,
    crf_slider: Entity<SliderState>,
    target_size_input: Entity<InputState>,
    target_percent_input: Entity<InputState>,
    advanced_open: bool,

    format_select: Entity<SelectState<Vec<SelectOpt>>>,
    encoder_select: Entity<SelectState<Vec<SelectOpt>>>,
    speed_select: Entity<SelectState<Vec<SelectOpt>>>,
    audio_select: Entity<SelectState<Vec<SelectOpt>>>,
    suffix_input: Entity<InputState>,

    same_folder: bool,
    custom_output_dir: Option<PathBuf>,

    is_compressing: bool,
    run_epoch: u64,
    active_cancel: Option<CancelHandle>,
    jobs: Vec<CompressionJobRow>,
    scroll_handle: AutoScroll,
    pending_job_reveal: Option<usize>,
    error_message: Option<String>,
    show_error_details: bool,

    _subs: Vec<Subscription>,
}

fn opt(value: &str, title: &str) -> SelectOpt {
    SelectOpt {
        title: SharedString::from(title.to_string()),
        value: value.to_string(),
    }
}

fn make_select(
    items: Vec<SelectOpt>,
    default_val: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SelectState<Vec<SelectOpt>>> {
    let idx = items
        .iter()
        .position(|i| i.value == default_val)
        .or_else(|| (!items.is_empty()).then_some(0))
        .map(|row| IndexPath::default().row(row));
    cx.new(|cx| SelectState::new(items, idx, window, cx))
}

fn encoder_options_for(hw: HardwareEncoders) -> Vec<SelectOpt> {
    let mut items = vec![
        opt("auto", "Auto"),
        opt("x264", "x264 (CPU)"),
        opt("x265", "x265 (CPU HEVC)"),
    ];
    if hw.qsv {
        items.push(opt("qsv", "x264 (Intel QSV)"));
    }
    if hw.hevc_qsv {
        items.push(opt("hevc_qsv", "x265 (Intel QSV)"));
    }
    if hw.amf {
        items.push(opt("amf", "x264 (AMD AMF)"));
    }
    if hw.hevc_amf {
        items.push(opt("hevc_amf", "x265 (AMD AMF)"));
    }
    if hw.nvenc {
        items.push(opt("nvenc", "x264 (NVIDIA NVENC)"));
    }
    if hw.hevc_nvenc {
        items.push(opt("hevc_nvenc", "x265 (NVIDIA NVENC)"));
    }
    if hw.vaapi {
        items.push(opt("vaapi", "x264 (VA-API)"));
    }
    if hw.hevc_vaapi {
        items.push(opt("hevc_vaapi", "x265 (VA-API)"));
    }
    if hw.videotoolbox {
        items.push(opt("videotoolbox", "x264 (VideoToolbox)"));
    }
    if hw.hevc_videotoolbox {
        items.push(opt("hevc_videotoolbox", "x265 (VideoToolbox)"));
    }
    items.push(opt("copy", "Copy video"));
    items
}

fn probe_gpu_encoders(
    binaries: &ytdownloader_core::binaries::BinaryPaths,
    logs: &LogBuffer,
) -> HardwareEncoders {
    let ffmpeg = probe_hardware_encoders(binaries);
    let mut available = HardwareEncoders::default();
    let mut gpu_info = Vec::<String>::new();
    let ffmpeg_names = [
        (ffmpeg.qsv, "h264_qsv"),
        (ffmpeg.hevc_qsv, "hevc_qsv"),
        (ffmpeg.amf, "h264_amf"),
        (ffmpeg.hevc_amf, "hevc_amf"),
        (ffmpeg.nvenc, "h264_nvenc"),
        (ffmpeg.hevc_nvenc, "hevc_nvenc"),
        (ffmpeg.vaapi, "h264_vaapi"),
        (ffmpeg.hevc_vaapi, "hevc_vaapi"),
        (ffmpeg.videotoolbox, "h264_videotoolbox"),
        (ffmpeg.hevc_videotoolbox, "hevc_videotoolbox"),
    ]
    .into_iter()
    .filter_map(|(found, name)| found.then_some(name))
    .collect::<Vec<_>>();
    logs.push(
        LogLevel::Info,
        "compressor",
        format!(
            "FFmpeg hardware encoders: {}",
            if ffmpeg_names.is_empty() { "none".to_string() } else { ffmpeg_names.join(", ") }
        ),
    );

    #[cfg(target_os = "macos")]
    {
        gpu_info.push("Apple GPU (VideoToolbox selected by platform)".to_string());
        available.videotoolbox = ffmpeg.videotoolbox;
        available.hevc_videotoolbox = ffmpeg.hevc_videotoolbox;
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let output = Command::new("powershell")
            .creation_flags(0x0800_0000)
            .args([
                "-NoProfile",
                "-Command",
                "Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name }",
            ])
            .output();
        let names = output
            .as_ref()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default();
        let lower_names = names.to_ascii_lowercase();
        gpu_info.extend(names.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned));
        if lower_names.contains("nvidia") {
            available.nvenc = ffmpeg.nvenc;
            available.hevc_nvenc = ffmpeg.hevc_nvenc;
        }
        if lower_names.contains("advanced micro devices") || lower_names.contains("amd") {
            available.amf = ffmpeg.amf;
            available.hevc_amf = ffmpeg.hevc_amf;
        }
        if lower_names.contains("intel") {
            available.qsv = ffmpeg.qsv;
            available.hevc_qsv = ffmpeg.hevc_qsv;
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
            let mut seen = std::collections::HashSet::new();
            for entry in entries.flatten() {
                let Ok(vendor) = std::fs::read_to_string(entry.path().join("device/vendor")) else {
                    continue;
                };
                let vendor = vendor.trim();
                if !seen.insert(vendor.to_string()) {
                    continue;
                }
                match vendor {
                    "0x10de" => {
                        gpu_info.push("NVIDIA (PCI vendor 0x10de)".to_string());
                        available.nvenc = ffmpeg.nvenc;
                        available.hevc_nvenc = ffmpeg.hevc_nvenc;
                    }
                    "0x1002" | "0x8086" => {
                        gpu_info.push(format!("{} (PCI vendor {vendor})", if vendor == "0x1002" { "AMD" } else { "Intel" }));
                        available.vaapi = ffmpeg.vaapi;
                        available.hevc_vaapi = ffmpeg.hevc_vaapi;
                    }
                    _ => {}
                }
            }
        }
    }
    logs.push(
        LogLevel::Info,
        "compressor",
        format!(
            "Detected GPUs: {}",
            if gpu_info.is_empty() { "none".to_string() } else { gpu_info.join(", ") }
        ),
    );
    available
}

fn tr_or(tr: &Translations, key: &str, fallback: &str) -> String {
    let val = tr.t(key);
    if val == key {
        fallback.to_string()
    } else {
        val.to_string()
    }
}

fn white() -> Hsla {
    rgb(0xffffff).into()
}

impl CompressorView {
    pub fn has_active_compression(&self) -> bool {
        self.is_compressing
    }

    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let crf_slider = cx.new(|_| {
            SliderState::new()
                .min(18.0)
                .max(51.0)
                .step(1.0)
                .default_value(SliderValue::Single(23.0))
        });

        let target_size_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("25");
            s.set_value("25", window, cx);
            s
        });
        let target_percent_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("50");
            s.set_value("50", window, cx);
            s
        });
        let suffix_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("_compressed");
            s.set_value("_compressed", window, cx);
            s
        });

        let format_select = make_select(
            vec![
                opt("unchanged", "Unchanged"),
                opt("mp4", "MP4"),
                opt("mkv", "MKV"),
                opt("no-video", "No video (Audio only)"),
            ],
            "unchanged",
            window,
            cx,
        );
        let encoder_select = make_select(
            encoder_options_for(HardwareEncoders::default()),
            "auto",
            window,
            cx,
        );
        let speed_select = make_select(
            vec![
                opt("fast", "Fast"),
                opt("medium", "Medium"),
                opt("slow", "Slow"),
            ],
            "medium",
            window,
            cx,
        );
        let audio_select = make_select(
            vec![
                opt("copy", "Unchanged"),
                opt("aac", "AAC"),
                opt("mp3", "MP3"),
            ],
            "copy",
            window,
            cx,
        );

        let crf_sub = cx.subscribe(&crf_slider, |this, _, ev: &SliderEvent, cx| {
            let (SliderEvent::Change(val) | SliderEvent::Release(val)) = ev;
            this.crf_value = (val.start().round() as u8).clamp(18, 51);
            cx.notify();
        });

        let binaries = state.read(cx).binaries.clone();
        let logs = state.read(cx).logs.clone();
        let probe_task = cx
            .background_executor()
            .spawn(async move { probe_gpu_encoders(&binaries, &logs) });
        let win_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let hw = probe_task.await;
            let _ = win_handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |view, cx| {
                    let cur = view
                        .encoder_select
                        .read(cx)
                        .selected_value()
                        .cloned()
                        .unwrap_or_else(|| "auto".into());
                    let items = encoder_options_for(hw);
                    let idx = items
                        .iter()
                        .position(|o| o.value == cur)
                        .unwrap_or(0);
                    view.encoder_select.update(cx, |sel, cx| {
                        sel.set_items(items, window, cx);
                        sel.set_selected_index(Some(IndexPath::default().row(idx)), window, cx);
                    });
                    cx.notify();
                });
            });
        })
        .detach();

        Self {
            state,
            files: Vec::new(),
            quality_preset: QualityPresetKind::Balanced,
            crf_value: 23,
            crf_slider,
            target_size_input,
            target_percent_input,
            advanced_open: false,
            format_select,
            encoder_select,
            speed_select,
            audio_select,
            suffix_input,
            same_folder: true,
            custom_output_dir: None,
            is_compressing: false,
            run_epoch: 0,
            active_cancel: None,
            jobs: Vec::new(),
            scroll_handle: AutoScroll::default(),
            pending_job_reveal: None,
            error_message: None,
            show_error_details: false,
            _subs: vec![crf_sub],
        }
    }

    fn choose_files(&mut self, cx: &mut Context<Self>) {
        if self.is_compressing {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Select Media File(s) to Compress".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let selected: Vec<SelectedFile> = paths
                    .into_iter()
                    .map(|path| {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("file")
                            .to_string();
                        let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                        SelectedFile {
                            path,
                            name,
                            size_bytes,
                        }
                    })
                    .collect();
                if !selected.is_empty() {
                    let _ = this.update(cx, |view, cx| {
                        view.files = selected;
                        view.error_message = None;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn pick_custom_folder(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select Output Folder".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = this.update(cx, |view, cx| {
                    view.custom_output_dir = Some(dir);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn start_compression(&mut self, cx: &mut Context<Self>) {
        if self.is_compressing {
            return;
        }
        if self.files.is_empty() {
            self.error_message = Some("Please select one or more video/audio files first.".into());
            cx.notify();
            return;
        }

        let quality = match self.quality_preset {
            QualityPresetKind::Small => CompressionQuality::Small,
            QualityPresetKind::Balanced => CompressionQuality::Balanced,
            QualityPresetKind::High => CompressionQuality::High,
            QualityPresetKind::Custom => CompressionQuality::CustomCrf(self.crf_value),
            QualityPresetKind::TargetSize => {
                let mb = self
                    .target_size_input
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(25.0)
                    .max(1.0);
                CompressionQuality::TargetSizeMb(mb)
            }
            QualityPresetKind::TargetPercent => {
                let pct = self
                    .target_percent_input
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(50.0)
                    .clamp(1.0, 99.0);
                CompressionQuality::TargetPercent(pct)
            }
        };

        let encoder = self
            .encoder_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "auto".into());
        let speed = self
            .speed_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "medium".into());
        let audio_format = self
            .audio_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "copy".into());
        let extension = self
            .format_select
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_else(|| "unchanged".into());
        let output_suffix = self.suffix_input.read(cx).value().to_string();
        let custom_output_dir = if self.same_folder {
            None
        } else {
            self.custom_output_dir.clone()
        };

        let specs: Vec<CompressionSpec> = self
            .files
            .iter()
            .map(|f| CompressionSpec {
                input_path: f.path.clone(),
                input_size_bytes: f.size_bytes,
                encoder: encoder.clone(),
                speed: speed.clone(),
                quality: quality.clone(),
                audio_format: audio_format.clone(),
                extension: extension.clone(),
                custom_output_dir: custom_output_dir.clone(),
                output_suffix: output_suffix.clone(),
            })
            .collect();

        self.jobs = self
            .files
            .iter()
            .map(|f| CompressionJobRow {
                filename: f.name.clone(),
                percent: 0.0,
                status_text: "Queued".into(),
                status: CompressStatus::Queued,
                show_error_details: false,
            })
            .collect();
        self.is_compressing = true;
        self.pending_job_reveal = None;
        self.run_epoch = self.run_epoch.wrapping_add(1);
        let epoch = self.run_epoch;
        self.error_message = None;
        self.show_error_details = false;
        cx.notify();

        let st = self.state.read(cx);
        let binaries = st.binaries.clone();
        let logs = st.logs.clone();

        cx.spawn(async move |this, cx| {
            for (idx, spec) in specs.into_iter().enumerate() {
                if !this.read_with(cx, |view, _| view.run_epoch == epoch).unwrap_or(false) {
                    return;
                }

                let cancel = CancelHandle::new();
                let _ = this.update(cx, |view, cx| {
                    view.active_cancel = Some(cancel.clone());
                    if let Some(job) = view.jobs.get_mut(idx) {
                        job.status = CompressStatus::Running;
                        job.status_text = "Starting...".into();
                        view.pending_job_reveal = Some(idx);
                    }
                    cx.notify();
                });

                enum Msg {
                    Progress(ytdownloader_core::ytdlp::ProgressEvent),
                    Finished(Result<PathBuf, YtdlError>),
                }

                let (tx, rx) = async_channel::bounded::<Msg>(WORKER_CHANNEL_CAPACITY);
                let bins_c = binaries.clone();
                let logs_c = logs.clone();
                std::thread::spawn(move || {
                    let send = |event| { let _ = tx.send_blocking(Msg::Progress(event)); };
                    let mut throttle = ProgressThrottle::default();
                    let res = compress_file(&bins_c, &spec, &cancel, Some(&logs_c), |event| {
                        throttle.push(event, &send);
                    });
                    throttle.flush(&send);
                    let _ = tx.send_blocking(Msg::Finished(res));
                });

                while let Ok(msg) = rx.recv().await {
                    let mut finished = false;
                    let updated = this.update(cx, |view, cx| {
                        if view.run_epoch != epoch {
                            return false;
                        }
                        let Some(job) = view.jobs.get_mut(idx) else {
                            return false;
                        };
                        match msg {
                            Msg::Progress(ev) => {
                                if let Some(pct) = ev.percent {
                                    job.percent = pct;
                                }
                                let mut parts = Vec::new();
                                if let Some(s) = ev.status {
                                    parts.push(s);
                                }
                                if let Some(sp) = ev.speed {
                                    parts.push(sp);
                                }
                                if !parts.is_empty() {
                                    job.status_text = parts.join(" • ");
                                }
                            }
                            Msg::Finished(res) => {
                                finished = true;
                                view.active_cancel = None;
                                match res {
                                    Ok(out_path) => {
                                        job.percent = 100.0;
                                        job.status_text = format!(
                                            "Saved: {}",
                                            out_path
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .unwrap_or("output")
                                        );
                                        job.status = CompressStatus::Completed(out_path.clone());
                                        view.state.read(cx).logs.push(
                                            LogLevel::Info,
                                            "compressor",
                                            format!("Compressed to {}", out_path.display()),
                                        );
                                    }
                                    Err(YtdlError::Cancelled) => {
                                        job.status_text = "Cancelled".into();
                                        job.status = CompressStatus::Cancelled;
                                    }
                                    Err(err) => {
                                        let msg = err.to_string();
                                        job.status_text = msg.clone();
                                        job.status = CompressStatus::Failed(msg);
                                    }
                                }
                            }
                        }
                        cx.notify();
                        true
                    });
                    if !matches!(updated, Ok(true)) {
                        return;
                    }
                    if finished {
                        break;
                    }
                }
            }

            let _ = this.update(cx, |view, cx| {
                if view.run_epoch != epoch {
                    return;
                }
                view.is_compressing = false;
                view.active_cancel = None;
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_compression(&mut self, cx: &mut Context<Self>) {
        self.run_epoch = self.run_epoch.wrapping_add(1);
        self.is_compressing = false;
        if let Some(cancel) = self.active_cancel.take() {
            cancel.cancel();
        }
        for job in &mut self.jobs {
            if matches!(job.status, CompressStatus::Queued | CompressStatus::Running) {
                job.status = CompressStatus::Cancelled;
                job.status_text = "Cancelled".into();
            }
        }
        cx.notify();
    }

    fn crf_description_key(crf: u8) -> (&'static str, &'static str) {
        if crf <= 20 {
            ("qualityHighDesc", "Excellent detail, larger size")
        } else if crf <= 25 {
            ("qualityBalancedDesc", "Recommended")
        } else if crf <= 28 {
            ("qualitySmallFileDesc", "Decent quality, smaller size")
        } else {
            ("qualityCustomDesc", "Choose exact CRF")
        }
    }

    fn quality_presets(&self, cx: &App) -> [(QualityPresetKind, String, String); 6] {
        let tr = &self.state.read(cx).translations;
        [
            (
                QualityPresetKind::Small,
                tr_or(tr, "qualitySmallFile", "Small File"),
                tr_or(tr, "qualitySmallFileDesc", "Decent quality, smaller size"),
            ),
            (
                QualityPresetKind::Balanced,
                tr_or(tr, "qualityBalanced", "Balanced"),
                tr_or(tr, "qualityBalancedDesc", "Recommended"),
            ),
            (
                QualityPresetKind::High,
                tr_or(tr, "qualityHigh", "High Quality"),
                tr_or(tr, "qualityHighDesc", "Excellent detail, larger size"),
            ),
            (
                QualityPresetKind::Custom,
                tr_or(tr, "qualityCustom", "Custom"),
                tr_or(tr, "qualityCustomDesc", "Choose exact CRF"),
            ),
            (
                QualityPresetKind::TargetSize,
                tr_or(tr, "qualityTargetSize", "Target Size"),
                tr_or(tr, "qualityTargetSizeDesc", "Specify target MB"),
            ),
            (
                QualityPresetKind::TargetPercent,
                tr_or(tr, "qualityTargetPercent", "Target %"),
                tr_or(tr, "qualityTargetPercentDesc", "Compress to % of size"),
            ),
        ]
    }

    fn render_file_controls(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let box_toggle = palette.surface_color(palette.box_toggle);
        let blue = hsla(palette.blue_btn);
        let drag_drop_label = tr_or(
            &self.state.read(cx).translations,
            "dragAndDropFiles",
            "Drag and drop file(s)",
        );
        let choose_files_label =
            tr_or(&self.state.read(cx).translations, "chooseFiles", "Choose File(s)");
        let no_files_label =
            tr_or(&self.state.read(cx).translations, "noFilesSelected", "No files selected");
        let has_files = !self.files.is_empty();

        v_flex()
            .id("comp-drop-zone")
            .w_full()
            .p_7()
            .gap_4()
            .items_center()
            .rounded(px(12.))
            .border_2()
            .border_color(fg.opacity(0.5))
            .bg(box_toggle)
            .on_drop(cx.listener(|this, paths: &gpui_kit::ExternalPaths, _, cx| {
                if this.is_compressing {
                    return;
                }
                let dropped: Vec<SelectedFile> = paths
                    .paths()
                    .iter()
                    .filter(|p| p.is_file())
                    .map(|p| {
                        let name = p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("file")
                            .to_string();
                        let size_bytes = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                        SelectedFile {
                            path: p.clone(),
                            name,
                            size_bytes,
                        }
                    })
                    .collect();
                if !dropped.is_empty() {
                    this.files = dropped;
                    this.error_message = None;
                    cx.notify();
                }
            }))
            .child(div().text_xs().text_color(muted).child(drag_drop_label))
            .child(
                h_flex_dir(cx)
                    .gap_2()
                    .child(
                        Button::new("comp-choose-files")
                            .cursor_pointer()
                            .custom(
                                gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                    .color(blue)
                                    .foreground(white())
                                    .hover(blue.opacity(0.88))
                                    .active(blue.opacity(0.76)),
                            )
                            .when(!self.is_compressing, |b| b.bg(blue))
                            .with_size(Size::Medium)
                            .icon(LucideIcon::Film)
                            .label(choose_files_label)
                            .when(self.is_compressing, |control| {
                                control.disabled(true).cursor_default()
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.choose_files(cx);
                            })),
                    )
                    .when(has_files, |row| {
                        row.child(
                            Button::new("comp-clear-files")
                                .cursor_pointer()
                                .outline()
                                .with_size(Size::Medium)
                                .icon(IconName::Close)
                                .label("Clear")
                                .when(self.is_compressing, |control| {
                                    control.disabled(true).cursor_default()
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.files.clear();
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(!has_files, |box_el| {
                box_el.child(div().text_xs().text_color(muted).child(no_files_label))
            })
            .when(has_files, |box_el| {
                box_el.child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .children(self.files.iter().map(|f| {
                            h_flex_dir(cx)
                                .w_full()
                                .justify_between()
                                .px_3()
                                .py_1p5()
                                .rounded(px(6.))
                                .bg(box_toggle)
                                .text_xs()
                                .child(div().truncate().child(f.name.clone()))
                                .child(div().text_color(muted).child(format_bytes(f.size_bytes)))
                        })),
                )
            })
    }

    fn render_quality_section(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let quality_label =
            tr_or(&self.state.read(cx).translations, "videoQuality", "Video Quality");
        let presets = self.quality_presets(cx);

        v_flex()
            .w_full()
            .px_2()
            .gap_3()
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_lg()
                    .font_semibold()
                    .child(quality_label),
            )
            .child(
                h_flex_dir(cx)
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_stretch()
                    .gap_2p5()
                    .children(presets.iter().take(5).cloned().enumerate().map(
                        |(idx, (kind, label, desc))| {
                            self.render_preset_card(idx, kind, &label, &desc, palette, cx)
                        },
                    )),
            )
            .child(self.render_target_percent_preset(&presets[5], palette, cx))
            .when(self.quality_preset == QualityPresetKind::Custom, |card| {
                card.child(self.render_custom_quality_controls(palette, cx))
            })
            .when(self.quality_preset == QualityPresetKind::TargetSize, |card| {
                card.child(self.render_target_size_controls(palette, cx))
            })
            .when(self.quality_preset == QualityPresetKind::TargetPercent, |card| {
                card.child(self.render_target_percent_controls(palette, cx))
            })
    }

    fn render_preset_card(
        &self,
        idx: usize,
        kind: QualityPresetKind,
        label: &str,
        desc: &str,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let blue = hsla(palette.blue_btn);
        let border = palette.surface_border();
        let box_toggle = palette.surface_color(palette.box_toggle);
        let box_toggle_on = hsla(palette.box_toggle_on);
        let active = self.quality_preset == kind;
        let label = label.to_string();
        let desc = desc.to_string();

        v_flex()
            .id(("comp-preset", idx))
            .test_support()
            .flex_1()
            .min_w(px(140.))
            .min_h(px(88.))
            .overflow_hidden()
            .p_4()
            .gap_1()
            .rounded(px(12.))
            .border_1()
            .border_color(if active { blue } else { border })
            .bg(if active { box_toggle_on } else { box_toggle })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.quality_preset = kind;
                cx.notify();
            }))
            .child(
                div()
                    .id(("comp-preset-label", idx))
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_sm()
                    .font_semibold()
                    .text_color(fg)
                    .child(label),
            )
            .child(
                div()
                    .id(("comp-preset-desc", idx))
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(muted)
                    .child(desc),
            )
    }

    fn render_target_percent_preset(
        &self,
        preset: &(QualityPresetKind, String, String),
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let blue = hsla(palette.blue_btn);
        let border = palette.surface_border();
        let box_toggle = palette.surface_color(palette.box_toggle);
        let box_toggle_on = hsla(palette.box_toggle_on);
        let (kind, label, desc) = preset;
        let kind = *kind;
        let active = self.quality_preset == kind;

        v_flex()
            .id("comp-preset-target-percent")
            .test_support()
            .w_full()
            .min_w_0()
            .min_h(px(72.))
            .overflow_hidden()
            .items_center()
            .justify_center()
            .p_3()
            .gap_1()
            .rounded(px(12.))
            .border_1()
            .border_color(if active { blue } else { border })
            .bg(if active { box_toggle_on } else { box_toggle })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.quality_preset = kind;
                cx.notify();
            }))
            .child(
                div()
                    .id("comp-preset-target-percent-label")
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .text_center()
                    .whitespace_normal()
                    .text_sm()
                    .font_semibold()
                    .text_color(fg)
                    .child(label.clone()),
            )
            .child(
                div()
                    .id("comp-preset-target-percent-desc")
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .text_center()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(muted)
                    .child(desc.clone()),
            )
    }

    fn render_custom_quality_controls(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let box_toggle = palette.surface_color(palette.box_toggle);
        let (key, fallback) = Self::crf_description_key(self.crf_value);
        let crf_desc = tr_or(&self.state.read(cx).translations, key, fallback);

        v_flex()
            .w_full()
            .p_3()
            .gap_2()
            .rounded(px(8.))
            .bg(box_toggle)
            .child(
                h_flex_dir(cx)
                    .w_full()
                    .justify_between()
                    .text_xs()
                    .child(
                        div()
                            .font_semibold()
                            .child(format!("CRF: {}", self.crf_value)),
                    )
                    .child(div().text_color(muted).child(crf_desc)),
            )
            .child(Slider::new(&self.crf_slider).cursor_pointer())
            .child(
                h_flex_dir(cx)
                    .w_full()
                    .justify_between()
                    .text_xs()
                    .text_color(muted)
                    .child("18 (Best)")
                    .child("51 (Smallest)"),
            )
    }

    fn render_target_size_controls(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = tr_or(
            &self.state.read(cx).translations,
            "targetSizeMB",
            "Target Size (MB)",
        );
        target_input_controls(label, &self.target_size_input, palette, cx)
    }

    fn render_target_percent_controls(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = tr_or(
            &self.state.read(cx).translations,
            "targetPercentLabel",
            "Target Percentage (%)",
        );
        target_input_controls(label, &self.target_percent_input, palette, cx)
    }

    fn render_advanced_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let adv_label =
            tr_or(&self.state.read(cx).translations, "advancedSettings", "Advanced Settings");

        v_flex()
            .w_full()
            .px_2()
            .gap_3()
            .child(
                h_flex_dir(cx)
                    .w_full()
                    .items_center()
                    .justify_center()
                    .child(
                        Button::new("comp-adv-toggle")
                            .cursor_pointer()
                            .outline()
                            .with_size(Size::Small)
                            .icon(LucideIcon::SlidersHorizontal)
                            .label(adv_label)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.advanced_open = !this.advanced_open;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                Collapsible::new()
                    .motion_id("comp-adv-panel")
                    .open(self.advanced_open)
                    .w_full()
                    .content(self.render_advanced_fields(cx)),
            )
    }

    fn render_advanced_fields(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let fmt_label = tr_or(&self.state.read(cx).translations, "videoFormat", "Video format");
        let enc_label = tr_or(&self.state.read(cx).translations, "videoEncoder", "Video Encoder");
        let spd_label =
            tr_or(&self.state.read(cx).translations, "compressionSpeed", "Compression Speed");
        let aud_label = tr_or(&self.state.read(cx).translations, "audioFormat", "Audio Format");
        let suffix_label = tr_or(&self.state.read(cx).translations, "outputSuffix", "Output suffix");

        h_flex_dir(cx)
            .w_full()
            .flex_wrap()
            .gap_3()
            .child(select_field(&fmt_label, &self.format_select))
            .child(select_field(&enc_label, &self.encoder_select))
            .child(select_field(&spd_label, &self.speed_select))
            .child(select_field(&aud_label, &self.audio_select))
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(220.))
                    .gap_1p5()
                    .child(div().text_xs().font_semibold().child(suffix_label))
                    .child(Input::new(&self.suffix_input)),
            )
    }

    fn render_output_folder_row(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let box_toggle = palette.surface_color(palette.box_toggle);
        let same_dir_label = tr_or(
            &self.state.read(cx).translations,
            "outputInSameFolder",
            "Output in same folder",
        );
        let custom_dir_label = tr_or(
            &self.state.read(cx).translations,
            "selectCustomFolder",
            "Select custom folder",
        );
        let custom_dir_display = self
            .custom_output_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "No folder selected".to_string());

        h_flex_dir(cx)
            .w_full()
            .p_4()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .rounded(px(10.))
            .bg(box_toggle)
            .child(div().text_xs().font_semibold().child(same_dir_label))
            .when(!self.same_folder, |row| {
                row.child(
                    h_flex_dir(cx)
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("comp-pick-dir")
                                .cursor_pointer()
                                .outline()
                                .with_size(Size::Small)
                                .icon(IconName::FolderOpen)
                                .label(custom_dir_label)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pick_custom_folder(cx);
                                })),
                        )
                        .child(div().text_xs().text_color(muted).child(custom_dir_display)),
                )
            })
            .child(
                Switch::new("comp-same-dir")
                    .cursor_pointer()
                    .checked(self.same_folder)
                    .on_click(cx.listener(|this, val: &bool, _, cx| {
                        this.same_folder = *val;
                        cx.notify();
                    })),
            )
    }

    fn render_error_banner(
        &self,
        msg: &str,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let fg = hsla(palette.text);
        let red = hsla(palette.red_btn);
        let first_line = msg.lines().next().unwrap_or(msg).to_string();
        let err_to_copy = msg.to_string();

        v_flex()
            .id("comp-err-banner")
            .test_support()
            .w_full()
            .p_3()
            .gap_2()
            .rounded(px(8.))
            .border_1()
            .border_color(red)
            .bg(red.opacity(0.1))
            .child(
                h_flex_dir(cx)
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Icon::new(IconName::CircleAlert)
                            .size(px(14.))
                            .text_color(red)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(red)
                            .child(first_line),
                    )
                    .child(self.render_error_banner_actions(&err_to_copy, cx)),
            )
            .child(
                Collapsible::new()
                    .motion_id("comp-err-details-panel")
                    .open(self.show_error_details)
                    .w_full()
                    .content(
                        div()
                            .id("comp-error-details-text")
                            .test_support()
                            .min_w_0()
                            .whitespace_normal()
                            .text_xs()
                            .text_color(fg.opacity(0.75))
                            .child(msg.to_string()),
                    ),
            )
    }

    fn render_error_banner_actions(
        &self,
        err_to_copy: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let copy_label = tr_or(&self.state.read(cx).translations, "copy", "Copy");
        let copied_msg = tr_or(&self.state.read(cx).translations, "copiedText", "Copied!");
        let err_to_copy = err_to_copy.to_string();

        h_flex_dir(cx)
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(
                Button::new("toggle-comp-err-details")
                    .cursor_pointer()
                    .ghost()
                    .with_size(Size::XSmall)
                    .child(
                        h_flex_dir(cx)
                            .items_center()
                            .gap_1()
                            .child("Error Details")
                            .child(
                                Icon::new(if self.show_error_details {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronLeft
                                })
                                .size(px(12.)),
                            ),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_error_details = !this.show_error_details;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("copy-comp-error")
                    .cursor_pointer()
                    .ghost()
                    .with_size(Size::XSmall)
                    .icon(Icon::new(IconName::Copy).size(px(12.)))
                    .label(copy_label)
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(err_to_copy.clone()));
                        window.push_notification(
                            Notification::success(copied_msg.clone())
                                .placement(Anchor::BottomLeft),
                            cx,
                        );
                    }),
            )
            .child(
                Button::new("dismiss-comp-error")
                    .cursor_pointer()
                    .ghost()
                    .with_size(Size::XSmall)
                    .icon(Icon::new(IconName::Close).size(px(12.)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.error_message = None;
                        this.show_error_details = false;
                        cx.notify();
                    })),
            )
    }

    fn render_compression_actions(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let blue = hsla(palette.blue_btn);
        let red = hsla(palette.red_btn);
        let start_label =
            tr_or(&self.state.read(cx).translations, "startCompression", "Start Compression");
        let cancel_label = tr_or(&self.state.read(cx).translations, "cancel", "Cancel");

        h_flex_dir(cx)
            .w_full()
            .justify_center()
            .gap_3()
            .child(
                Button::new("comp-start-btn")
                    .cursor_pointer()
                    .custom(
                        gpui_kit::component::button::ButtonCustomVariant::new(cx)
                            .color(blue)
                            .foreground(white())
                            .hover(blue.opacity(0.88))
                            .active(blue.opacity(0.76)),
                    )
                    .when(!self.is_compressing && !self.files.is_empty(), |b| {
                        b.bg(blue)
                    })
                    .with_size(Size::Medium)
                    .icon(LucideIcon::Minimize2)
                    .label(start_label)
                    .when(self.is_compressing || self.files.is_empty(), |control| {
                        control.disabled(true).cursor_default()
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.start_compression(cx);
                    })),
            )
            .when(self.is_compressing, |row| {
                row.child(
                    Button::new("comp-cancel-btn")
                        .cursor_pointer()
                        .custom(
                            gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                .color(red)
                                .foreground(white())
                                .hover(red.opacity(0.88))
                                .active(red.opacity(0.76)),
                        )
                        .bg(red)
                        .with_size(Size::Medium)
                        .label(cancel_label)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_compression(cx);
                        })),
                )
            })
    }

    fn render_job_list(
        &self,
        palette: &ThemePalette,
        reveal: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        v_flex()
            .w_full()
            .min_w_0()
            .max_w(px(980.))
            .mx_auto()
            .gap_2()
            .when_some(reveal, |list, index| {
                list.on_children_prepainted(reveal_child(&self.scroll_handle, index))
            })
            .children(
                self.jobs
                    .iter()
                    .enumerate()
                    .map(|(idx, job)| self.render_job_card(idx, job, palette, cx)),
            )
    }

    fn render_job_card(
        &self,
        idx: usize,
        job: &CompressionJobRow,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);
        let box_main = palette.surface_color(palette.box_main);
        let border = palette.surface_border();
        let green = hsla(palette.green_btn);
        let red = hsla(palette.red_btn);
        let copy_label = tr_or(&self.state.read(cx).translations, "copy", "Copy");
        let copied_msg = tr_or(&self.state.read(cx).translations, "copiedText", "Copied!");

        let status_color = match &job.status {
            CompressStatus::Completed(_) => green,
            CompressStatus::Failed(_) | CompressStatus::Cancelled => red,
            _ => muted,
        };
        let done_path = match &job.status {
            CompressStatus::Completed(p) => Some(p.clone()),
            _ => None,
        };
        let failed_msg = match &job.status {
            CompressStatus::Failed(err) => Some(err.clone()),
            _ => None,
        };
        let status_line = failed_msg.as_deref().map_or_else(
            || job.status_text.clone(),
            |err| err.lines().next().unwrap_or(err).to_string(),
        );
        let card_border = if failed_msg.is_some() {
            red.opacity(0.65)
        } else {
            border
        };
        let show_details = job.show_error_details;
        let filename = job.filename.clone();
        let percent = job.percent;

        v_flex()
            .id(("comp-job-card", idx))
            .test_support()
            .w_full()
            .p_3()
            .gap_2()
            .rounded(px(8.))
            .border_1()
            .border_color(card_border)
            .bg(box_main)
            .child(
                h_flex_dir(cx)
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .font_semibold()
                                    .child(filename),
                            )
                            .child(ProgressBar::new(("comp-job-prog", idx), percent))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(status_color)
                                    .child(status_line),
                            ),
                    )
                    .when_some(done_path, |row, p| {
                        row.child(
                            Button::new(("comp-open-out", idx))
                                .cursor_pointer()
                                .outline()
                                .with_size(Size::Small)
                                .icon(IconName::FolderOpen)
                                .label("Open")
                                .on_click(move |_, _, _| {
                                    let _ = reveal_in_file_manager(&p);
                                }),
                        )
                    })
                    .when_some(failed_msg.clone(), |row, err| {
                        row.child(self.render_job_failure_actions(
                            idx,
                            err,
                            show_details,
                            copy_label,
                            copied_msg,
                            cx,
                        ))
                    }),
            )
            .when_some(failed_msg, |card, err| {
                card.child(
                    Collapsible::new()
                        .motion_id(("comp-job-err-panel", idx))
                        .open(show_details)
                        .w_full()
                        .content(
                            div()
                                .id(("comp-job-err-details", idx))
                                .test_support()
                                .min_w_0()
                                .whitespace_normal()
                                .text_xs()
                                .text_color(fg.opacity(0.75))
                                .child(err),
                        ),
                )
            })
    }

    fn render_job_failure_actions(
        &self,
        idx: usize,
        err: String,
        show_details: bool,
        copy_label: String,
        copied_msg: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex_dir(cx)
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .child(
                Button::new(("comp-toggle-err", idx))
                    .cursor_pointer()
                    .ghost()
                    .with_size(Size::Small)
                    .child(
                        h_flex_dir(cx)
                            .items_center()
                            .gap_1()
                            .child("Details")
                            .child(
                                Icon::new(if show_details {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronLeft
                                })
                                .size(px(12.)),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(j) = this.jobs.get_mut(idx) {
                            j.show_error_details = !j.show_error_details;
                            cx.notify();
                        }
                    })),
            )
            .child(
                Button::new(("comp-copy-err", idx))
                    .cursor_pointer()
                    .outline()
                    .with_size(Size::Small)
                    .icon(IconName::Copy)
                    .label(copy_label)
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(err.clone()));
                        window.push_notification(
                            Notification::success(copied_msg.clone())
                                .placement(Anchor::BottomLeft),
                            cx,
                        );
                    }),
            )
    }

    fn render_compression_card(
        &self,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let border = palette.surface_border();
        let box_main = palette.surface_color(palette.box_main);

        v_flex()
            .w_full()
            .min_w_0()
            .max_w(px(980.))
            .mx_auto()
            .p_5()
            .gap_4()
            .rounded(px(12.))
            .border_1()
            .border_color(border)
            .bg(box_main)
            .child(self.render_file_controls(palette, cx))
            .child(self.render_quality_section(palette, cx))
            .child(self.render_advanced_settings(cx))
            .child(self.render_output_folder_row(palette, cx))
            .when_some(self.error_message.as_ref(), |col, msg| {
                col.child(self.render_error_banner(msg, palette, cx))
            })
            .child(self.render_compression_actions(palette, cx))
    }
}

impl Render for CompressorView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let job_to_reveal = self
            .pending_job_reveal
            .take()
            .filter(|_| self.is_compressing);
        let palette = active_palette_or(&self.state.read(cx).config.theme, cx);
        let fg = hsla(palette.text);

        v_flex()
            .size_full()
            .smooth_y_scrollbar()
            .with_auto_scroll(&self.scroll_handle, true)
            .p_5()
            .gap_4()
            .text_color(fg)
            .min_w_0()
            .child(self.render_compression_card(&palette, cx))
            .when(!self.jobs.is_empty(), |page| {
                page.child(self.render_job_list(&palette, job_to_reveal, cx))
            })
    }
}

fn select_field(label: &str, select: &Entity<SelectState<Vec<SelectOpt>>>) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w(px(220.))
        .gap_1p5()
        .child(div().text_xs().font_semibold().child(label.to_string()))
        .child(Select::new(select).cursor_pointer())
}

fn target_input_controls(
    label: String,
    input: &Entity<InputState>,
    palette: &ThemePalette,
    cx: &App,
) -> impl IntoElement {
    h_flex_dir(cx)
        .w_full()
        .p_3()
        .gap_3()
        .items_center()
        .rounded(px(8.))
        .bg(palette.surface_color(palette.box_toggle))
        .child(div().text_xs().font_semibold().child(label))
        .child(div().w(px(140.)).child(Input::new(input)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, test::TestWindowExt as _};

    #[gpui_kit::test]
    fn compressor_error_banner_and_failed_job_support_copy_and_dismiss(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (win, view) = crate::ui_tests::open_test_window(
            cx,
            crate::ui_tests::DEFAULT_TEST_WINDOW_SIZE,
            |window, cx| {
                let state = cx.new(|_| AppState::new_for_test());
                cx.new(|cx| CompressorView::new(state, window, cx))
            },
        );
        let executor = cx.executor();
        let mut collapsed_banner_h = px(0.);
        let mut collapsed_job_h = px(0.);
        cx.update_window(*win, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.error_message =
                    Some("Please select one or more video/audio files first.\nDetails".into());
                view.jobs.push(CompressionJobRow {
                    filename: "clip.mp4".into(),
                    percent: 42.0,
                    status_text: "ffmpeg exited with status 1\nfull stderr line".into(),
                    status: CompressStatus::Failed(
                        "ffmpeg exited with status 1\nfull stderr line".into(),
                    ),
                    show_error_details: false,
                });
                cx.notify();
            });
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            window.render_frame(cx);

            collapsed_banner_h = window.find("comp-err-banner").bounds().size.height;
            collapsed_job_h = window.find(("comp-job-card", 0usize)).bounds().size.height;
            window.click("toggle-comp-err-details", cx);
            window.render_frame(cx);
        })
        .unwrap();
        executor.advance_clock(std::time::Duration::from_millis(300));
        cx.update_window(*win, |_, window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
            assert!(window.find("comp-err-banner").bounds().size.height > collapsed_banner_h);

            window.click("copy-comp-error", cx);
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("Please select one or more video/audio files first.\nDetails")
            );

            window.click("dismiss-comp-error", cx);
            window.render_frame(cx);
            assert!(view.read(cx).error_message.is_none());

            window.click(("comp-toggle-err", 0usize), cx);
            window.render_frame(cx);
        })
        .unwrap();
        executor.advance_clock(std::time::Duration::from_millis(300));
        cx.update_window(*win, |_, window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
            assert!(
                window
                    .find(("comp-job-card", 0usize))
                    .bounds()
                    .size
                    .height
                    > collapsed_job_h
            );

            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            window.click(("comp-copy-err", 0usize), cx);
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("ffmpeg exited with status 1\nfull stderr line")
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn quality_preset_cards_contain_wrapped_text_without_overflow(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (win, _view) = crate::ui_tests::open_test_window(
            cx,
            crate::ui_tests::DEFAULT_TEST_WINDOW_SIZE,
            |window, cx| {
                let state = cx.new(|_| AppState::new_for_test());
                cx.new(|cx| CompressorView::new(state, window, cx))
            },
        );
        cx.update_window(*win, |_, window, cx| {
            window.render_frame(cx);
            for idx in 0..5usize {
                let card = window.find(("comp-preset", idx)).bounds();
                let label = window.find(("comp-preset-label", idx)).bounds();
                let desc = window.find(("comp-preset-desc", idx)).bounds();
                assert!(
                    label.right() <= card.right() && desc.right() <= card.right(),
                    "preset {idx} text overflowed horizontally: card={card:?}, label={label:?}, desc={desc:?}"
                );
                assert!(
                    desc.bottom() <= card.bottom(),
                    "preset {idx} text overflowed vertically: card={card:?}, desc={desc:?}"
                );
            }
            let pct_card = window.find("comp-preset-target-percent").bounds();
            let pct_label = window.find("comp-preset-target-percent-label").bounds();
            let pct_desc = window.find("comp-preset-target-percent-desc").bounds();
            assert!(pct_label.right() <= pct_card.right() && pct_desc.right() <= pct_card.right());
            assert!(pct_desc.bottom() <= pct_card.bottom());
        })
        .unwrap();
    }
}
