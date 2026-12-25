//! What people were asked to approve for a task, in its panel.

use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, Styled, TestSupportExt, WeakEntity,
    component::v_flex,
};
use inupm_chat::approval_slip;
use inupm_domain::{Task, Workspace};
use inupm_ui::text;

use crate::Shell;

use super::heading;

/// Only once there is something. The first one is asked for at the end of the
/// panel.
pub(super) fn render(
    task: &Task,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let slips: Vec<_> = data
        .approvals_on(task.id)
        .into_iter()
        .map(|approval| {
            let shell = shell.clone();
            approval_slip(
                approval,
                data,
                false,
                move |id, window, cx| {
                    let shell = shell.clone();
                    // The shell reads this panel, so this update ends first.
                    window.defer(cx, move |window, cx| {
                        // An error means the window closed.
                        _ = shell.update(cx, |shell, cx| {
                            shell.open_approval(id, false, window, cx);
                        });
                    });
                },
                cx,
            )
        })
        .collect();
    (!slips.is_empty()).then(|| {
        v_flex()
            .id("task-approvals")
            .test_support()
            .gap_3()
            .child(heading(text("approval.for_task")))
            .child(v_flex().gap_2().children(slips))
    })
}
