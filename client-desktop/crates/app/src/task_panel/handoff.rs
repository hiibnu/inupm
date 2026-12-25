//! Who passed the task on last, in its panel.

use gpui_kit::{
    App, Div, IntoElement, ParentElement, Styled,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, v_flex},
    div, rems,
};
use inupm_domain::{Task, Workspace};
use inupm_ui::{PersonToken, TokenSize, TypeScale, text, text_with, when_label};

use super::heading;

pub(super) fn render(task: &Task, workspace: &Workspace, cx: &App) -> impl IntoElement + use<> {
    let section = v_flex().gap_2().child(heading(text("task.handoff")));
    let latest = task.handoffs().last().and_then(|handoff| {
        let from = workspace.member(handoff.from)?;
        let to = workspace.member(handoff.to)?;
        Some((from, to, handoff.at))
    });
    let Some((from, to, at)) = latest else {
        return section.child(block(cx).child(text("task.no_handoff")));
    };
    let names =
        text_with("task.handoff_line", "from", from.first_name()).replace("%{to}", to.first_name());
    section.child(
        block(cx)
            .flex()
            .items_center()
            .gap_2()
            .child(PersonToken::new(from).size(TokenSize::Medium))
            .child(
                Icon::new(AppIcon::ArrowRightLeft)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(PersonToken::new(to).size(TokenSize::Medium))
            .child(div().flex_1().min_w_0().pl_1().child(names))
            .child(
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(cx.theme().muted_foreground)
                    .child(when_label(at, workspace.now())),
            ),
    )
}

/// A quiet block inside the panel.
fn block(cx: &App) -> Div {
    div()
        .p_4()
        .rounded(rems(1.))
        .bg(cx.theme().muted)
        .type_row()
}
