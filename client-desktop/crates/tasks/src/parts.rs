use gpui_kit::{
    App, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, h_flex, tooltip::Tooltip, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Moment, Priority, Task, Workspace};
use inupm_ui::{
    AvatarStack, PersonToken, TokenSize, TypeScale, due_label, priority_label, text_with,
};

use crate::labels::{field_mark, repeat_label};

/// High and urgent work gets an arrow and a word. Normal work gets nothing.
pub fn priority_mark(priority: Priority, cx: &App) -> Option<impl IntoElement + use<>> {
    let icon = match priority {
        Priority::Normal => return None,
        Priority::High => AppIcon::ChevronUp,
        Priority::Urgent => AppIcon::ChevronsUp,
    };
    Some(
        h_flex()
            .flex_none()
            .gap_1()
            .type_meta()
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().foreground)
            .child(Icon::new(icon).xsmall())
            .child(priority_label(priority)),
    )
}

/// The due date, or how late the work is.
pub fn due(task: &Task, now: Moment, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let is_late = task.is_late(now);
    div()
        .flex_none()
        .type_meta()
        .tabular()
        .text_color(if is_late {
            theme.danger
        } else {
            theme.muted_foreground
        })
        .when(is_late, |label| label.font_weight(FontWeight::MEDIUM))
        .children(due_label(task, now))
}

/// Says that a task comes back once it is finished. How often is in the
/// tooltip.
pub fn repeats(task: &Task, cx: &App) -> Option<impl IntoElement + use<>> {
    let repeat = task.repeat()?;
    Some(
        div()
            .id(("task-repeats", task.id.0))
            .test_support()
            .flex_none()
            .tooltip(move |window, cx| Tooltip::new(repeat_label(repeat)).build(window, cx))
            .child(
                Icon::new(AppIcon::Repeat)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            ),
    )
}

/// What a task says in the fields that its project shows, one to a line.
pub fn field_lines(task: &Task, data: &Workspace, cx: &App) -> Option<impl IntoElement + use<>> {
    let fields = data.shown_fields(task);
    let muted = cx.theme().muted_foreground;
    (!fields.is_empty()).then(|| {
        let lines = fields.into_iter().map(|(field, value)| {
            h_flex()
                .gap_2()
                .type_meta()
                .child(
                    div()
                        .flex_none()
                        .max_w(rems(8.))
                        .truncate()
                        .text_color(muted)
                        .child(SharedString::from(&field.name)),
                )
                .child(field_mark(field, value, data, cx))
        });
        v_flex().gap_1p5().children(lines)
    })
}

/// Finished steps out of all steps, if the task has any.
pub fn progress(task: &Task, cx: &App) -> Option<impl IntoElement + use<>> {
    (!task.steps.is_empty()).then(|| {
        h_flex()
            .flex_none()
            .gap_1()
            .type_meta()
            .tabular()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(AppIcon::ListChecks).xsmall())
            .child(format!("{}/{}", task.steps_done(), task.steps.len()))
    })
}

/// Where a task stands among others: the key of the task it is part of, or how
/// many of its own parts are finished.
pub fn family(task: &Task, data: &Workspace, cx: &App) -> Option<impl IntoElement + use<>> {
    let (icon, words) = if let Some(parent) = data.parent_of(task.id) {
        (AppIcon::CornerDownRight, SharedString::from(&parent.key))
    } else {
        let (done, all) = data.subtask_progress(task.id)?;
        (AppIcon::ListTree, format!("{done}/{all}").into())
    };
    Some(
        h_flex()
            .flex_none()
            .gap_1()
            .type_meta()
            .tabular()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(icon).xsmall())
            .child(words),
    )
}

/// The unfinished tasks that hold this one up, by key.
pub fn waits_for(task: &Task, data: &Workspace) -> Option<SharedString> {
    let keys: Vec<_> = data.blockers(task.id).map(|it| &*it.key).collect();
    (!keys.is_empty()).then(|| text_with("relation.waits", "keys", &keys.join(", ")))
}

/// Says that a task waits for another one. Without room for the first key only
/// the icon stays.
pub fn blocked(
    task: &Task,
    data: &Workspace,
    has_room: bool,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let words = waits_for(task, data)?;
    let mut blockers = data.blockers(task.id);
    let key = SharedString::from(&blockers.next()?.key);
    let more = blockers.count();
    Some(
        h_flex()
            .id(("task-waits", task.id.0))
            .test_support()
            .flex_none()
            .gap_1()
            .type_meta()
            .tabular()
            .text_color(cx.theme().muted_foreground)
            .tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx))
            .child(Icon::new(AppIcon::Hourglass).xsmall())
            .when(has_room, |mark| {
                mark.child(key)
                    .when(more > 0, |mark| mark.child(format!("+{more}")))
            }),
    )
}

/// Whose work this is, when the current member only helps with it.
pub fn helping(task: &Task, data: &Workspace) -> Option<SharedString> {
    if task.owner == data.me() || !task.is_worked_on_by(data.me()) {
        return None;
    }
    let owner = data.member(task.owner)?;
    Some(text_with("helper.helping", "name", owner.first_name()))
}

/// The people who help with a task, by full name.
pub fn helpers_named(task: &Task, data: &Workspace) -> Option<String> {
    let names = task.helpers().filter_map(|id| data.member(id));
    let names: Vec<_> = names.map(|helper| &*helper.name).collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// The faces of those who help with a task. `surface` is the colour behind
/// them.
pub fn team(task: &Task, data: &Workspace, shown: usize, surface: Hsla) -> Option<AvatarStack> {
    let helpers: Vec<_> = task.helpers().filter_map(|id| data.member(id)).collect();
    // A number takes the room of a face.
    let shown = if helpers.len() > shown {
        shown.saturating_sub(1)
    } else {
        shown
    };
    let more = helpers.len().saturating_sub(shown);
    let faces = helpers.into_iter().take(shown);
    let faces: Vec<_> = faces
        .map(|helper| PersonToken::new(helper).size(TokenSize::Small))
        .collect();
    (!faces.is_empty()).then(|| AvatarStack::new(faces, more, surface))
}
