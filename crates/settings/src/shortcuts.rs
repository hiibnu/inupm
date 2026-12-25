use gpui_kit::{
    App, IntoElement, Keystroke, ParentElement, Styled,
    component::{h_flex, kbd::Kbd, v_flex},
};
use inupm_ui::text;

use crate::controls::{block, row, rows};

/// Shortcuts that work in one part of the application.
pub struct ShortcutGroup {
    /// Locale key.
    pub title: &'static str,
    /// Locale key of what happens, and every keystroke that does it.
    pub items: &'static [(&'static str, &'static [&'static str])],
}

pub fn render(groups: &'static [ShortcutGroup], cx: &App) -> impl IntoElement {
    v_flex().gap_10().children(groups.iter().map(|group| {
        block(group.title, None, cx).child(rows(
            group.items.iter().map(|(label, keys)| {
                let keys = keys
                    .iter()
                    .filter_map(|keys| Keystroke::parse(keys).ok())
                    .map(Kbd::new);
                row(text(label), None, h_flex().gap_2().children(keys), cx)
            }),
            cx,
        ))
    }))
}
