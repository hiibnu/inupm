//! What stands where messages are not loaded yet.

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, canvas,
    component::{ActiveTheme, h_flex},
};
use inupm_domain::Workspace;
use inupm_ui::{TypeScale, to_come};

/// Loads what is missing as soon as it is on screen, and says why it is not here
/// yet.
pub(crate) fn gap<V: 'static>(
    id: &'static str,
    data: &Workspace,
    view: WeakEntity<V>,
    load: impl Fn(&mut V, &mut Context<V>) + 'static,
    cx: &App,
) -> AnyElement {
    let words = to_come(data);
    h_flex()
        .id(id)
        .test_support()
        .role(Role::Status)
        .aria_label(words.clone())
        .relative()
        .w_full()
        .flex_none()
        .h_12()
        .px_6()
        .justify_center()
        .type_meta()
        .text_color(cx.theme().muted_foreground)
        .child(words)
        .child(
            canvas(
                move |_, window, cx| {
                    window.defer(cx, move |_, cx| {
                        // An error means the view closed.
                        _ = view.update(cx, load);
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .into_any_element()
}
