//! What people do with a whole task: move it, copy it, and tie it to people
//! and other tasks. Everything here can be undone.

use std::cell::Cell;

use gpui_kit::{
    App, AppContext, Context, Focusable, ParentElement, SharedString, Styled, Window,
    component::{ActiveTheme, WindowExt, v_flex},
    div, px,
};
use inupm_channels::PeoplePicker;
use inupm_chat::TaskFinder;
use inupm_domain::{
    MemberId, PlaceChange, ProjectId, Relation, RelationChange, RelationProblem, TaskId, Workspace,
};
use inupm_tasks::{TaskAction, menus};
use inupm_ui::{RoomyDialog, TypeScale, notice, text_with, text_with_all, undo_button};

use super::Shell;
use crate::{panel::Panel, relate_form::RelateForm};

/// Identify the notifications that offer undo.
struct Placed;
struct Copied;
struct Related;
/// Identifies a notification that explains why something did not happen.
struct Refused;

impl Shell {
    pub fn act_on_task(
        &mut self,
        task: TaskId,
        action: TaskAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !action.is_offered(self.workspace.read(cx)) {
            return;
        }
        if action.needs_others() && self.workspace.read(cx).is_private_task(task) {
            self.refuse("private.no_others", task, window, cx);
            return;
        }
        if !action.only_reads() && self.refuse_archived(task, window, cx) {
            return;
        }
        match action {
            TaskAction::Helpers => self.open_helpers(task, window, cx),
            TaskAction::Relate => self.open_relate(task, window, cx),
            TaskAction::Join => self.open_join(task, window, cx),
            TaskAction::Leave => self.leave_whole(task, window, cx),
            TaskAction::MoveTo(to) => self.move_to_project(task, to, window, cx),
            TaskAction::Duplicate => self.duplicate(task, false, window, cx),
            TaskAction::DuplicateWithParts => self.duplicate(task, true, window, cx),
            TaskAction::SaveAsTemplate => self.save_as_template(task, window, cx),
            TaskAction::Share => self.open_share(task, window, cx),
            TaskAction::AskApproval => self.ask_approval_for(task, window, cx),
            TaskAction::Delete => self.delete_task(task, window, cx),
        }
    }

    fn key_of(&self, task: TaskId, cx: &App) -> SharedString {
        let task = self.workspace.read(cx).task(task);
        task.map_or_default(|task| (&task.key).into())
    }

    /// Says in one sentence why something did not happen.
    fn refuse(&self, why: &'static str, task: TaskId, window: &mut Window, cx: &mut App) {
        let key = self.key_of(task, cx);
        let refusal = notice(move || text_with(why, "key", &key));
        let refusal = refusal.id1::<Refused>(("refused", task.0));
        window.push_notification(refusal.autohide(true), cx);
    }

    /// Whether nothing about a task changes, because its project was archived
    /// while a dialog or a way back stood open. Says so.
    pub(crate) fn refuse_archived(&self, task: TaskId, window: &mut Window, cx: &mut App) -> bool {
        inupm_tasks::refuse_archived(&self.workspace, &[task], window, cx)
    }

    // People

