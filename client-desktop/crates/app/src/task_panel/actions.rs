//! What can be done with the whole task: the keys, and the buttons at the end of
//! its panel.

use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Styled,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
    },
    rems,
};
use inupm_domain::{Capability, Task, Workspace};
use inupm_tasks::{
    AskApproval, ChooseHelpers, DeleteTask, DuplicateTask, DuplicateWithParts, RelateTask,
    ShareTask, TaskAction, ToggleWhole,
};
use inupm_ui::text;

use super::TaskPanel;

impl TaskPanel {
    pub(super) fn listen_for_acts<E: InteractiveElement>(root: E, cx: &Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &ChooseHelpers, window, cx| {
            this.act(TaskAction::Helpers, window, cx);
        }))
        .on_action(cx.listener(|this, _: &RelateTask, window, cx| {
            this.act(TaskAction::Relate, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleWhole, window, cx| {
            let data = this.workspace.read(cx);
            if let Some(task) = data.task(this.task) {
                this.act(TaskAction::toggle_whole(task, data), window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &DuplicateTask, window, cx| {
            this.act(TaskAction::Duplicate, window, cx);
        }))
        .on_action(cx.listener(|this, _: &DuplicateWithParts, window, cx| {
            this.act(TaskAction::DuplicateWithParts, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ShareTask, window, cx| {
            this.act(TaskAction::Share, window, cx);
        }))
        .on_action(cx.listener(|this, _: &AskApproval, window, cx| {
            this.act(TaskAction::AskApproval, window, cx);
        }))
        .on_action(cx.listener(|this, _: &DeleteTask, window, cx| {
            this.act(TaskAction::Delete, window, cx);
        }))
    }
}

/// The buttons at the end. A task that is a part says so among its properties,
/// where it can also leave.
pub(super) fn render(
    task: &Task,
    data: &Workspace,
    cx: &Context<TaskPanel>,
) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let button = |id: &'static str, icon, name| {
        Button::new(id)
            .ghost()
            .px(rems(0.625))
            .text_color(muted)
            .icon(icon)
            .label(text(name))
    };
    let act = |id, icon, name, action| {
        button(id, icon, name)
            .on_click(cx.listener(move |this, _, window, cx| this.act(action, window, cx)))
    };
    if !data.can_change_task(task.id) {
        let share = TaskAction::Share;
        let share = share
            .is_offered(data)
            .then(|| act("share-task", AppIcon::Forward, "share.action", share));
        return h_flex().ml(rems(-0.625)).children(share);
    }
    let copies = TaskAction::copies(task, data);
    let has_copies = !copies.is_empty();
    let duplicate = if copies.len() > 1 {
        let panel = cx.entity().downgrade();
        button("duplicate-task", AppIcon::Copy, "task.duplicate")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                copies.iter().fold(menu, |menu, (action, name)| {
                    let (panel, action) = (panel.clone(), *action);
                    menu.item(
                        PopupMenuItem::new(text(name)).on_click(move |_, window, cx| {
                            // An error means the panel closed.
                            _ = panel.update(cx, |panel, cx| panel.act(action, window, cx));
                        }),
                    )
                })
            })
            .into_any_element()
    } else {
        act(
            "duplicate-task",
            AppIcon::Copy,
            "task.duplicate",
            TaskAction::Duplicate,
        )
        .into_any_element()
    };
    let is_shared = !data.is_private_task(task.id);
    let has_details = data.offers(Capability::TaskDetails);
    let can_join = data.parent_of(task.id).is_none() && data.can_be_part(task.id);
    h_flex()
        .flex_wrap()
        .gap_1()
        .ml(rems(-0.625))
        .children((is_shared && TaskAction::Share.is_offered(data)).then(|| {
            act(
                "share-task",
                AppIcon::Forward,
                "share.action",
                TaskAction::Share,
            )
        }))
        .children(
            (is_shared && TaskAction::AskApproval.is_offered(data)).then(|| {
                act(
                    "ask-approval",
                    AppIcon::Stamp,
                    "approval.ask",
                    TaskAction::AskApproval,
                )
            }),
        )
        .children(has_copies.then_some(duplicate))
        .children(TaskAction::SaveAsTemplate.is_offered(data).then(|| {
            act(
                "save-template",
                AppIcon::LayoutTemplate,
                "template.save_task",
                TaskAction::SaveAsTemplate,
            )
        }))
        .children((has_details && can_join).then(|| {
            act(
                "join-task",
                AppIcon::ListTree,
                "task.join_whole",
                TaskAction::Join,
            )
        }))
        .child(act(
            "delete-task",
            AppIcon::Trash,
            "task.delete",
            TaskAction::Delete,
        ))
}
