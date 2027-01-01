//! Goals, from their page, a project, and the switcher.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{App, AppContext, Context, Entity, SharedString, Window, component::WindowExt, px};
use inupm_chat::TaskFinder;
use inupm_domain::{CheckInId, GoalId, GoalPlan, Quarter, SetupChange, TaskId, Workspace};
use inupm_protocol::limits;
use inupm_tasks::offer_setup_undo;
use inupm_ui::{RoomyDialog, notice, text, text_with};

use super::{Panel, Place, Shell, conversations::Form};
use crate::goals::{CheckInForm, GoalForm, GoalsEvent, GoalsView};

impl Shell {
    /// The page of goals, once it was visited.
    pub fn goals(&self) -> Option<&Entity<GoalsView>> {
        self.goals.as_ref()
    }

    pub fn open_goals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Goals, window, cx);
    }

    /// Shows one goal on its page, with everything about it.
    pub fn visit_goal(&mut self, id: GoalId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_goals(window, cx);
        if let Some(goals) = &self.goals {
            goals.update(cx, |goals, cx| goals.show(id, cx));
        }
        self.open_goal(id, false, window, cx);
        self.is_animated = false;
    }

    pub(super) fn ensure_goals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.goals.is_some() {
            return;
        }
        let page = cx.new(|cx| GoalsView::new(self.workspace.clone(), cx));
        self.subscriptions.push(
            cx.subscribe_in(&page, window, |this, _, event, window, cx| match *event {
                GoalsEvent::Open { goal, focus } => {
                    this.open_goal(goal, focus, window, cx);
                    this.is_animated &= !focus;
                }
                GoalsEvent::Peek(id) if this.shown_goal() == Some(id) => {
                    this.close_panel(false, window, cx);
                }
                GoalsEvent::Peek(id) => {
                    this.open_goal(id, false, window, cx);
                    this.is_animated = false;
                }
                GoalsEvent::Selected(id) => {
                    if this.shown_goal().is_some() {
                        this.open_goal(id, false, window, cx);
                        this.is_animated = false;
                    }
                }
                GoalsEvent::Turned => {
                    if this.shown_goal().is_some() {
                        this.close_panel(false, window, cx);
                    }
                }
                GoalsEvent::New(quarter) => this.new_goal(quarter, window, cx),
                GoalsEvent::Edit(id) => this.edit_goal(id, window, cx),
                GoalsEvent::CheckIn(id) => this.check_in(id, window, cx),
                GoalsEvent::Delete(id) => this.delete_goal(id, window, cx),
            }),
        );
        self.goals = Some(page);
    }

    /// The goal in the open right panel.
    pub fn shown_goal(&self) -> Option<GoalId> {
        match self.panel {
            Some(Panel::Goal(id)) if self.is_panel_open => Some(id),
            _ => None,
        }
    }

    /// Shows a goal in the right panel, which also marks it as read.
    pub fn open_goal(
        &mut self,
        id: GoalId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_goal(id, window, cx);
        self.mark(cx, |workspace| workspace.read_goal(id));
        if focus && self.shown_goal() == Some(id) {
            self.panel_focus.focus(window, cx);
        }
    }

    pub(super) fn show_goal(&mut self, id: GoalId, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.read(cx).goal(id).is_some() && self.shown_goal() != Some(id) {
            self.open_panel(Panel::Goal(id), window, cx);
        }
    }

    /// Changes something about goals and offers to undo it. False if nothing
    /// changed.
    fn change_goals(
        &self,
        words: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Workspace) -> Option<SetupChange>,
    ) -> bool {
        let change = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            change(workspace)
        });
        let is_changed = change.is_some();
        let changes = change.into_iter().collect();
        offer_setup_undo(&self.workspace, words, changes, window, cx);
        is_changed
    }

    /// Opens the form for a new goal in the quarter on the page, or in this one.
    pub fn new_goal_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.goals.as_ref().filter(|_| self.place == Place::Goals);
        let quarter = page.map(|page| page.read(cx).quarter());
        let quarter = quarter.unwrap_or_else(|| Quarter::of(self.workspace.read(cx).now()));
        self.new_goal(quarter, window, cx);
    }

    fn new_goal(&mut self, quarter: Quarter, window: &mut Window, cx: &mut Context<Self>) {
        if !self.workspace.read(cx).can_set_goals() {
            return;
        }
        self.open_goal_form(None, quarter, window, cx);
    }

    pub(crate) fn edit_goal(&mut self, id: GoalId, window: &mut Window, cx: &mut Context<Self>) {
        let goal = self.workspace.read(cx).goal(id);
        let Some(plan) = goal.map(|goal| goal.plan.clone()) else {
            return;
        };
        let quarter = plan.quarter;
        self.open_goal_form(Some((id, plan)), quarter, window, cx);
    }

    fn open_goal_form(
        &mut self,
        goal: Option<(GoalId, GoalPlan)>,
        quarter: Quarter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let id = goal.as_ref().map(|(id, _)| *id);
        let form = cx.new(|cx| GoalForm::new(workspace.clone(), quarter, goal, window, cx));
        let (field, page) = (form.clone(), self.goals.clone());
        let [title, confirm, done] = if id.is_some() {
            ["goal.edit_title", "goal.save", "goal.saved"]
        } else {
            ["goal.new", "goal.create", "goal.created"]
        };
        Form {
            title: text(title),
            confirm,
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let plan = form.update(cx, GoalForm::plan);
                let saved = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    workspace.save_goal(id, plan)
                });
                match saved {
                    Ok((goal, change)) => {
                        if let Some(page) = &page {
                            page.update(cx, |page, cx| page.show(goal, cx));
                        }
                        let changes = change.into_iter().collect();
                        offer_setup_undo(&workspace, text(done), changes, window, cx);
                        true
                    }
                    Err(problem) => {
                        form.update(cx, |form, cx| form.refuse(problem, window, cx));
                        false
                    }
                }
            }),
        }
        .open(window, cx);
    }

    pub(crate) fn delete_goal(&mut self, id: GoalId, window: &mut Window, cx: &mut Context<Self>) {
        self.change_goals(text("goal.deleted"), window, cx, |workspace| {
            workspace.delete_goal(id)
        });
    }

    pub(crate) fn check_in(&mut self, id: GoalId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(goal) = self.workspace.read(cx).goal(id).cloned() else {
            return;
        };
        let form = cx.new(|cx| CheckInForm::new(self.workspace.clone(), &goal, window, cx));
        let (field, workspace) = (form.clone(), self.workspace.clone());
        Form {
            title: (&goal.plan.title).into(),
            confirm: "goal.say",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let news = form.update(cx, |form, cx| form.news(window, cx));
                let Some(news) = news else {
                    return false;
                };
                let change = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    workspace.check_in(id, news.status, &news.note, &news.values)
                });
                let Some(change) = change else {
                    form.update(cx, |form, cx| form.refuse(window, cx));
                    return false;
                };
                offer_setup_undo(&workspace, text("goal.said"), vec![change], window, cx);
                true
            }),
        }
        .open(window, cx);
    }

    pub(crate) fn delete_check_in(
        &mut self,
        goal: GoalId,
        id: CheckInId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_goals(text("goal.check_in_deleted"), window, cx, |workspace| {
            workspace.delete_check_in(goal, id)
        });
    }

    pub(crate) fn open_goal_link(
        &mut self,
        id: GoalId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (workspace, shell) = (self.workspace.clone(), cx.weak_entity());
        let finder = cx.new(|cx| {
            let find = move |data: &Workspace, query: &_| data.possible_goal_tasks(id, query);
            let pick = move |task, window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    let is_linked = shell.change_goals(text("goal.linked"), window, cx, |data| {
                        data.link_goal_task(id, task, true)
                    });
                    if !is_linked {
                        let most = limits::GOAL_TASKS.to_string();
                        let sorry = notice(move || text_with("goal.not_linked", "count", &most));
                        window.push_notification(sorry.autohide(true), cx);
                    }
                });
            };
            TaskFinder::new(workspace, find, pick, window, cx)
        });
        let is_new = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if is_new.replace(false) {
                finder.update(cx, |finder, cx| finder.focus(window, cx));
            }
            let title = text("goal.link_task");
            dialog.w(px(568.)).roomy(title, finder.clone())
        });
    }

    pub(crate) fn unlink_goal_task(
        &mut self,
        id: GoalId,
        task: TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_goals(text("goal.unlinked"), window, cx, |workspace| {
            workspace.link_goal_task(id, task, false)
        });
    }
}
