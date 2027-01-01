//! Labeled values for the settings and subscription dropdowns.
use crate::themes::AVAILABLE_THEMES;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::select::{SelectItem, SelectState};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div,
};

#[derive(Clone)]
pub(crate) struct ChoiceItem {
    pub title: SharedString,
    pub value: String,
}

impl SelectItem for ChoiceItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn render(&self, _: &mut Window, _: &mut gpui_kit::App) -> impl IntoElement {
        div()
            .child(self.title())
            .child(crate::app_state::select_option_cursor())
    }
}

pub(crate) fn choice(value: &str, label: &str) -> ChoiceItem {
    ChoiceItem {
        title: SharedString::from(label.to_string()),
        value: value.to_string(),
    }
}

pub(crate) fn make_select<T: 'static>(
    items: Vec<ChoiceItem>,
    selected_value: &str,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Entity<SelectState<Vec<ChoiceItem>>> {
    let idx = items
        .iter()
        .position(|i| i.value == selected_value)
        .map(|i| IndexPath::default().row(i));
    cx.new(|cx| SelectState::new(items, idx, window, cx))
}

pub(crate) fn theme_choices() -> Vec<ChoiceItem> {
    AVAILABLE_THEMES
        .iter()
        .map(|theme| choice(theme.id, theme.label))
        .collect()
}

pub(crate) fn sync_theme_select(
    select: &Entity<SelectState<Vec<ChoiceItem>>>,
    current: &str,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    if select
        .read(cx)
        .selected_value()
        .is_some_and(|id| id.eq_ignore_ascii_case(current))
    {
        return;
    }
    if let Some(index) = AVAILABLE_THEMES
        .iter()
        .position(|theme| theme.id.eq_ignore_ascii_case(current))
    {
        select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(index)), window, cx)
        });
    }
}

/// A compact menu for filters whose choices can change with the data or locale.
pub(crate) fn filter_menu<T: 'static, F: Fn(&mut T, usize, &str) + Copy + 'static>(
    button: Button,
    name: &str,
    labels: Vec<String>,
    selected: usize,
    change: F,
    cx: &Context<T>,
) -> impl IntoElement + use<T, F> {
    let view = cx.weak_entity();
    let value = labels.get(selected).cloned().unwrap_or_default();
    button
        .outline()
        .cursor_pointer()
        .accessibility_label(format!("{name} · {value}"))
        .label(value)
        .dropdown_caret(true)
        .dropdown_menu(move |menu, _, _| {
            labels.iter().enumerate().fold(
                menu.scrollable(true).max_h(gpui_kit::px(320.)),
                |menu, (index, label)| {
                    let view = view.clone();
                    let label = label.clone();
                    menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(index == selected)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    change(this, index, &label);
                                    cx.notify();
                                });
                            }),
                    )
                },
            )
        })
}
