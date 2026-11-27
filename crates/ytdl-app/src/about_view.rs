//! About view (`html/index.html` `#view-about` equivalent).

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{IconName, Sizable as _, Size, StyledExt as _, v_flex};
use gpui_kit::{
    Context, Entity, Hsla, IntoElement, ParentElement as _, Render, Styled as _, Window, div,
    px, rgb,
};
use ytdl_core::i18n::Translations;

use crate::app_state::{AppState, h_flex_dir};
use crate::themes::{ThemePalette, hsla, palette_for};

pub struct AboutView {
    state: Entity<AppState>,
}

fn tr_or<'a>(tr: &'a Translations, key: &'a str, fallback: &'a str) -> &'a str {
    let val = tr.t(key);
    if val == key { fallback } else { val }
}

fn white() -> Hsla {
    rgb(0xffffff).into()
}

fn friendly_os() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    }
}

impl AboutView {
    pub fn new(state: Entity<AppState>) -> Self {
        Self { state }
    }

    fn info_card(
        label: &str,
        value: String,
        palette: ThemePalette,
    ) -> impl IntoElement {
        let box_main = hsla(palette.box_main);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.68);

        v_flex()
            .flex_1()
            .min_w(px(190.))
            .p_4()
            .gap_1()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(box_main)
            .child(div().text_xs().text_color(muted).child(label.to_string()))
            .child(div().text_sm().font_semibold().text_color(fg).child(value))
    }
}

impl Render for AboutView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (palette, ytdlp_ver, strings) = {
            let st = self.state.read(cx);
            let tr = &st.translations;
            let ver = st
                .ytdlp_version
                .clone()
                .map(|v| format!("yt-dlp {v}"))
                .unwrap_or_else(|| "yt-dlp".to_string());
            let strings = (
                tr_or(
                    tr,
                    "appDescription",
                    "Download videos and audios from YouTube, Instagram, TikTok, Twitter, Facebook and hundreds of other sites.",
                )
                .to_string(),
                tr_or(tr, "aboutLicense", "License").to_string(),
                tr_or(tr, "aboutPlatform", "Platform").to_string(),
                tr_or(tr, "aboutBuiltWith", "Built with").to_string(),
                tr_or(tr, "aboutDownloader", "Downloader").to_string(),
                tr_or(tr, "aboutGithub", "GitHub").to_string(),
                tr_or(tr, "aboutMadeBy", "Made with ❤️ by").to_string(),
            );
            (*palette_for(&st.config.theme), ver, strings)
        };

        let (tagline, license_lbl, platform_lbl, built_lbl, dl_lbl, github_lbl, made_by_lbl) =
            strings;

        let bg = hsla(palette.background);
        let box_main = hsla(palette.box_main);
        let box_toggle = hsla(palette.box_toggle);
        let border = hsla(palette.box_separation);
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.72);
        let blue = hsla(palette.blue_btn);

        v_flex()
            .size_full()
            .p_6()
            .items_center()
            .justify_center()
            .bg(bg)
            .text_color(fg)
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(760.))
                    .p_6()
                    .gap_5()
                    .items_center()
                    .rounded(px(14.))
                    .border_1()
                    .border_color(border)
                    .bg(box_main)
                    .child(
                        h_flex_dir(cx)
                            .items_center()
                            .gap_3()
                            .child(
                                gpui_kit::img("images/icon.png")
                                    .size(px(56.))
                                    .rounded(px(12.))
                                    .shadow_md(),
                            )
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        h_flex_dir(cx)
                                            .items_center()
                                            .gap_2()
                                            .child(div().text_2xl().font_bold().child("ytDownloader"))
                                            .child(
                                                div()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded(px(6.))
                                                    .bg(box_toggle)
                                                    .border_1()
                                                    .border_color(border)
                                                    .text_xs()
                                                    .font_semibold()
                                                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .text_center()
                            .child(tagline),
                    )
                    .child(
                        h_flex_dir(cx)
                            .w_full()
                            .flex_wrap()
                            .gap_3()
                            .child(Self::info_card(&license_lbl, "GPL-3.0".to_string(), palette))
                            .child(Self::info_card(
                                &platform_lbl,
                                format!("{} ({})", friendly_os(), std::env::consts::ARCH),
                                palette,
                            ))
                            .child(Self::info_card(
                                &built_lbl,
                                "Rust & GPUI Kit".to_string(),
                                palette,
                            ))
                            .child(Self::info_card(&dl_lbl, ytdlp_ver, palette)),
                    )
                    .child(
                        div()
                            .w_full()
                            .p_4()
                            .rounded(px(10.))
                            .bg(box_toggle)
                            .text_xs()
                            .text_color(muted)
                            .text_center()
                            .child(
                                "A free and open-source desktop app built with Rust and GPUI, with yt-dlp and FFmpeg powering downloads and compression.",
                            ),
                    )
                    .child(
                        h_flex_dir(cx)
                            .flex_wrap()
                            .justify_center()
                            .gap_3()
                            .child(
                                Button::new("about-github-btn")
                                    .custom(
                                        gpui_kit::component::button::ButtonCustomVariant::new(cx)
                                            .color(blue)
                                            .foreground(white())
                                            .hover(blue.opacity(0.88))
                                            .active(blue.opacity(0.76)),
                                    )
                                    .bg(blue)
                                    .with_size(Size::Medium)
                                    .icon(LucideIcon::Github)
                                    .label(github_lbl)
                                    .on_click(|_, _, cx| {
                                        cx.open_url("https://github.com/aandrew-me/ytDownloader");
                                    }),
                            )
                            .child(
                                Button::new("about-website-btn")
                                    .outline()
                                    .with_size(Size::Medium)
                                    .icon(IconName::ExternalLink)
                                    .label("Website")
                                    .on_click(|_, _, cx| {
                                        cx.open_url("https://ytdn.netlify.app");
                                    }),
                            )
                            .child(
                                // shortcut: Electron used electron-updater for Squirrel/AppImage installers; standalone Rust binary links directly to GitHub Releases.
                                Button::new("about-releases-btn")
                                    .outline()
                                    .with_size(Size::Medium)
                                    .icon(LucideIcon::RefreshCw)
                                    .label("Releases")
                                    .on_click(|_, _, cx| {
                                        cx.open_url("https://github.com/aandrew-me/ytDownloader/releases");
                                    }),
                            ),
                    )
                    .child(
                        h_flex_dir(cx)
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(muted)
                            .child(made_by_lbl)
                            .child(
                                Button::new("about-author-btn")
                                    .link()
                                    .with_size(Size::XSmall)
                                    .label("Andrew")
                                    .on_click(|_, _, cx| {
                                        cx.open_url("https://github.com/aandrew-me");
                                    }),
                            ),
                    ),
            )
    }
}
