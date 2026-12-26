//! Labeled values for the settings and subscription dropdowns.
use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{SelectItem, SelectState};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, SharedString, Window, div,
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
