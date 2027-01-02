//! What a project sets up for itself, and the tasks that templates and
//! rhythms make.

use std::cell::Cell;

use gpui_kit::{
    AppContext, Context, Focusable, ParentElement, SharedString, Styled, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
    },
    prelude::FluentBuilder,
    px,
};
use inupm_domain::{Capability, Permission, ProjectId, RuleHome, TaskId, TemplateId, Workspace};
use inupm_tasks::{
    ask_name, menus,
    project_setup::{ProjectSetup, Section, SetupEvent, template_words},
    refuse_archived,
};
use inupm_ui::{RoomyDialog, date_label, notice, text, text_with, text_with_all, undo_button};

use super::{Place, Scope, Shell, managing_projects::with_manage_buttons};
use crate::switcher::Command;

/// Identify the notifications that offer undo.
struct SetMade;
struct CameBack;
/// Identifies the notification about a new template.
struct TemplateSaved;

impl Shell {
    /// The project on screen, if people work in it.
    pub(super) fn project_here(&self, cx: &gpui_kit::App) -> Option<ProjectId> {
        match self.base(cx) {
            Place::Tasks(Scope::Project(project)) => {
                let is_open = self.workspace.read(cx).is_project_open(project);
                is_open.then_some(project)
            }
            _ => None,
        }
    }

    pub(super) fn project_commands(project: ProjectId, data: &Workspace) -> Vec<Command> {
        let templates = data.templates(project);
        let can_use = data.offers(Capability::Templates) && data.can_work_in(project);
        let templates = templates.filter(|_| can_use);
        let templates = templates.map(|template| Command::UseTemplate(template.id));
        let settings = data.may(Permission::SetUpProjects);
        let settings = settings.then_some(Command::ProjectSettings(project));
        templates.chain(settings).collect()
    }

    /// The same for every other project.
    pub(super) fn more_commands(&self, cx: &gpui_kit::App) -> Vec<Command> {
        let data = self.workspace.read(cx);
        let here = self.project_here(cx);
        let others = data.projects().into_iter().map(|project| project.id);
        let others = others.filter(|project| Some(*project) != here);
        others
            .flat_map(|project| Self::project_commands(project, data))
            .collect()
    }

    /// Opens the statuses, fields, and templates of a project.
    pub fn open_project_setup(
        &mut self,
        project: ProjectId,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let may_set_up = data.may(Permission::SetUpProjects);
        if !may_set_up || !data.is_project_open(project) {
            return;
        }
        let can_manage = data.can_manage_project(project);
        let has_rules = data.can_make_rules(RuleHome::Project(project));
        let workspace = self.workspace.clone();
        let setup = cx.new(|cx| ProjectSetup::new(workspace, project, section, window, cx));
        cx.subscribe_in(&setup, window, |this, _, event, window, cx| match *event {
            SetupEvent::Use(template) => {
                // This gives the keyboard back to where it was, which the next
                // dialog remembers.
                window.close_dialog(cx);
                this.start_from_template(template, window, cx);
            }
        })
        .detach();
        let is_new = Cell::new(true);
        let (shell, workspace) = (cx.weak_entity(), self.workspace.clone());
        window.open_dialog(cx, move |dialog, window, cx| {
            // It may get another name from here.
            let name = workspace.read(cx).project(project);
            let name = name.map_or("", |project| &project.name);
            let title = text_with("project.settings_of", "name", name);
            let (shell, managing) = (shell.clone(), shell.clone());
            if is_new.replace(false) {
                setup.focus_handle(cx).focus(window, cx);
            }
            dialog
                .w(px(608.))
                .roomy(title, setup.clone())
                .footer(
                    DialogFooter::new()
                        .justify_start()
                        .children(has_rules.then(|| {
                            Button::new("project-rules")
                                .ghost()
                                .icon(AppIcon::Workflow)
                                .text_color(cx.theme().muted_foreground)
                                .label(text("rule.of_project"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    // An error means the window closed.
                                    _ = shell.update(cx, |shell, cx| {
                                        let place = Some(RuleHome::Project(project));
                                        shell.open_rules(place, window, cx);
                                    });
                                })
                        }))
                        .when(can_manage, |footer| {
                            with_manage_buttons(footer, project, &managing, cx)
                        }),
                )
                // Enter keeps what is typed in a field and leaves the dialog open.
                .on_ok(|_, _, _| false)
        });
    }

