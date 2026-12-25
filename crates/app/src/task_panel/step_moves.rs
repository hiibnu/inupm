//! Steps that change places, by dragging and from the keyboard, and steps that
//! become tasks of their own.

use gpui_kit::{
    Context, DragMoveEvent, IntoElement, Render, SharedString, Window, component::WindowExt,
};
use inupm_domain::{StepId, StepMove, StepTask, TaskId, Workspace};
use inupm_tasks::refuse_archived;
use inupm_ui::{notice, text, text_with, undo_button};

use super::{Entry, TaskPanel};
use crate::{heading::drag_label, reveal::scroll_near_edge};

/// Identify the notifications that offer undo.
struct StepMoved;
struct StepBecameTask;

/// Between two steps: in front of one, or after the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap(pub Option<StepId>);

#[derive(Clone)]
pub struct DraggedStep {
    pub task: TaskId,
    pub id: StepId,
    pub text: SharedString,
}

/// The step under the pointer while dragging.
pub struct StepPreview(pub DraggedStep);

impl Render for StepPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag_label(self.0.text.clone(), cx)
    }
}

impl TaskPanel {
    /// Notes the gap under the pointer. Every row says it for its own halves.
    pub(super) fn drag_over_step(
        &mut self,
        id: StepId,
        event: &DragMoveEvent<DraggedStep>,
        cx: &mut Context<Self>,
    ) {
        let pointer = event.event.position;
        if !event.bounds.contains(&pointer) || event.drag(cx).task != self.task {
            return;
        }
        let gap = if pointer.y < event.bounds.center().y {
            Gap(Some(id))
        } else {
            let task = self.workspace.read(cx).task(self.task);
            let steps = task.map_or_default(|task| task.steps.iter());
            Gap(steps
                .skip_while(|step| step.id != id)
                .nth(1)
                .map(|step| step.id))
        };
        self.set_gap(Some(gap), cx);
    }

    fn set_gap(&mut self, gap: Option<Gap>, cx: &mut Context<Self>) {
        if self.gap != gap {
            self.gap = gap;
            cx.notify();
        }
    }

    /// Forgets the gap once the pointer leaves the list.
    pub(super) fn drag_past_steps(
        &mut self,
        event: &DragMoveEvent<DraggedStep>,
        cx: &mut Context<Self>,
    ) {
        if !event.bounds.contains(&event.event.position) {
            self.set_gap(None, cx);
        }
    }

    /// Scrolls the panel while a step is held near its edge.
    pub(super) fn drag_near_edge(
        &self,
        event: &DragMoveEvent<DraggedStep>,
        cx: &mut Context<Self>,
    ) {
        if scroll_near_edge(&self.scroll, event.bounds, event.event.position) {
            cx.notify();
        }
    }

    pub(super) fn drop_step(
        &mut self,
        dragged: &DraggedStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Gap(before)) = self.gap.take().filter(|_| dragged.task == self.task) else {
            return;
        };
        let id = dragged.id;
        cx.notify();
        self.arrange_step(id, window, cx, |data, task| {
            data.move_step(task, id, before)
        });
    }

    pub(super) fn cancel_step_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.stop_active_drag(window) {
            self.set_gap(None, cx);
        } else {
            cx.propagate();
        }
    }

    pub(super) fn nudge_step(
        &mut self,
        id: StepId,
        is_up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.arrange_step(id, window, cx, |data, task| {
            data.nudge_step(task, id, is_up)
        });
    }

    /// Moves a step and offers to undo it. A run of moves of the same step goes
    /// back at once.
    fn arrange_step(
        &mut self,
        id: StepId,
        window: &mut Window,
        cx: &mut Context<Self>,
        arrange: impl FnOnce(&mut Workspace, TaskId) -> Option<StepMove>,
    ) {
        let (task, workspace) = (self.task, self.workspace.clone());
        let moved = workspace.update(cx, |workspace, cx| {
            let moved = arrange(workspace, task)?;
            cx.notify();
            Some(moved)
        });
        self.rest_on(Entry::Step(id), window, cx);
        let Some(moved) = moved else {
            return;
        };
        Self::reveal_entry(window, cx);
        let moved = moved.after(self.latest_move.take());
        self.latest_move = Some(moved.clone());
        let panel = cx.weak_entity();
        let undo = notice(|| text("step.moved"))
            .id1::<StepMoved>(("step-moved", id.0))
            .action(undo_button("undo-move-step", move |window, cx| {
                if refuse_archived(&workspace, &[task], window, cx) {
                    return;
                }
                // An error means the panel closed, which forgets the run anyway.
                _ = panel.update(cx, |panel, _| panel.latest_move = None);
                workspace.update(cx, |workspace, cx| {
                    if workspace.undo_step_move(&moved) {
                        cx.notify();
                    }
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    /// Makes a task out of a step, or a subtask of this task, and offers to
    /// undo it.
    pub(super) fn convert_step(
        &mut self,
        id: StepId,
        is_part: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (task, workspace) = (self.task, self.workspace.clone());
        let near = self.step_near(id, cx);
        let made = workspace.update(cx, |workspace, cx| {
            let made: StepTask = workspace.make_step_a_task(task, id, is_part)?;
            cx.notify();
            Some(made)
        });
        let Some(made) = made else {
            return;
        };
        self.go_on_near(near, window, cx);
        let key = workspace.read(cx).task(made.made);
        let key = key.map_or_default(|task| SharedString::from(&task.key));
        let said = if is_part {
            "step.now_subtask"
        } else {
            "step.now_task"
        };
        let undo = notice(move || text_with(said, "key", &key))
            .id1::<StepBecameTask>(("step-task", made.made.0))
            .action(undo_button("undo-step-task", move |window, cx| {
                if refuse_archived(&workspace, &[made.made, task], window, cx) {
                    return;
                }
                workspace.update(cx, |workspace, cx| {
                    if workspace.undo_step_task(&made) {
                        cx.notify();
                    }
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }
}
