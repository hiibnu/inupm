//! Offers to take back a change to what a project or a page keeps.

use gpui_kit::{App, Entity, SharedString, Window, component::WindowExt};
use inupm_domain::{SetupChange, Task, TaskId, Workspace};
use inupm_ui::{notice, status_label, text, text_with, undo_button};

/// Identifies the notification about such a change.
struct SetupChanged;

/// Says what happened, with a button that takes it back. `changes` go back
/// together, the last one first.
pub fn offer_setup_undo(
    workspace: &Entity<Workspace>,
    words: SharedString,
    changes: Vec<SetupChange>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(first) = changes.first() else {
        return;
    };
    // The same thing changed again replaces the older words.
    let key = SharedString::from(format!("{first:?}"));
    let workspace = workspace.clone();
    let undo = notice(move || words.clone())
        .id1::<SetupChanged>(key)
        .action(undo_button("undo-setup", move |window, cx| {
            let is_back = workspace.update(cx, |workspace, cx| {
                cx.notify();
                let mut changes = changes.iter().rev();
                let standard = |kind| status_label(kind).to_string();
                changes.all(|change| workspace.undo_setup_called(*change, &standard))
            });
            if !is_back {
                let sorry = notice(|| text("name.not_back")).autohide(true);
                window.push_notification(sorry, cx);
            }
        }))
        .autohide(true);
    window.push_notification(undo, cx);
}

/// Identifies the notification that a task stays as it is.
struct Refused;

/// Why nobody here changes a task.
pub fn why_fixed(task: &Task, data: &Workspace) -> &'static str {
    if data.is_project_open(task.project) {
        "project.task_read_only"
    } else {
        "project.task_archived"
    }
}

/// Whether nothing about one of these tasks changes, because its project was
/// archived while a dialog or a way back stood open. Says so.
pub fn refuse_archived(
    workspace: &Entity<Workspace>,
    tasks: &[TaskId],
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let data = workspace.read(cx);
    let mut tasks = tasks.iter().filter_map(|id| data.task(*id));
    let Some(task) = tasks.find(|task| !data.can_change_task(task.id)) else {
        return false;
    };
    let (id, key, why) = (
        task.id,
        SharedString::from(&task.key),
        why_fixed(task, data),
    );
    let refusal = notice(move || text_with(why, "key", &key));
    let refusal = refusal.id1::<Refused>(("fixed", id.0));
    window.push_notification(refusal.autohide(true), cx);
    true
}
