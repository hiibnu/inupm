//! Offers to take back a change to what a project or a page keeps.

use gpui_kit::{App, Entity, SharedString, Window, component::WindowExt};
use inupm_domain::{SetupChange, Workspace};
use inupm_ui::{notice, status_label, text, undo_button};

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
