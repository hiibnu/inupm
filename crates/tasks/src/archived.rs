//! What stands below the tasks of an archived project.

use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled,
    TestSupportExt, Window,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        h_flex,
    },
    div, rems,
};
use inupm_domain::{ProjectId, Workspace};
use inupm_ui::{TypeScale, text};

/// Says why nothing changes here. Whoever may open the project again finds the
/// button for it.
pub fn archived_bar<Reopen>(
    project: ProjectId,
    data: &Workspace,
    reopen: Reopen,
    cx: &App,
) -> impl IntoElement + use<Reopen>
where
    Reopen: Fn(&mut Window, &mut App) + 'static,
{
    let theme = cx.theme();
    let reason = text("project.is_archived");
    let button = data.can_manage_project(project).then(|| {
        Button::new("reopen-project")
            .primary()
            .label(text("project.reopen"))
            .on_click(move |_, window, cx| reopen(window, cx))
    });
    h_flex()
        .id("archived-bar")
        .test_support()
        .role(Role::Group)
        .aria_label(reason.clone())
        .flex_none()
        .min_h(rems(3.75))
        .px_4()
        .py_3()
        .gap_4()
        .flex_wrap()
        .justify_between()
        .rounded(rems(1.))
        .bg(theme.muted)
        .child(
            div()
                .flex_1()
                .min_w(rems(10.))
                .type_row()
                .text_color(theme.muted_foreground)
                .child(reason),
        )
        .children(button)
}
