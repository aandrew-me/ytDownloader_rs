//! Follow collections and selectively download missing entries.
mod form;

use crate::app_state::{AppState, h_flex_dir};
use crate::assets::AppIcon;
use crate::smooth_scroll::AutoScroll;
use crate::smooth_scroll::SmoothScrollElement as _;
use crate::subscriptions::Notice;
use form::Form;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::{Button as BaseButton, LogicalStyledExt as _};
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, Size, StyledExt as _,
    WindowExt as _, v_flex,
};
use gpui_kit::{Animation, AnimationExt as _, SpringAnimation, SpringConfig, radians};
use gpui_kit::{
    App, AppContext as _, Context, Div, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, Styled as _, Subscription, TestSupportExt as _,
    Window, div, prelude::FluentBuilder as _,
};
use gpui_kit::{Focusable as _, px, rems};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;
use ytdownloader_core::history::format_iso_utc;
use ytdownloader_core::i18n::Translations;
use ytdownloader_core::subscriptions::{Action, Entry, Snapshot, Status};

fn interval_label(n: u32, tr: &Translations) -> String {
    if n == 0 {
        tr.t("intervalManual").to_owned()
    } else {
        tr.t(&format!("interval{n}")).to_owned()
    }
}

fn button(id: impl Into<ElementId>, label: &str) -> Button {
    Button::new(id)
        .outline()
        .with_size(Size::Small)
        .cursor_pointer()
        .label(label.to_owned())
}

fn disclosure(id: &'static str, open: bool, cx: &App) -> Collapsible {
    Collapsible::new()
        .w_full()
        .open(open)
        .when(!cx.reduce_motion(), |panel| panel.motion_id(id))
}

fn rotating_icon(id: &'static str, icon: Icon, angle: f32, cx: &App) -> impl IntoElement {
    let icon = icon.size_4();
    if cx.reduce_motion() {
        return icon.rotate(radians(angle)).into_any_element();
    }
    icon.with_spring(
        id,
        SpringAnimation::new(SpringConfig::new(900., 60., 1.)).to(angle),
        |icon, value| icon.rotate(radians(value)),
    )
    .into_any_element()
}

