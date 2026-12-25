//! Making, switching, and following rules.

use std::rc::Rc;

use gpui_kit::{App, AppContext, Context, Entity, Window};
use inupm_domain::{InboxSource, RuleHome, RuleId, RulePlan, RuleSubject, SetupChange, Workspace};
use inupm_tasks::offer_setup_undo;
use inupm_ui::text;

use super::{Panel, Place, Shell, conversations::Form};
use crate::automation::{RuleForm, RulesEvent, RulesView};

/// Where the news of a rule leads: to what it is about, if that is there.
pub(super) fn origin(source: InboxSource, data: &Workspace) -> InboxSource {
    let InboxSource::Run(_, run) = source else {
        return source;
    };
    match data.rule_run(run).map(|run| run.subject) {
        Some(RuleSubject::Task(id)) if data.task(id).is_some() => InboxSource::Task(id),
        Some(RuleSubject::Message(path)) if data.readable(path).is_some() => InboxSource::Message {
            chat: path.chat,
            message: path.id,
            parent: path.parent,
        },
        _ => source,
    }
}

impl Shell {
    /// The page of rules, once it was visited.
    pub fn rules(&self) -> Option<&Entity<RulesView>> {
        self.manage.rules.as_ref()
    }

    /// Opens the page of rules, for one place or for all.
    pub fn open_rules(
        &mut self,
        place: Option<RuleHome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(Place::Automation, window, cx);
        if let Some(page) = &self.manage.rules {
            page.update(cx, |page, cx| page.show_place(place, cx));
        }
    }

    pub(super) fn ensure_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.manage.rules.is_some() {
            return;
        }
        let page = cx.new(|cx| RulesView::new(self.workspace.clone(), cx));
        self.subscriptions.push(
            cx.subscribe_in(&page, window, |this, _, event, window, cx| match *event {
                RulesEvent::Open { rule, focus } => {
                    this.open_rule(rule, focus, window, cx);
                    this.is_animated &= !focus;
                }
                RulesEvent::Peek(id) if this.shown_rule() == Some(id) => {
                    this.close_panel(false, window, cx);
                }
                RulesEvent::Peek(id) => {
                    this.open_rule(id, false, window, cx);
                    this.is_animated = false;
                }
                RulesEvent::Selected(id) => {
                    if this.shown_rule().is_some() {
                        this.open_rule(id, false, window, cx);
                        this.is_animated = false;
                    }
                }
                RulesEvent::New => this.new_rule(None, window, cx),
                RulesEvent::Start(recipe) => {
                    let place = this.rules().and_then(|page| page.read(cx).place());
                    let plan = recipe.plan(place, this.workspace.read(cx));
                    if let Some(plan) = plan {
                        this.open_rule_form(None, plan, window, cx);
                    }
                }
                RulesEvent::Edit(id) => this.edit_rule(id, window, cx),
                RulesEvent::Delete(id) => this.delete_rule(id, window, cx),
                RulesEvent::Switch(id, is_on) => this.switch_rule(id, is_on, window, cx),
            }),
        );
        self.manage.rules = Some(page);
    }

    /// The rule in the open right panel.
    pub fn shown_rule(&self) -> Option<RuleId> {
        match &self.panel {
            Some(Panel::Rule(id)) if self.is_panel_open => Some(*id),
            _ => None,
        }
    }

    pub fn open_rule(
        &mut self,
        id: RuleId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.read(cx).rule(id).is_none() {
            return;
        }
        if self.shown_rule() != Some(id) {
            self.open_panel(Panel::Rule(id), window, cx);
        }
        if focus {
            self.panel_focus.focus(window, cx);
        }
    }

    /// Goes to the page of rules with one of them open.
    pub(super) fn visit_rule(&mut self, id: RuleId, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.read(cx).rule(id).is_none() {
            return;
        }
        self.go(Place::Automation, window, cx);
        if let Some(page) = &self.manage.rules {
            page.update(cx, |page, cx| page.show(id, cx));
        }
        self.open_rule(id, false, window, cx);
    }

    /// Goes to the task or the message that set a rule off.
    pub(crate) fn visit_rule_subject(
        &mut self,
        subject: RuleSubject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match subject {
            RuleSubject::Task(id) => self.visit_task(id, window, cx),
            RuleSubject::Message(path) => self.go_to_path(path, window, cx),
            RuleSubject::Person(..) | RuleSubject::Clock(_) => {}
        }
    }

    /// Opens the form for a new rule, in a place or in the one on the page.
    pub fn new_rule(
        &mut self,
        place: Option<RuleHome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on_page = self.rules().filter(|_| self.place == Place::Automation);
        let on_page = on_page.and_then(|page| page.read(cx).place());
        let plan = RuleForm::blank(place.or(on_page), self.workspace.read(cx));
        if let Some(plan) = plan {
            self.open_rule_form(None, plan, window, cx);
        }
    }

    pub(crate) fn edit_rule(&mut self, id: RuleId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let rule = data
            .rule(id)
            .filter(|rule| data.can_make_rules(rule.plan.home));
        if let Some(plan) = rule.map(|rule| rule.plan.clone()) {
            self.open_rule_form(Some(id), plan, window, cx);
        }
    }

    fn open_rule_form(
        &mut self,
        id: Option<RuleId>,
        plan: RulePlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let form = cx.new(|cx| RuleForm::new(workspace.clone(), plan, window, cx));
        let (field, page) = (form.clone(), self.manage.rules.clone());
        let [title, confirm, done] = if id.is_some() {
            ["rule.edit_title", "goal.save", "rule.saved"]
        } else {
            ["rule.new_title", "rule.create", "rule.created"]
        };
        Form {
            title: text(title),
            confirm,
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let Some(plan) = form.update(cx, |form, cx| form.plan(window, cx)) else {
                    return false;
                };
                let saved = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    match id {
                        Some(id) => workspace.edit_rule(id, &plan).map(|change| (id, change)),
                        None => workspace
                            .make_rule(&plan)
                            .map(|(id, change)| (id, Some(change))),
                    }
                });
                match saved {
                    Ok((id, change)) => {
                        show_on(page.as_ref(), id, cx);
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

    fn change_rule(
        &self,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Workspace) -> Option<SetupChange>,
    ) {
        let change = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            change(workspace)
        });
        let changes = change.into_iter().collect();
        offer_setup_undo(&self.workspace, text(words), changes, window, cx);
    }

    pub(crate) fn switch_rule(
        &mut self,
        id: RuleId,
        is_on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let words = if is_on {
            "rule.switched_on"
        } else {
            "rule.switched_off"
        };
        self.change_rule(words, window, cx, |workspace| {
            workspace.switch_rule(id, is_on)
        });
    }

    pub(crate) fn delete_rule(&mut self, id: RuleId, window: &mut Window, cx: &mut Context<Self>) {
        self.change_rule("rule.deleted", window, cx, |workspace| {
            workspace.delete_rule(id)
        });
    }
}

fn show_on(page: Option<&Entity<RulesView>>, id: RuleId, cx: &mut App) {
    if let Some(page) = page {
        page.update(cx, |page, cx| page.show(id, cx));
    }
}
