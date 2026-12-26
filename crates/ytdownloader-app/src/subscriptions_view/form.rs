use super::*;
use crate::select_choice::{ChoiceItem, choice, make_select};
use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use ytdownloader_core::subscriptions::{
    AUDIO_FORMATS, BITRATES, CODECS, FRAME_RATES, INTERVALS, Options, RESOLUTIONS, Settings,
    VIDEO_FORMATS,
};

type Dropdown = Entity<SelectState<Vec<ChoiceItem>>>;

pub(super) struct Form {
    pub edit: Option<String>,
    pub directory: Entity<InputState>,
    url: Entity<InputState>,
    name: Entity<InputState>,
    include_existing: bool,
    interval: Dropdown,
    media: Dropdown,
    format: Dropdown,
    quality: Dropdown,
    codec: Dropdown,
    fps: Dropdown,
    language: Entity<InputState>,
    subtitles: Entity<InputState>,
    advanced: bool,
    _subs: Vec<Subscription>,
}

fn value(select: &Dropdown, cx: &App) -> String {
    select
        .read(cx)
        .selected_value()
        .cloned()
        .unwrap_or_default()
}

fn choices(values: &[&str], suffix: &str, tr: &Translations) -> Vec<ChoiceItem> {
    values
        .iter()
        .map(|s| {
            let label = match *s {
                "best" => tr.t("best").to_owned(),
                "auto" => tr.t("subscriptionAutomatic").to_owned(),
                "h264" => "H.264".into(),
                _ => format!("{}{suffix}", s.to_uppercase()),
            };
            choice(s, &label)
        })
        .collect()
}

fn format_items(audio: bool, tr: &Translations) -> Vec<ChoiceItem> {
    choices(if audio { AUDIO_FORMATS } else { VIDEO_FORMATS }, "", tr)
}

fn quality_items(audio: bool, format: &str, tr: &Translations) -> Vec<ChoiceItem> {
    if matches!(format, "wav" | "flac") {
        choices(&["best"], "", tr)
    } else if audio {
        choices(BITRATES, " kbps", tr)
    } else {
        choices(RESOLUTIONS, "p", tr)
    }
}

fn section(cx: &App) -> Div {
    v_flex()
        .min_w_0()
        .gap_4()
        .rounded(px(12.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted.opacity(0.45))
        .px_4()
}

fn field(label: &str, control: impl IntoElement) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1p5()
        .child(
            div()
                .text_sm()
                .font_medium()
                .whitespace_normal()
                .child(label.to_owned()),
        )
        .child(control)
}

fn dropdown(label: &str, select: &Dropdown) -> Div {
    field(label, Select::new(select).cursor_pointer())
}

impl Form {
    pub fn is_blank(&self, cx: &App) -> bool {
        self.edit.is_none()
            && self.url.read(cx).value().trim().is_empty()
            && self.name.read(cx).value().trim().is_empty()
    }

