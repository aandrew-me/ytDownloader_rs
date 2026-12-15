//! About view (`html/index.html` `#view-about` equivalent).

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{IconName, Sizable as _, Size, StyledExt as _, v_flex};
use gpui_kit::{
    Context, Entity, Hsla, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px,
    rgb,
};
use ytdownloader_core::i18n::Translations;

use crate::app_state::{AppState, h_flex_dir};
use crate::themes::{ThemePalette, active_palette_or, hsla};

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

    fn render_header(
        box_toggle: Hsla,
        border: Hsla,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let app_badge = div()
            .px_2()
            .py_0p5()
            .rounded(px(6.))
            .bg(box_toggle)
            .border_1()
            .border_color(border)
            .text_xs()
            .font_semibold()
            .child(format!("v{}", env!("CARGO_PKG_VERSION")));

        let title = h_flex_dir(cx)
            .items_center()
            .gap_2()
            .child(div().text_2xl().font_bold().child(crate::APP_DISPLAY_NAME))
            .child(app_badge);

        h_flex_dir(cx)
            .w_full()
            .items_center()
            .gap_3()
            .child(
                gpui_kit::img("images/icon.png")
                    .size(px(56.))
                    .rounded(px(12.))
                    .shadow_md(),
            )
            .child(v_flex().gap_1().child(title))
    }

    fn render_links(
        blue: Hsla,
        github_lbl: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let github_button = Button::new("about-github-btn")
            .cursor_pointer()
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
            });

        let website_button = Button::new("about-website-btn")
            .cursor_pointer()
            .outline()
            .with_size(Size::Medium)
            .icon(IconName::ExternalLink)
            .label("Website")
            .on_click(|_, _, cx| {
                cx.open_url("https://ytdn.netlify.app");
            });

        let releases_button = Button::new("about-releases-btn")
            .cursor_pointer()
            .outline()
            .with_size(Size::Medium)
            .icon(LucideIcon::RefreshCw)
            .label("Releases")
            .on_click(|_, _, cx| {
                cx.open_url(ytdownloader_core::updater::RELEASES);
            });

        h_flex_dir(cx)
            .flex_wrap()
            .gap_3()
            .child(github_button)
            .child(website_button)
            .child(releases_button)
    }

    fn info_card(label: &str, value: String, palette: ThemePalette) -> impl IntoElement {
        let box_main = palette.surface_color(palette.box_main);
        let border = palette.surface_border();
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
                tr_or(tr, "aboutPlatform", "Platform").to_string(),
                tr_or(tr, "aboutBuiltWith", "Built with").to_string(),
                tr_or(tr, "aboutDownloader", "Downloader").to_string(),
                tr_or(tr, "aboutGithub", "GitHub").to_string(),
                tr_or(tr, "aboutMadeBy", "Made with ❤️ by").to_string(),
            );
            (active_palette_or(&st.config.theme, cx), ver, strings)
        };

        let (tagline, platform_lbl, built_lbl, dl_lbl, github_lbl, made_by_lbl) = strings;

        let box_toggle = palette.surface_color(palette.box_toggle);
        let border = palette.surface_border();
        let fg = hsla(palette.text);
        let muted = fg.opacity(0.72);
        let blue = hsla(palette.blue_btn);

        let header = Self::render_header(box_toggle, border, cx);
        let tagline = div().w_full().text_sm().text_color(muted).child(tagline);
        let info_cards = h_flex_dir(cx)
            .w_full()
            .flex_wrap()
            .gap_3()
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
            .child(Self::info_card(&dl_lbl, ytdlp_ver, palette));
        let description = div()
            .w_full()
            .text_sm()
            .text_color(muted)
            .child(
                "A free and open-source desktop app built with Rust and GPUI, with yt-dlp and FFmpeg powering downloads and compression.",
            );
        let links = Self::render_links(blue, github_lbl, cx);
        let attribution = h_flex_dir(cx)
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(muted)
            .child(made_by_lbl)
            .child(
                Button::new("about-author-btn")
                    .cursor_pointer()
                    .link()
                    .with_size(Size::XSmall)
                    .label("Andrew")
                    .on_click(|_, _, cx| {
                        cx.open_url("https://github.com/aandrew-me");
                    }),
            );

        let about_card = v_flex()
            .w_full()
            .max_w(px(760.))
            .p_6()
            .gap_5()
            .items_start()
            .rounded(px(14.))
            .child(header)
            .child(tagline)
            .child(info_cards)
            .child(description)
            .child(links)
            .child(attribution);

        v_flex()
            .size_full()
            .p_6()
            .items_center()
            .text_color(fg)
            .child(about_card)
    }
}