    /// One task opens in the form, to be finished there. Several are made at
    /// once.
    pub(super) fn start_from_template(
        &mut self,
        template: TemplateId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let found = data.template(template);
        let Some(found) = found.filter(|it| data.can_work_in(it.project)) else {
            return;
        };
        let project = found.project;
        if found.is_single() {
            let Some(draft) = self.blank_draft(Some(project), window, cx) else {
                return;
            };
            self.open_new_task_from(draft, template, window, cx);
            return;
        }
        let name = SharedString::from(&found.name);
        let made = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.use_template(template)
        });
        let Some(first) = made.first().copied() else {
            return;
        };
        self.open_tasks(Scope::Project(project), window, cx);
        // The page rearranges itself first, once this update ends.
        cx.defer_in(window, move |this, _, cx| {
            if let Some(tasks) = this.tasks().cloned() {
                tasks.update(cx, |tasks, cx| tasks.select(first, cx));
            }
        });
        let count = made.len().to_string();
        let words = text_with_all("template.made", &[("count", &count), ("name", &name)]);
        let workspace = self.workspace.clone();
        let undo = notice(move || words.clone())
            .id1::<SetMade>(("made", first.0))
            .action(undo_button("undo-template", move |window, cx| {
                if refuse_archived(&workspace, &made, window, cx) {
                    return;
                }
                menus::edit(&workspace, cx, |data| {
                    let deleted = made.iter().filter_map(|task| data.delete_task(*task));
                    deleted.count() > 0
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    /// Asks for a name and keeps a task as a template of its project.
    pub(super) fn save_as_template(
        &mut self,
        task: TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(found) = self.workspace.read(cx).task(task) else {
            return;
        };
        let project = found.project;
        let key = text_with("template.task_title", "key", &found.key);
        let start = SharedString::from(&found.title);
        let workspace = self.workspace.clone();
        let words = template_words(key, Some(text("template.task_hint")));
        ask_name(
            &self.workspace,
            words,
            start,
            window,
            cx,
            move |data, typed| data.check_template_name(project, typed, None),
            move |name, window, cx| {
                let saved = workspace.update(cx, |data, cx| {
                    cx.notify();
                    data.save_task_as_template(task, name)
                });
                // The dialog accepts only names that are free.
                let Ok(Some(id)) = saved else {
                    return;
                };
                let words = text_with("template.saved", "name", name);
                let undone = workspace.clone();
                let undo = notice(move || words.clone())
                    .id1::<TemplateSaved>(("template", id.0))
                    .action(undo_button("undo-save-template", move |window, cx| {
                        if refuse_archived(&undone, &[task], window, cx) {
                            return;
                        }
                        menus::edit(&undone, cx, |data| data.delete_template(id).is_some());
                        // The task may have left the project that was put away.
                        let data = undone.read(cx);
                        if data.template(id).is_some() {
                            let home = data.project(project);
                            let is_away = home.is_some_and(|home| home.is_archived);
                            let why = if is_away {
                                "project.is_archived"
                            } else {
                                "name.not_allowed"
                            };
                            let sorry = notice(move || text(why)).autohide(true);
                            window.push_notification(sorry, cx);
                        }
                    }))
                    .autohide(true);
                window.push_notification(undo, cx);
            },
        );
    }

    /// Says which task follows one that was just finished.
    pub(super) fn tell_repeats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let made = data.repeats();
        let new = made.get(self.told_repeats..).unwrap_or_default().to_vec();
        self.told_repeats = made.len();
        for made in new {
            let data = self.workspace.read(cx);
            let Some(next) = data.task(made.next) else {
                continue;
            };
            let day = next.due.map(|due| date_label(due.moment(), data.now()));
            let day = day.unwrap_or_default();
            let words = text_with_all("repeat.next", &[("key", &next.key), ("day", &day)]);
            let workspace = self.workspace.clone();
            let undo = notice(move || words.clone())
                .id1::<CameBack>(("came-back", made.finished.0))
                .action(undo_button("undo-repeat", move |window, cx| {
                    let both = [made.next, made.finished];
                    if refuse_archived(&workspace, &both, window, cx) {
                        return;
                    }
                    menus::edit(&workspace, cx, |data| data.undo_repeat(made));
                }))
                .autohide(true);
            window.push_notification(undo, cx);
        }
    }
}