    pub fn new(
        tr: &Translations,
        dir: std::path::PathBuf,
        row: Option<&Snapshot>,
        window: &mut Window,
        cx: &mut Context<SubscriptionsView>,
    ) -> Self {
        let settings = row.map(|r| &r.settings);
        let mut opts = settings
            .map(|s| s.download_options.clone())
            .unwrap_or_default();
        opts.normalize();
        let audio = opts.media_type == "audio";
        let mut input = |placeholder: &str, text: &str| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(placeholder.to_owned());
                input.set_value(text.to_owned(), window, cx);
                input
            })
        };
        let name = input(
            tr.t("subscriptionNamePlaceholder"),
            settings.map_or("", |s| &s.name),
        );
        let url = input(
            tr.t("channelOrPlaylistPlaceholder"),
            row.map_or("", |r| &r.url),
        );
        let path = settings
            .map(|s| s.directory.clone())
            .unwrap_or_else(|| dir.to_string_lossy().into_owned());
        let directory = input(tr.t("destinationFolderPlaceholder"), &path);
        let language = input("en", &opts.audio_language);
        let subtitles = input("pt-BR", &opts.subtitles);
        let intervals = INTERVALS
            .iter()
            .map(|n| choice(&n.to_string(), &interval_label(*n, tr)))
            .collect();
        let interval = make_select(
            intervals,
            &settings.map_or(60, |s| s.interval_minutes).to_string(),
            window,
            cx,
        );
        let media = make_select(
            vec![
                choice("video", tr.t("video")),
                choice("audio", tr.t("audio")),
            ],
            &opts.media_type,
            window,
            cx,
        );
        let format = make_select(format_items(audio, tr), &opts.format, window, cx);
        let quality = make_select(
            quality_items(audio, &opts.format, tr),
            &opts.quality,
            window,
            cx,
        );
        let codec = make_select(choices(CODECS, "", tr), &opts.codec, window, cx);
        let fps = make_select(
            choices(FRAME_RATES, " fps", tr),
            &opts.frame_rate,
            window,
            cx,
        );
        let mut subs = vec![cx.observe(&interval, |_, _, cx| cx.notify())];
        for (select, reset_format) in [(&media, true), (&format, false)] {
            subs.push(cx.subscribe_in(
                select,
                window,
                move |view, _, ev: &SelectEvent<Vec<ChoiceItem>>, window, cx| {
                    if matches!(ev, SelectEvent::Confirm(Some(_)))
                        && let Some(form) = &view.form
                    {
                        let tr = view.state.read(cx).translations.clone();
                        form.update_choices(reset_format, &tr, window, cx);
                        cx.notify();
                    }
                },
            ));
        }
        Self {
            edit: row.map(|r| r.id.clone()),
            url,
            name,
            directory,
            language,
            subtitles,
            interval,
            include_existing: false,
            media,
            format,
            quality,
            codec,
            fps,
            advanced: opts.codec != "auto"
                || opts.frame_rate != "best"
                || !opts.audio_language.is_empty()
                || !opts.subtitles.is_empty(),
            _subs: subs,
        }
    }

    fn update_choices(
        &self,
        reset_format: bool,
        tr: &Translations,
        window: &mut Window,
        cx: &mut App,
    ) {
        let audio = value(&self.media, cx) == "audio";
        let fmt = if reset_format {
            String::new()
        } else {
            value(&self.format, cx)
        };
        let mut update = |select: &Dropdown, items: Vec<ChoiceItem>| {
            let current = value(select, cx);
            let pos = items
                .iter()
                .position(|i| i.value == current)
                .unwrap_or_default();
            select.update(cx, |sel, cx| {
                sel.set_items(items, window, cx);
                sel.set_selected_index(Some(IndexPath::default().row(pos)), window, cx);
            });
        };
        if reset_format {
            update(&self.format, format_items(audio, tr))
        }
        update(&self.quality, quality_items(audio, &fmt, tr));
    }

    pub fn action(&self, cx: &App) -> Action {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let settings = Settings {
            name: text(&self.name),
            directory: text(&self.directory),
            interval_minutes: value(&self.interval, cx).parse().unwrap_or(60),
            download_options: Options {
                media_type: value(&self.media, cx),
                format: value(&self.format, cx),
                quality: value(&self.quality, cx),
                codec: value(&self.codec, cx),
                frame_rate: value(&self.fps, cx),
                audio_language: text(&self.language),
                subtitles: text(&self.subtitles),
            },
        };
        if let Some(id) = &self.edit {
            Action::Configure(id.clone(), settings)
        } else {
            Action::Add(text(&self.url), settings, self.include_existing)
        }
    }

    fn render_advanced_fields(&self, tr: &Translations, audio: bool, cx: &App) -> Div {
        let mut controls = v_flex().w_full().gap_3().min_w_0();
        if !audio {
            controls = controls.child(
                h_flex_dir(cx)
                    .gap_3()
                    .items_start()
                    .child(dropdown(tr.t("subscriptionPreferredCodec"), &self.codec))
                    .child(dropdown(tr.t("subscriptionFrameRate"), &self.fps)),
            );
        }
        let languages = h_flex_dir(cx)
            .id("advanced-languages")
            .test_support()
            .gap_3()
            .items_start()
            .child(field(
                tr.t("subscriptionAudioLanguage"),
                Input::new(&self.language),
            ))
            .when(!audio, |row| {
                row.child(field(
                    tr.t("subscriptionSubtitleLanguage"),
                    Input::new(&self.subtitles),
                ))
            });
        controls
            .child(languages)
            .child(hint(tr.t("subscriptionLanguageHint"), cx).text_center())
    }

    pub fn focus_url(&self, window: &mut Window, cx: &mut App) {
        self.url.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn scope_option(
        &self,
        all: bool,
        label: &str,
        cx: &Context<SubscriptionsView>,
    ) -> impl IntoElement + use<> {
        let selected = self.include_existing == all;
        let theme = cx.theme();
        let blue = theme.primary;
        let radio = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded_full()
            .size(px(15.))
            .mt_0p5()
            .border_1()
            .border_color(if selected {
                blue
            } else {
                theme.muted_foreground
            })
            .when(selected, |d| {
                d.child(div().rounded_full().size(px(9.)).bg(blue))
            });
        BaseButton::new(if all { "scope-all" } else { "scope-new" })
            .accessibility_label(label.to_owned())
            .flex_row_dir(cx)
            .flex_1()
            .min_w(px(144.))
            .items_start()
            .cursor_pointer()
            .gap_2p5()
            .p_3()
            .rounded(px(10.))
            .border_1()
            .border_color(if selected { blue } else { theme.border })
            .bg(if selected {
                theme.muted.blend(blue.opacity(0.12))
            } else {
                theme.muted
            })
            .hover(move |s| s.border_color(blue))
            .focus_visible(move |s| s.border_color(blue).border_2())
            .child(radio)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .text_size(rems(0.82))
                    .child(label.to_owned()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(form) = &mut this.form {
                    form.include_existing = all;
                }
                cx.notify();
            }))
    }

    fn render_schedule(
        &self,
        tr: &Translations,
        compact: bool,
        cx: &Context<SubscriptionsView>,
    ) -> Div {
        let interval = dropdown(tr.t("subscriptionInterval"), &self.interval);
        if self.edit.is_some() {
            return interval.w_full().flex_none();
        }
        let options = h_flex_dir(cx)
            .items_stretch()
            .flex_wrap()
            .gap_3()
            .child(self.scope_option(false, tr.t("subscribeNewOnly"), cx))
            .child(self.scope_option(true, tr.t("subscribeWithOlderVideos"), cx));
        let scope = field(tr.t("subscriptionStart"), options);
        if compact {
            v_flex()
                .gap_4()
                .child(scope.flex_none())
                .child(interval.flex_none())
        } else {
            h_flex_dir(cx)
                .gap_4()
                .items_start()
                .child(scope.flex_grow(1.7))
                .child(interval)
        }
    }

    fn render_source(
        &self,
        tr: &Translations,
        compact: bool,
        cx: &Context<SubscriptionsView>,
    ) -> Div {
        let edit = self.edit.is_some();
        let folder = h_flex_dir(cx)
            .gap_2()
            .items_end()
            .min_w_0()
            .child(field(
                tr.t("destinationFolder"),
                Input::new(&self.directory),
            ))
            .child(
                button("choose-folder", tr.t("chooseFolder"))
                    .with_size(Size::Medium)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.pick_folder(None, window, cx)),
                    ),
            );
        let name = field(tr.t("subscriptionName"), Input::new(&self.name));
        let url = field(
            tr.t("channelOrPlaylistUrl"),
            Input::new(&self.url).disabled(edit),
        );
        let sources = if compact {
            v_flex()
                .gap_4()
                .child(name.flex_none())
                .child(url.flex_none())
        } else {
            h_flex_dir(cx)
                .items_start()
                .gap_4()
                .child(name)
                .child(url.flex_grow(1.6))
        };
        section(cx).py_4().child(sources).child(folder)
    }

    fn render_advanced_section(&self, tr: &Translations, cx: &Context<SubscriptionsView>) -> Div {
        let audio = value(&self.media, cx) == "audio";
        let label = tr.t("subscriptionAdvancedOptions").to_owned();
        let advanced = BaseButton::new("toggle-advanced")
            .accessibility_label(label.clone())
            .cursor_pointer()
            .flex_row_dir(cx)
            .w_full()
            .items_center()
            .gap_2()
            .py_3()
            .text_sm()
            .font_semibold()
            .child(rotating_icon(
                "sub-advanced-arrow",
                Icon::new(IconName::ChevronRight),
                if self.advanced {
                    std::f32::consts::FRAC_PI_2
                } else {
                    0.
                },
                cx,
            ))
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(form) = &mut this.form {
                    form.advanced = !form.advanced
                }
                cx.notify();
            }));
        section(cx).child(
            disclosure("sub-advanced", self.advanced, cx)
                .child(advanced)
                .content(self.render_advanced_fields(tr, audio, cx).pb_4()),
        )
    }

    fn render_actions(
        &self,
        tr: &Translations,
        saving: bool,
        cx: &Context<SubscriptionsView>,
    ) -> Div {
        let edit = self.edit.is_some();
        let submit = if edit {
            "saveSubscriptionSettings"
        } else {
            "addSubscription"
        };
        h_flex_dir(cx)
            .gap_2()
            .justify_end()
            .when(edit, |row| {
                row.child(
                    button("cancel-sub", tr.t("cancel"))
                        .disabled(saving)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.form = None;
                            this.notice = None;
                            cx.notify();
                        })),
                )
            })
            .child(
                button("save-sub", tr.t(submit))
                    .with_size(Size::Medium)
                    .primary()
                    .disabled(saving)
                    .on_click(cx.listener(|this, _, _, cx| this.submit_form(cx))),
            )
    }

    pub fn render(
        &self,
        tr: &Translations,
        saving: bool,
        compact: bool,
        cx: &Context<SubscriptionsView>,
    ) -> Div {
        let media = h_flex_dir(cx)
            .gap_3()
            .items_start()
            .child(dropdown(tr.t("subscriptionDownloadType"), &self.media))
            .child(dropdown(tr.t("subscriptionFormat"), &self.format))
            .child(dropdown(tr.t("quality"), &self.quality));
        v_flex()
            .w_full()
            .min_w_0()
            .gap_5()
            .child(self.render_source(tr, compact, cx))
            .child(self.render_schedule(tr, compact, cx))
            .when(value(&self.interval, cx) == "0", |form| {
                form.child(hint(tr.t("manualFirstCheck"), cx))
            })
            .child(media)
            .child(self.render_advanced_section(tr, cx))
            .child(self.render_actions(tr, saving, cx))
    }
}
