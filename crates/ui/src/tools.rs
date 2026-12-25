use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderOnce, SharedString, Styled, Window, div,
};

/// Controls that appear while the pointer is over their group, or while the
/// keyboard is on one of them.
#[derive(IntoElement)]
pub struct Tools {
    id: ElementId,
    group: SharedString,
    controls: AnyElement,
}

impl Tools {
    pub fn new(
        id: impl Into<ElementId>,
        group: impl Into<SharedString>,
        controls: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            group: group.into(),
            controls: controls.into_any_element(),
        }
    }
}

impl RenderOnce for Tools {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state(self.id, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let has_keyboard = focus.contains_focused(window, cx);
        div()
            .track_focus(&focus)
            // Only the controls may take the keyboard.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            // Unlike an invisible element, this keeps its tab stops.
            .opacity(if has_keyboard { 1. } else { 0. })
            .group_hover(self.group, |style| style.opacity(1.))
            .child(self.controls)
    }
}
