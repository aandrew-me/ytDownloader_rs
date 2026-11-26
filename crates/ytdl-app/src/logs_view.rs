//! In-app Logs and Diagnostics view (`src/logs.js` equivalent).

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    ClipboardItem, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, TestSupportExt as _, Window, div, img, prelude::FluentBuilder as _, px,
};
use ytdl_core::logs::{LogLevel, build_github_issue_url, build_issue_markdown, format_logs_text};

use crate::app_state::{AppState, h_flex_dir};
use crate::smooth_scroll::SmoothScrollElement as _;

pub struct LogsView {
    state: Entity<AppState>,
    toast: Option<String>,
}

impl LogsView {
    pub fn new(state: Entity<AppState>) -> Self {
        Self { state, toast: None }
    }
}

impl Render for LogsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (
            diag,
            entries,
            title,
            entries_label,
            copy_label,
            clear_label,
            report_label,
            empty_label,
            logs_copied_msg,
            opening_gh_msg,
            app_label,
            os_label,
        ) = {
            let st = self.state.read(cx);
            let tr = &st.translations;
            (
                st.diagnostics(),
                st.logs.snapshot(),
                tr.t_or("logs", "Logs").to_string(),
                tr.t_or("entries", "entries").to_string(),
                tr.t_or("copyLogs", "Copy Logs").to_string(),
                tr.t_or("clearLogs", "Clear").to_string(),
                tr.t_or("reportIssue", "Report Issue").to_string(),
                tr.t_or("noLogsYet", "No logs recorded yet.").to_string(),
                tr.t_or("logsCopied", "Logs copied to clipboard!").to_string(),
                tr.t_or("openingGithub", "Opening GitHub Issues...").to_string(),
                tr.t_or("app", "App").to_string(),
                tr.t_or("os", "OS").to_string(),
            )
        };

        v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .p_5()
            .gap_4()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                h_flex_dir(cx)
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .pb_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        h_flex_dir(cx)
                            .items_center()
                            .gap_2()
                            .child(div().text_lg().font_semibold().child(title))
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(theme.radius)
                                    .bg(theme.secondary)
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("{} {entries_label}", entries.len())),
                            ),
                    )
                    .child(
                        h_flex_dir(cx)
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("copy-logs-btn")
                                    .outline()
                                    .with_size(Size::Small)
                                    .icon(IconName::Copy)
                                    .label(copy_label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let text = format_logs_text(&this.state.read(cx).logs.snapshot());
                                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                                        this.toast = Some(logs_copied_msg.clone());
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("report-issue-btn")
                                    .primary()
                                    .with_size(Size::Small)
                                    .icon(IconName::ExternalLink)
                                    .label(report_label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let st = this.state.read(cx);
                                        let diag = st.diagnostics();
                                        let snapshot = st.logs.snapshot();
                                        let md = build_issue_markdown(&diag, &snapshot);
                                        cx.write_to_clipboard(ClipboardItem::new_string(md));
                                        let url = build_github_issue_url(&diag, "aandrew-me/ytDownloader");
                                        cx.open_url(&url);
                                        this.toast = Some(opening_gh_msg.clone());
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("clear-logs-btn")
                                    .ghost()
                                    .with_size(Size::Small)
                                    .icon(IconName::Delete)
                                    .label(clear_label)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.read(cx).logs.clear();
                                        this.toast = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                h_flex_dir(cx)
                    .w_full()
                    .flex_wrap()
                    .gap_3()
                    .p_3()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.secondary)
                    .text_xs()
                    .child(diag_item(&app_label, format!("v{}", diag.version), None, cx))
                    .child(diag_item(&os_label, diag.platform, None, cx))
                    .child(diag_item("yt-dlp", diag.yt_dlp_path, Some("images/yt-dlp.png"), cx))
                    .child(diag_item("FFmpeg", diag.ffmpeg_path, Some("images/ffmpeg.png"), cx))
                    .child(diag_item("JS Runtime", diag.js_runtime_path, None, cx)),
            )
            .when_some(self.toast.as_ref(), |this, msg| {
                this.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(theme.success)
                        .text_xs()
                        .text_color(theme.success)
                        .child(msg.clone()),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .p_3()
                    .gap_1p5()
                    .font_family("JetBrains Mono")
                    .smooth_y_scrollbar()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.secondary)
                    .when(entries.is_empty(), |box_el| {
                        box_el.child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(empty_label),
                        )
                    })
                    .children(entries.iter().rev().enumerate().map(|(idx, entry)| {
                        let level_color = match entry.level {
                            LogLevel::Info => theme.info,
                            LogLevel::Warn => theme.warning,
                            LogLevel::Error => theme.danger,
                        };
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_start()
                            .gap_2()
                            .text_xs()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("[{}]", entry.time)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_1p5()
                                    .rounded(theme.radius)
                                    .border_1()
                                    .border_color(level_color)
                                    .text_color(level_color)
                                    .child(entry.level.as_str()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("[{}]", entry.source)),
                            )
                            .child(
                                div()
                                    .id(("log-msg", idx))
                                    .test_support()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .text_color(theme.foreground)
                                    .child(entry.message.clone()),
                            )
                    })),
            )
    }
}

fn diag_item(
    label: &str,
    value: String,
    icon_path: Option<&'static str>,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let theme = cx.theme();
    h_flex()
        .min_w_0()
        .max_w_full()
        .items_center()
        .gap_1p5()
        .when_some(icon_path, |row, p| row.child(img(p).size(px(14.)).flex_shrink_0()))
        .child(
            div()
                .flex_shrink_0()
                .font_semibold()
                .text_color(theme.foreground)
                .child(format!("{label}:")),
        )
        .child(
            div()
                .min_w_0()
                .whitespace_normal()
                .text_color(theme.muted_foreground)
                .child(value),
        )
}