fn panel(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .flex_none()
        .min_w_0()
        .w_full()
        .gap_3()
        .p_4()
        .rounded(px(14.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary)
}

fn hint(text: &str, cx: &App) -> Div {
    div()
        .text_sm()
        .min_w_0()
        .whitespace_normal()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
}

fn display_name(row: &Snapshot) -> String {
    if !row.settings.name.is_empty() {
        row.settings.name.clone()
    } else if !row.title.is_empty() {
        row.title.clone()
    } else {
        row.url.clone()
    }
}

#[derive(Default)]
struct Selection {
    ids: HashSet<String>,
    page: usize,
}

pub struct SubscriptionsView {
    state: Entity<AppState>,
    form: Option<Form>,
    saving: bool,
    collapsed: bool,
    scroll: AutoScroll,
    folders: HashMap<String, (String, Entity<InputState>)>,
    selections: HashMap<String, Selection>,
    notice: Option<(String, bool)>,
    _subs: Vec<Subscription>,
}

impl SubscriptionsView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut waiting = !state.read(cx).feeds.loaded;
        let changed = cx.observe_in(&state, window, move |this, state, window, cx| {
            this.sync_rows(window, cx);
            if waiting && state.read(cx).feeds.loaded {
                waiting = false;
                if state.read(cx).feeds.rows.is_empty() {
                    this.show_form(None, window, cx);
                }
            }
            cx.notify();
        });
        let notice = cx.subscribe(&state, |this, _, ev: &Notice, cx| {
            let tr = &this.state.read(cx).translations;
            let msg = match ev {
                Notice::Saved(key) => tr.t(key).to_owned(),
                Notice::Imported(added, skipped) => {
                    if !this.saving
                        && *added > 0
                        && this.form.as_ref().is_some_and(|form| form.is_blank(cx))
                    {
                        this.form = None;
                    }
                    let msg = tr
                        .t("subscriptionsBackupImportedPaused")
                        .replace("{imported}", &added.to_string())
                        .replace("{skipped}", &skipped.to_string());
                    format!("{msg} {}", tr.t("subscriptionsBackupFreshBaseline"))
                }
                Notice::Error(e) => tr.t(e).to_owned(),
            };
            this.notice = Some((msg, matches!(ev, Notice::Error(_))));
            cx.notify();
        });
        let mut view = Self {
            state,
            form: None,
            saving: false,
            collapsed: false,
            scroll: AutoScroll::default(),
            folders: HashMap::new(),
            selections: HashMap::new(),
            notice: None,
            _subs: vec![changed, notice],
        };
        view.sync_rows(window, cx);
        if view.state.read(cx).feeds.loaded && view.state.read(cx).feeds.rows.is_empty() {
            view.show_form(None, window, cx);
        }
        view
    }

    fn send(&mut self, action: Action, cx: &mut Context<Self>) {
        self.notice = None;
        self.state.read(cx).feeds.send(action);
        cx.notify();
    }

    fn submit_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.form else { return };
        if self.saving {
            return;
        }
        let reply = self.state.read(cx).feeds.submit(form.action(cx));
        self.notice = None;
        self.saving = true;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let saved = reply.recv().await;
            let _ = view.update(cx, |view, cx| {
                view.saving = false;
                match saved {
                    Ok(true) => view.form = None,
                    Ok(false) => {}
                    Err(_) => {
                        view.notice = Some((
                            view.state.read(cx).translations.t("updateFailed").into(),
                            true,
                        ))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_form(&mut self, id: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let state = self.state.clone();
        let row = id
            .and_then(|id| state.read(cx).feeds.rows.iter().find(|r| r.id == id))
            .cloned();
        let st = state.read(cx);
        let tr = st.translations.clone();
        let dir = st.download_dir();
        self.collapsed = false;
        self.scroll.handle().set_offset(Default::default());
        self.form = Some(Form::new(&tr, dir, row.as_ref(), window, cx));
        self.notice = None;
        cx.notify();
    }

    fn pick_folder(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = rx.await;
            let _ = view.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            let path = path.to_string_lossy().into_owned();
                            if let Some(id) = id {
                                this.send(Action::Directory(id, path), cx)
                            } else if let Some(form) = &this.form {
                                form.directory
                                    .update(cx, |s, cx| s.set_value(path, window, cx))
                            }
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        this.notice = Some((
                            this.state
                                .read(cx)
                                .translations
                                .t("chooseFolderFailed")
                                .into(),
                            true,
                        ))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn backup(&mut self, export: bool, cx: &mut Context<Self>) {
        let st = self.state.read(cx);
        let save = export.then(|| {
            cx.prompt_for_new_path(&st.download_dir(), Some("ytDownloader-subscriptions.json"))
        });
        let open = (!export).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            })
        });
        cx.spawn(async move |view, cx| {
            let action = if let Some(rx) = save {
                rx.await
                    .ok()
                    .and_then(Result::ok)
                    .map(|p| p.map(Action::Export))
            } else if let Some(rx) = open {
                rx.await
                    .ok()
                    .and_then(Result::ok)
                    .map(|p| p.and_then(|v| v.into_iter().next()).map(Action::Import))
            } else {
                None
            };
            let _ = view.update(cx, |this, cx| match action {
                Some(Some(action)) => this.send(action, cx),
                Some(None) => {}
                None => {
                    let key = if export {
                        "subscriptionsBackupExportFailed"
                    } else {
                        "subscriptionsBackupImportFailed"
                    };
                    this.notice = Some((this.state.read(cx).translations.t(key).into(), true));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn confirm_resume(&self, id: String, older: bool, window: &mut Window, cx: &mut Context<Self>) {
        let tr = self.state.read(cx).translations.clone();
        let scope = if older {
            "subscribeWithOlderVideos"
        } else {
            "subscribeNewOnly"
        };
        let Some(row) = self
            .state
            .read(cx)
            .feeds
            .rows
            .iter()
            .find(|row| row.id == id)
        else {
            return;
        };
        let prompt = format!(
            "{}\n\n{}\n{}: {}",
            display_name(row),
            tr.t(scope),
            tr.t("pendingCount"),
            row.pending_count
        );
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let id = id.clone();
            dialog
                .centered()
                .confirm()
                .title(tr.t("subscriptionStart").to_owned())
                .description(prompt.clone())
                .ok_text(tr.t("resume").to_owned())
                .cancel_text(tr.t("cancel").to_owned())
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.send(Action::Enable(id.clone(), true), cx)
                    });
                    true
                })
        });
    }

    fn confirm_remove(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(row) = state.feeds.rows.iter().find(|row| row.id == id) else {
            return;
        };
        let tr = state.translations.clone();
        let prompt = format!(
            "{} {}\n\n{}",
            tr.t("removeSubscriptionMessage"),
            display_name(row),
            tr.t("removeSubscriptionNote")
        );
        let id = row.id.clone();
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let id = id.clone();
            dialog
                .centered()
                .confirm()
                .title(tr.t("removeSubscriptionTitle").to_owned())
                .description(prompt.clone())
                .ok_variant(ButtonVariant::Danger)
                .ok_text(tr.t("remove").to_owned())
                .cancel_text(tr.t("cancel").to_owned())
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| view.send(Action::Remove(id.clone()), cx));
                    true
                })
        });
    }

    fn render_header(&self, tr: &Translations, compact: bool, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let blue = theme.primary;
        let feeds = &self.state.read(cx).feeds;
        let symbol = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(46.))
            .rounded(px(14.))
            .border_1()
            .border_color(blue.opacity(0.30))
            .bg(blue.opacity(0.16))
            .text_color(blue)
            .child(Icon::new(AppIcon::NavSubscriptions).size(px(24.)));
        let copy = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .text_size(rems(1.55))
                    .font_bold()
                    .whitespace_normal()
                    .child(tr.t("subscriptions").to_owned()),
            )
            .child(
                hint(tr.t("subscriptionsSubtitle"), cx)
                    .max_w(px(510.))
                    .text_color(theme.foreground.opacity(0.76)),
            );
        let intro = h_flex_dir(cx)
            .min_w_0()
            .gap(px(14.))
            .items_start()
            .when(!compact, |d| d.flex_1())
            .when(compact, |d| d.w_full())
            .child(symbol)
            .child(copy);
        let tools = h_flex_dir(cx)
            .flex_wrap()
            .gap_2()
            .child(
                button("backup-sub", tr.t("backupSubscriptions"))
                    .icon(Lucide::Download)
                    .with_size(Size::Medium)
                    .disabled(feeds.rows.is_empty())
                    .on_click(cx.listener(|this, _, _, cx| this.backup(true, cx))),
            )
            .child(
                button("import-sub", tr.t("importSubscriptions"))
                    .icon(Lucide::Upload)
                    .with_size(Size::Medium)
                    .disabled(!feeds.loaded || self.saving)
                    .on_click(cx.listener(|this, _, _, cx| this.backup(false, cx))),
            );
        let layout = if compact {
            v_flex().items_start().gap_3().p_4()
        } else {
            h_flex_dir(cx).gap_4().px_6().py_5()
        };
        layout
            .w_full()
            .min_w_0()
            .flex_none()
            .rounded(px(18.))
            .border_1()
            .border_color(theme.border.blend(blue.opacity(0.24)))
            .bg(theme.secondary.blend(blue.opacity(0.12)))
            .child(intro)
            .child(tools)
    }

    fn render_editor(&self, tr: &Translations, compact: bool, cx: &Context<Self>) -> Div {
        let expanded = self.form.is_some() && !self.collapsed;
        let edit = self.form.as_ref().is_some_and(|f| f.edit.is_some());
        let title = tr
            .t(if edit {
                "configureSubscription"
            } else {
                "addSubscription"
            })
            .to_owned();
        let blue = cx.theme().primary;
        let badge = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(30.))
            .rounded(px(9.))
            .bg(blue.opacity(if expanded { 0.24 } else { 0.16 }))
            .text_color(blue)
            .child(rotating_icon(
                "sub-plus",
                Icon::new(Lucide::Plus),
                if expanded {
                    std::f32::consts::FRAC_PI_4
                } else {
                    0.
                },
                cx,
            ));
        let toggle = BaseButton::new("new-sub")
            .accessibility_label(title.clone())
            .flex_row_dir(cx)
            .items_center()
            .w_full()
            .gap_2p5()
            .cursor_pointer()
            .rounded(px(9.))
            .border_1()
            .border_color(cx.theme().transparent)
            .focus_visible(move |s| s.border_color(blue))
            .hover(move |s| s.text_color(blue))
            .child(badge)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_bold()
                    .text_size(rems(1.05))
                    .child(title),
            )
            .child(rotating_icon(
                "sub-arrow",
                Icon::new(IconName::ChevronDown),
                if expanded { std::f32::consts::PI } else { 0. },
                cx,
            ))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.saving {
                    return;
                }
                if this.form.is_none() {
                    this.show_form(None, window, cx)
                } else {
                    this.collapsed = !this.collapsed;
                }
                cx.notify();
            }));
        let mut editor = disclosure("sub-editor", expanded, cx).child(toggle);
        if let Some(form) = &self.form {
            editor = editor.content(
                div()
                    .id("subscription-form")
                    .test_support()
                    .pt_3()
                    .child(form.render(tr, self.saving, compact, cx)),
            );
        }
        panel(cx)
            .rounded(px(16.))
            .when(!compact, |d| d.px_6().py_5())
            .child(editor)
    }

    fn render_empty(&self, tr: &Translations, cx: &Context<Self>) -> Div {
        let blue = cx.theme().primary;
        let icon = div()
            .flex()
            .rounded_full()
            .p_3()
            .bg(blue.opacity(0.12))
            .text_color(blue)
            .child(Icon::new(AppIcon::NavSubscriptions).size_6());
        panel(cx)
            .items_center()
            .text_center()
            .gap_2()
            .py_8()
            .child(icon)
            .child(
                div()
                    .font_bold()
                    .child(tr.t("noSubscriptionsYet").to_owned()),
            )
            .child(hint(tr.t("noSubscriptionsHint"), cx))
            .child(
                button("first-sub", tr.t("addFirstSubscription"))
                    .primary()
                    .with_size(Size::Medium)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.form.is_none() {
                            this.show_form(None, window, cx)
                        }
                        this.collapsed = false;
                        this.scroll.handle().set_offset(Default::default());
                        if let Some(form) = &this.form {
                            form.focus_url(window, cx)
                        }
                        cx.notify();
                    })),
            )
    }

    fn sync_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = &self.state.read(cx).feeds.rows;
        let current: HashMap<_, _> = rows.iter().map(|row| (&row.id, row)).collect();
        if let Some(id) = self.form.as_ref().and_then(|form| form.edit.as_ref())
            && !current.contains_key(id)
        {
            self.form = None;
        }
        self.folders.retain(|id, _| current.contains_key(id));
        self.selections
            .retain(|id, _| current.get(id).is_some_and(|row| row.missing.is_some()));

        // Keep unsaved edits when only download status changes.
        let changed: Vec<_> = rows
            .iter()
            .filter(|row| {
                self.folders
                    .get(&row.id)
                    .is_none_or(|(saved, _)| saved != &row.settings.directory)
            })
            .map(|row| (row.id.clone(), row.settings.directory.clone()))
            .collect();
        for (id, dir) in changed {
            if let Some(form) = &self.form
                && form.edit.as_ref() == Some(&id)
                && self
                    .folders
                    .get(&id)
                    .is_some_and(|(saved, _)| form.directory.read(cx).value().as_str() == saved)
            {
                form.directory
                    .update(cx, |input, cx| input.set_value(dir.clone(), window, cx));
            }
            let input = cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(dir.clone(), window, cx);
                input
            });
            self.folders.insert(id, (dir, input));
        }
    }

    fn render_folder(&self, row: &Snapshot, tr: &Translations, cx: &Context<Self>) -> Div {
        let id = &row.id;
        // A frame can run before the state observer creates the input.
        let Some((dir, input)) = self.folders.get(id) else {
            return hint(&row.settings.directory, cx);
        };
        let field = Input::new(input);
        let input = input.clone();
        let path = dir.clone();
        let open = Button::new(format!("open-{id}"))
            .icon(IconName::FolderOpen)
            .cursor_pointer()
            .outline()
            .tooltip(tr.t("openDownloadFolder").to_owned())
            .on_click(cx.listener(move |this, _, _, cx| {
                if !Path::new(&path).is_dir() || open::that_detached(&path).is_err() {
                    this.notice = Some((
                        this.state
                            .read(cx)
                            .translations
                            .t("unableToAccessDir")
                            .into(),
                        true,
                    ));
                    cx.notify();
                }
            }));
        let browse_id = id.clone();
        let browse = button(format!("pick-{id}"), tr.t("chooseFolder")).on_click(cx.listener(
            move |this, _, window, cx| this.pick_folder(Some(browse_id.clone()), window, cx),
        ));
        let save_id = id.clone();
        let save = button(format!("save-{id}"), tr.t("saveFolder")).on_click(cx.listener(
            move |this, _, _, cx| {
                this.send(
                    Action::Directory(save_id.clone(), input.read(cx).value().to_string()),
                    cx,
                )
            },
        ));
        let path = h_flex_dir(cx)
            .gap_2()
            .flex_1()
            .min_w(px(180.))
            .child(div().min_w_0().flex_1().child(field))
            .child(open);
        h_flex_dir(cx)
            .gap_2()
            .flex_wrap()
            .child(path)
            .child(browse)
            .child(save)
    }

    fn render_actions(&self, row: &Snapshot, tr: &Translations, cx: &Context<Self>) -> Div {
        let id = &row.id;
        let busy = row.status.busy();
        let edit_id = id.clone();
        let edit = button(
            format!("configureSubscription-{id}"),
            tr.t("configureSubscription"),
        )
        .disabled(self.saving)
        .on_click(
            cx.listener(move |this, _, window, cx| this.show_form(Some(&edit_id), window, cx)),
        );
        let check_id = id.clone();
        let check = button(format!("checkNow-{id}"), tr.t("checkNow"))
            .disabled(busy || !row.enabled)
            .on_click(
                cx.listener(move |this, _, _, cx| this.send(Action::Check(check_id.clone()), cx)),
            );
        let scan_id = id.clone();
        let scan = button(format!("scanForVideos-{id}"), tr.t("scanForVideos"))
            .disabled(busy)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selections.remove(&scan_id);
                this.send(Action::Scan(scan_id.clone()), cx)
            }));
        let toggle_id = id.clone();
        let initial_scope = row.first_check_includes_older;
        let enable = !row.enabled;
        let key = if enable { "resume" } else { "pause" };
        let toggle = button(format!("{key}-{id}"), tr.t(key)).on_click(cx.listener(
            move |this, _, window, cx| {
                if enable && let Some(older) = initial_scope {
                    this.confirm_resume(toggle_id.clone(), older, window, cx);
                } else {
                    this.send(Action::Enable(toggle_id.clone(), enable), cx);
                }
            },
        ));
        let remove_id = id.clone();
        let remove = Button::new(format!("remove-{id}"))
            .danger()
            .cursor_pointer()
            .with_size(Size::Small)
            .label(tr.t("remove").to_owned())
            .on_click(
                cx.listener(move |this, _, window, cx| this.confirm_remove(&remove_id, window, cx)),
            );
        h_flex_dir(cx)
            .flex_wrap()
            .gap_2()
            .children([edit, check, scan, toggle, remove])
    }

    fn render_scan(
        &self,
        row: &Snapshot,
        entries: &[Entry],
        tr: &Translations,
        cx: &Context<Self>,
    ) -> Div {
        const PAGE: usize = 20;
        let id = &row.id;
        let selection = self.selections.get(id);
        let count = selection.map_or(0, |s| s.ids.len());
        let page = selection
            .map_or(0, |s| s.page)
            .min(entries.len().saturating_sub(1) / PAGE);
        let close_id = id.clone();
        let close = button(format!("close-{id}"), tr.t("close")).on_click(cx.listener(
            move |this, _, _, cx| {
                this.selections.remove(&close_id);
                this.send(Action::CloseScan(close_id.clone()), cx)
            },
        ));
        let title = if entries.is_empty() {
            tr.t("scanNoVideos").into()
        } else {
            format!("{} ({})", tr.t("scanResultsTitle"), entries.len())
        };
        let header = h_flex_dir(cx)
            .flex_wrap()
            .gap_2()
            .justify_between()
            .child(div().font_semibold().child(title))
            .child(close);
        let panel = v_flex()
            .gap_2()
            .min_w_0()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_3()
            .child(header);
        if entries.is_empty() {
            return panel;
        }
        let mut tools = h_flex_dir(cx).flex_wrap().gap_2();
        for (key, all) in [("selectAll", true), ("deselectAll", false)] {
            let id = id.clone();
            let entries = row.missing.clone();
            tools = tools.child(
                button(format!("{key}-{id}"), tr.t(key)).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let sel = this.selections.entry(id.clone()).or_default();
                        sel.ids.clear();
                        if all && let Some(entries) = &entries {
                            sel.ids.extend(entries.iter().map(|e| e.id.clone()))
                        }
                        cx.notify();
                    },
                )),
            );
        }
        let queue_id = id.clone();
        tools = tools.child(
            button(
                format!("queue-{id}"),
                &format!("{} ({count})", tr.t("downloadSelected")),
            )
            .primary()
            .disabled(count == 0 || row.status.busy())
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(sel) = this.selections.get(&queue_id) {
                    this.send(Action::Backfill(queue_id.clone(), sel.ids.clone()), cx)
                }
            })),
        );
        if entries.len() > PAGE {
            let max = entries.len().div_ceil(PAGE);
            tools = tools.child(format!("{} / {max}", page + 1));
            for (label, to) in [
                ("‹", page.saturating_sub(1)),
                ("›", (page + 1).min(max - 1)),
            ] {
                let id = id.clone();
                tools = tools.child(
                    button(format!("page-{label}-{id}"), label)
                        .disabled(to == page)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selections.entry(id.clone()).or_default().page = to;
                            cx.notify();
                        })),
                );
            }
        }
        let page_entries = entries.iter().skip(page * PAGE).take(PAGE);
        let items = v_flex()
            .gap_2()
            .min_w_0()
            .children(page_entries.map(|entry| {
                let checked = selection.is_some_and(|s| s.ids.contains(&entry.id));
                self.render_scan_entry(id, entry, checked, cx)
            }));
        panel.child(tools).child(items)
    }

    fn render_scan_entry(&self, id: &str, entry: &Entry, checked: bool, cx: &Context<Self>) -> Div {
        let id = id.to_owned();
        let entry_id = entry.id.clone();
        let check = Checkbox::new(format!("missing-{id}-{entry_id}"))
            .cursor_pointer()
            .checked(checked)
            .accessibility_label(entry.title.clone())
            .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                let sel = this.selections.entry(id.clone()).or_default();
                if *checked {
                    sel.ids.insert(entry_id.clone());
                } else {
                    sel.ids.remove(&entry_id);
                }
                cx.notify();
            }));
        let text = v_flex()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .child(entry.title.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(entry.url.clone()),
            );
        h_flex_dir(cx).gap_2().min_w_0().child(check).child(text)
    }

    fn render_row(&self, row: &Snapshot, tr: &Translations, cx: &Context<Self>) -> Div {
        let folder = self.render_folder(row, tr, cx);
        let theme = cx.theme();
        let (key, color) = match row.status {
            Status::Checking => ("statusChecking", theme.info),
            Status::Scanning => ("statusScanning", theme.info),
            Status::Downloading => ("statusDownloading", theme.info),
            Status::Error(_) => ("statusError", theme.danger),
            Status::Idle if !row.enabled => ("paused", theme.muted_foreground),
            Status::Idle => ("statusIdle", theme.muted_foreground),
        };
        let badge = div()
            .flex_none()
            .font_semibold()
            .text_xs()
            .rounded_full()
            .border_1()
            .border_color(color.opacity(0.3))
            .px_2()
            .py_1()
            .bg(color.opacity(0.13))
            .text_color(color)
            .child(tr.t(key).to_owned());
        let name = display_name(row);
        let title = v_flex()
            .min_w_0()
            .flex_1()
            .gap_1()
            .child(
                div()
                    .font_semibold()
                    .whitespace_normal()
                    .child(name.clone()),
            )
            .when(name != row.url, |title| title.child(hint(&row.url, cx)));
        let header = h_flex_dir(cx)
            .gap_3()
            .items_start()
            .child(title)
            .child(badge);
        let date = row
            .last_checked_at
            .map(|ms| {
                let mut iso = format_iso_utc(ms).replace('T', " ");
                iso.truncate(16);
                format!("{iso} UTC")
            })
            .unwrap_or_else(|| tr.t("neverChecked").into());
        let stat = |key: &str, value: String| {
            v_flex()
                .flex_1()
                .min_w(px(136.))
                .gap_1()
                .child(hint(tr.t(key), cx).text_xs())
                .child(
                    div()
                        .font_semibold()
                        .text_sm()
                        .whitespace_normal()
                        .child(value),
                )
        };
        let meta = h_flex_dir(cx)
            .flex_wrap()
            .gap_3()
            .rounded(px(9.))
            .p_3()
            .bg(theme.muted.opacity(0.5))
            .child(stat("lastChecked", date))
            .child(stat("pendingCount", row.pending_count.to_string()))
            .child(stat(
                "subscriptionInterval",
                interval_label(row.settings.interval_minutes, tr),
            ));
        let destination = v_flex()
            .min_w_0()
            .gap_1p5()
            .child(
                hint(tr.t("destinationFolder"), cx)
                    .text_xs()
                    .font_semibold(),
            )
            .child(folder);
        let mut card = panel(cx).child(header).child(meta).child(destination);
        if let Status::Error(e) = &row.status {
            card = card.child(hint(tr.t(e), cx).text_color(theme.danger))
        }
        if let Some(entries) = &row.missing {
            card = card.child(self.render_scan(row, entries, tr, cx))
        }
        card.child(self.render_actions(row, tr, cx))
    }

    fn render_list(&self, rows: &[Snapshot], tr: &Translations, cx: &Context<Self>) -> Div {
        let heading = div()
            .text_size(rems(1.05))
            .font_bold()
            .child(tr.t("yourSubscriptions").to_owned());
        let mut list = v_flex().min_w_0().gap_3().child(heading);
        if rows.is_empty() {
            return list.child(self.render_empty(tr, cx));
        }
        for row in rows {
            let card = self.render_row(row, tr, cx);
            list = if cx.reduce_motion() {
                list.child(card)
            } else {
                list.child(
                    card.with_animation(
                        format!("subscription-enter-{}", row.id),
                        Animation::new(Duration::from_millis(180))
                            .with_easing(|t| 1. - (1. - t).powi(3)),
                        |card, t| card.opacity(t).relative().top(px(6. * (1. - t))),
                    ),
                )
            }
        }
        list
    }
}