    fn open_helpers(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(found) = data.task(task) else {
            return;
        };
        let title = text_with("helper.choose", "key", &found.key);
        let helpers: Vec<_> = found.helpers().collect();
        let (owner, project) = (found.owner, found.project);
        // Whoever does not see the project can only stop helping.
        let everyone = data.members().iter().map(|member| member.id);
        let without = everyone
            .filter(|id| *id == owner || !data.sees_project(*id, project) && !helpers.contains(id));
        let without = without.collect();
        let people = cx.new(|cx| {
            let workspace = self.workspace.clone();
            PeoplePicker::new(workspace, without, "channel.find_people", window, cx)
                .starting_with(helpers, cx)
        });
        let then = move |shell: &mut Self,
                         people: &[MemberId],
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            if shell.refuse_archived(task, window, cx) {
                return;
            }
            shell.mark(cx, |workspace| workspace.set_helpers(task, people));
        };
        Self::open_people(people, title, "helper.save", window, cx, then);
    }

    // Projects and wholes

    fn move_to_project(
        &mut self,
        task: TaskId,
        to: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let moved = self.workspace.update(cx, |workspace, cx| {
            let moved = workspace.move_to_project(task, to)?;
            cx.notify();
            Some(moved)
        });
        let Some(moved) = moved else {
            let data = self.workspace.read(cx);
            if data.is_private(to) && !data.can_be_private(task) {
                self.refuse("private.cannot_hide", task, window, cx);
            }
            return;
        };
        let words = text_with("task.moved", "key", &self.key_of(task, cx));
        Self::offer_place(words, task, moved, window, cx);
    }

    /// Asks which task this one becomes a part of.
    fn open_join(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(found) = data.task(task) else {
            return;
        };
        if !data.can_be_part(task) {
            self.refuse("task.has_parts", task, window, cx);
            return;
        }
        let project = data.project(found.project);
        let project = project.map_or_default(|project| SharedString::from(&project.name));
        let title = text_with("task.join_title", "key", &found.key);
        let (workspace, shell) = (self.workspace.clone(), cx.weak_entity());
        let finder = cx.new(|cx| {
            let find = move |data: &Workspace, query: &_| data.possible_wholes(task, query);
            let pick = move |whole, window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| shell.join(task, whole, window, cx));
            };
            TaskFinder::new(workspace, find, pick, window, cx)
        });
        let is_new = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if is_new.replace(false) {
                finder.update(cx, |finder, cx| finder.focus(window, cx));
            }
            let hint = text_with("task.join_hint", "project", &project);
            dialog.w(px(568.)).roomy(
                title.clone(),
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .type_row()
                            .text_color(cx.theme().muted_foreground)
                            .child(hint),
                    )
                    .child(finder.clone()),
            )
        });
    }

    fn join(&mut self, task: TaskId, whole: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_archived(task, window, cx) {
            return;
        }
        let joined = self.workspace.update(cx, |workspace, cx| {
            let joined = workspace.set_parent(task, Some(whole))?;
            cx.notify();
            Some(joined)
        });
        if let Some(joined) = joined {
            let words = text_with("task.joined", "whole", &self.key_of(whole, cx));
            Self::offer_place(words, task, joined, window, cx);
        }
    }

    fn leave_whole(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let whole = self.workspace.read(cx).parent_of(task);
        let whole = whole.map_or_default(|whole| SharedString::from(&whole.key));
        let left = self.workspace.update(cx, |workspace, cx| {
            let left = workspace.set_parent(task, None)?;
            cx.notify();
            Some(left)
        });
        if let Some(left) = left {
            let words = text_with("task.left_whole", "whole", &whole);
            Self::offer_place(words, task, left, window, cx);
        }
    }

    /// Says where a task went, and offers to put it back.
    fn offer_place(
        words: SharedString,
        task: TaskId,
        change: PlaceChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = cx.weak_entity();
        let undo = notice(move || words.clone())
            .id1::<Placed>(("placed", task.0))
            .action(undo_button("undo-place", move |window, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    if shell.refuse_archived(task, window, cx) {
                        return;
                    }
                    let is_back = shell.workspace.update(cx, |workspace, cx| {
                        cx.notify();
                        workspace.undo_place(&change)
                    });
                    if is_back {
                        Self::select_again(task, window, cx);
                    } else if shell.workspace.read(cx).task(task).is_some() {
                        let is_away = shell.workspace.read(cx).left_archived(&change);
                        let why = if is_away {
                            "project.origin_archived"
                        } else {
                            "private.not_back"
                        };
                        shell.refuse(why, task, window, cx);
                    }
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    /// Selects a task that came back to the page, unless the panel shows
    /// another one by now.
    fn select_again(task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        // The page rearranges itself first, once this update ends.
        cx.defer_in(window, move |this, _, cx| {
            if this.shown_task(cx).is_none_or(|shown| shown == task)
                && let Some(tasks) = this.tasks().cloned()
                && tasks.read(cx).holds(task)
            {
                tasks.update(cx, |tasks, cx| tasks.select(task, cx));
            }
        });
    }

    // Copies

    fn duplicate(
        &mut self,
        task: TaskId,
        with_parts: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(found) = self.workspace.read(cx).task(task) else {
            return;
        };
        let title = text_with("task.copy_title", "title", &found.title);
        let copies = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.duplicate_task(task, &title, with_parts)
        });
        let Some(&copy) = copies.first() else {
            return;
        };
        let has_keyboard = matches!(&self.panel, Some(Panel::Task(panel))
            if self.is_panel_open && panel.focus_handle(cx).contains_focused(window, cx));
        // The page rearranges itself first, once this update ends.
        cx.defer_in(window, move |this, window, cx| {
            this.go_on_with(task, copy, has_keyboard, window, cx);
        });
        let key = self.key_of(copy, cx);
        let (shell, workspace) = (cx.weak_entity(), self.workspace.clone());
        let undo = notice(move || text_with("task.duplicated", "key", &key))
            .id1::<Copied>(("copied", copy.0))
            .action(undo_button("undo-duplicate", move |window, cx| {
                // The original is on screen before its copy goes away.
                let is_refused = shell.update(cx, |shell, cx| {
                    let is_refused = shell.refuse_archived(copy, window, cx);
                    if !is_refused {
                        shell.go_on_with(copy, task, false, window, cx);
                    }
                    is_refused
                });
                // An error means the window closed.
                if is_refused.unwrap_or(true) {
                    return;
                }
                menus::edit(&workspace, cx, |data| data.unmake_tasks(&copies));
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    /// Selects and shows a task wherever another one is selected or shown.
    fn go_on_with(
        &mut self,
        from: TaskId,
        to: TaskId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.read(cx).task(to).is_none() {
            return;
        }
        if self.shown_task(cx) == Some(from) {
            self.visit_task(to, window, cx);
            if focus {
                self.open_task(to, true, window, cx);
            }
        } else if let Some(tasks) = self.tasks().cloned()
            && tasks.read(cx).selected() == Some(from)
            && tasks.read(cx).holds(to)
        {
            tasks.update(cx, |tasks, cx| tasks.select(to, cx));
        }
    }

    // Relations

    fn open_relate(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.read(cx).task(task).is_none() {
            return;
        }
        let title = text_with("relation.link", "key", &self.key_of(task, cx));
        let (workspace, shell) = (self.workspace.clone(), cx.weak_entity());
        let form = cx.new(|cx| RelateForm::new(task, workspace, shell, window, cx));
        let is_new = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if is_new.replace(false) {
                form.update(cx, |form, cx| form.focus(window, cx));
            }
            dialog.w(px(568.)).roomy(title.clone(), form.clone())
        });
    }

    /// Ties two tasks together, or says why not.
    pub(crate) fn relate(
        &mut self,
        task: TaskId,
        other: TaskId,
        relation: Relation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<SharedString> {
        if self.refuse_archived(task, window, cx) || self.refuse_archived(other, window, cx) {
            return None;
        }
        let related = self.workspace.update(cx, |workspace, cx| {
            let related = workspace.set_relation(task, other, Some(relation))?;
            cx.notify();
            Ok(related)
        });
        match related {
            Ok(change) => {
                let said = match relation {
                    Relation::Related => "relation.now_related",
                    Relation::Blocks => "relation.now_blocks",
                    Relation::BlockedBy => "relation.now_blocked_by",
                };
                self.offer_relation(said, (task, other), change, window, cx);
                None
            }
            Err(RelationProblem::Circle) => Some(self.say_pair("relation.circle", task, other, cx)),
            Err(RelationProblem::Nothing) => None,
        }
    }

    pub(crate) fn unrelate(
        &mut self,
        task: TaskId,
        other: TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removed = self.workspace.update(cx, |workspace, cx| {
            let removed = workspace.set_relation(task, other, None).ok()?;
            cx.notify();
            Some(removed)
        });
        if let Some(change) = removed {
            self.offer_relation("relation.removed", (task, other), change, window, cx);
        }
    }

    fn say_pair(&self, said: &str, task: TaskId, other: TaskId, cx: &App) -> SharedString {
        let (key, other) = (self.key_of(task, cx), self.key_of(other, cx));
        text_with_all(said, &[("key", &key), ("other", &other)])
    }

    fn offer_relation(
        &self,
        said: &str,
        (task, other): (TaskId, TaskId),
        change: RelationChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let words = self.say_pair(said, task, other, cx);
        let shell = cx.weak_entity();
        let undo = notice(move || words.clone())
            .id1::<Related>(SharedString::from(format!(
                "related-{}-{}",
                task.0, other.0
            )))
            .action(undo_button("undo-relation", move |window, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    if shell.refuse_archived(task, window, cx)
                        || shell.refuse_archived(other, window, cx)
                    {
                        return;
                    }
                    let undone = shell.workspace.update(cx, |workspace, cx| {
                        cx.notify();
                        workspace.undo_relation(change)
                    });
                    if undone == Err(RelationProblem::Circle) {
                        let words = shell.say_pair("relation.not_back", task, other, cx);
                        let refusal = notice(move || words.clone());
                        let refusal = refusal.id1::<Refused>(("refused", task.0));
                        window.push_notification(refusal.autohide(true), cx);
                    }
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }
}