impl Render for SubscriptionsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = self.state.read(cx);
        let tr = &st.translations;
        let compact = window.viewport_size().width <= px(980.);
        let mut body = v_flex()
            .w_full()
            .max_w(px(980.))
            .min_w_0()
            .flex_none()
            .gap(px(if compact { 16. } else { 22. }))
            .child(self.render_header(tr, compact, cx));
        if let Some((msg, error)) = &self.notice {
            body = body.child(hint(msg, cx).text_color(if *error {
                cx.theme().danger
            } else {
                cx.theme().success
            }));
        }
        if let Some(err) = &st.feeds.error {
            body = body.child(
                hint(&format!("{} - {err}", tr.t("subscriptionsLoadError")), cx)
                    .text_color(cx.theme().danger),
            );
        } else if !st.feeds.loaded {
            body = body.child(hint(tr.t("loadingSubscriptions"), cx));
        } else {
            body = body.child(self.render_editor(tr, compact, cx));
            body = body.child(self.render_list(&st.feeds.rows, tr, cx));
        }
        let content = v_flex()
            .flex_none()
            .w_full()
            .items_center()
            .p_5()
            .child(body);
        let scroll = v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .smooth_y_scrollbar()
            .with_auto_scroll(&self.scroll, false)
            .child(content);
        v_flex()
            .id("subscriptions-page")
            .test_support()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .text_color(cx.theme().foreground)
            .child(scroll)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, size, test::TestWindowExt as _};

    #[gpui_kit::test]
    fn folder_draft_survives_status_updates_until_directory_changes(cx: &mut TestAppContext) {
        use ytdownloader_core::subscriptions::Settings;

        cx.update(gpui_kit::init);
        let (win, view) =
            crate::ui_tests::open_test_window(cx, size(px(980.), px(800.)), |window, cx| {
                let state = cx.new(|_| {
                    let mut st = AppState::new_for_test();
                    st.feeds.loaded = true;
                    st.feeds.rows.push(Snapshot {
                        id: "channel".into(),
                        url: "https://www.youtube.com/@example".into(),
                        title: "Channel".into(),
                        settings: Settings {
                            directory: "original".into(),
                            name: String::new(),
                            interval_minutes: 30,
                            download_options: Default::default(),
                        },
                        first_check_includes_older: None,
                        enabled: true,
                        last_checked_at: None,
                        pending_count: 0,
                        status: Status::Idle,
                        missing: None,
                    });
                    st
                });
                cx.new(|cx| SubscriptionsView::new(state, window, cx))
            });
        let state = view.read_with(cx, |view, _| view.state.clone());
        cx.update_window(*win, |_, window, cx| {
            view.update(cx, |view, cx| view.show_form(Some("channel"), window, cx));
            let input = view.read(cx).folders["channel"].1.clone();
            input.update(cx, |input, cx| input.set_value("draft", window, cx));
            state.update(cx, |st, cx| {
                st.feeds.rows[0].status = Status::Checking;
                cx.notify();
            });
        })
        .unwrap();
        let folder = |view: &SubscriptionsView, cx: &App| {
            view.folders["channel"].1.read(cx).value().to_string()
        };
        assert_eq!(view.read_with(cx, folder), "draft");
        view.update(cx, |view, _| view.saving = true);
        state.update(cx, |st, cx| {
            cx.emit(Notice::Saved("subscriptionSettingsSaved"));
            cx.emit(Notice::Error("unrelated error".into()));
            let mut other = st.feeds.rows[0].clone();
            other.id = "other".into();
            st.feeds.rows.push(other);
            cx.notify();
        });
        assert!(view.read_with(cx, |view, _| view.saving && view.form.is_some()));
        view.update(cx, |view, _| view.saving = false);
        state.update(cx, |st, cx| {
            st.feeds.rows.pop();
            st.feeds.rows[0].settings.directory = "saved".into();
            cx.notify();
        });
        assert_eq!(view.read_with(cx, folder), "saved");
        assert!(view.read_with(cx, |view, cx| matches!(
            view.form.as_ref().map(|form| form.action(cx)),
            Some(Action::Configure(_, settings)) if settings.directory == "saved"
        )));
        state.update(cx, |st, cx| {
            st.feeds.rows.clear();
            cx.notify();
        });
        assert!(view.read_with(cx, |view, _| view.folders.is_empty() && view.form.is_none()));
    }

    #[gpui_kit::test]
    fn animated_advanced_fields_stay_centered(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
        });
        let (win, _) =
            crate::ui_tests::open_test_window(cx, size(px(1440.), px(1080.)), |window, cx| {
                let state = cx.new(|_| {
                    let mut st = AppState::new_for_test();
                    st.feeds.loaded = true;
                    st
                });
                cx.new(|cx| SubscriptionsView::new(state, window, cx))
            });
        cx.update_window(*win, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.click("toggle-advanced", cx);
            window.render_frame(cx);
        })
        .unwrap();
        for _ in 0..24 {
            cx.executor().advance_clock(Duration::from_millis(24));
            cx.update_window(*win, |_, window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
                let header = window.find("toggle-advanced").bounds();
                let fields = window.find("advanced-languages").bounds();
                assert!(
                    (header.center().x - fields.center().x).abs() < px(2.),
                    "{header:?} {fields:?}"
                );
            })
            .unwrap();
        }
    }

    #[gpui_kit::test]
    fn compact_editor_preserves_scope_and_keeps_actions_in_bounds(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let (win, view) =
            crate::ui_tests::open_test_window(cx, size(px(540.), px(1080.)), |window, cx| {
                let state = cx.new(|_| {
                    let mut st = AppState::new_for_test();
                    st.feeds.loaded = true;
                    st
                });
                cx.new(|cx| SubscriptionsView::new(state, window, cx))
            });
        cx.update_window(*win, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let form = window.find("subscription-form").bounds();
            for key in [
                "scope-new",
                "scope-all",
                "choose-folder",
                "toggle-advanced",
                "save-sub",
            ] {
                let b = window.find(key).bounds();
                assert!(
                    b.left() >= form.left() && b.right() <= form.right() && b.size.height > px(10.),
                    "{key} {b:?} {form:?}"
                );
            }
            window.click("scope-all", cx);
            window.render_frame(cx);
            window.click("new-sub", cx);
            window.render_frame(cx);
            assert!(window.try_find("subscription-form").is_none());
            window.click("new-sub", cx);
            window.render_frame(cx);
            assert!(matches!(
                view.read(cx).form.as_ref().map(|f| f.action(cx)),
                Some(Action::Add(_, _, true))
            ));
            window.click("toggle-advanced", cx);
            window.render_frame(cx);
            assert!(window.find("subscription-form").bounds().size.height > form.size.height);
            window.click("save-sub", cx);
            view.update(cx, |view, cx| {
                assert!(view.saving);
                view.show_form(None, window, cx);
                assert!(matches!(
                    view.form.as_ref().map(|form| form.action(cx)),
                    Some(Action::Add(_, _, true))
                ));
            });
        })
        .unwrap();
    }
}
