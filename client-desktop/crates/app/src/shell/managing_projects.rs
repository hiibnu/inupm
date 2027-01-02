//! The page of all projects, and making projects, giving them another name,
//! saying who they are for and who works on them, and putting them away.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, SharedString, Styled,
    WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Selectable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
        h_flex,
        menu::DropdownMenu,
    },
    rems,
};
use inupm_domain::{Permission, Project, ProjectDraft, ProjectId};
use inupm_tasks::{NameWords, NewProject, Scope, ask_name, project_setup::Section};
use inupm_ui::{notice, text, text_with, undo_button};

use super::{
    Mode, Place, Shell,
    conversations::Form,
    sidebar_menus::{add_button, entry, shortened},
};
use crate::{
    nav::RowMenu,
    panel::Panel,
    project_updates::UpdatesPanel,
    projects::{MembersForm, ProjectForm, ProjectsEvent, ProjectsView},
    remote,
};

/// Identifies the notification about a project that was put away.
struct ProjectArchived;
/// Identifies the one that says why it was not.
struct LastProject;

impl Shell {
    /// The page of all projects, once it was visited.
    pub fn projects(&self) -> Option<&Entity<ProjectsView>> {
        self.manage.projects.as_ref()
    }

    pub fn open_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Projects, window, cx);
    }

    pub(super) fn ensure_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.manage.projects.is_some() {
            return;
        }
        let page = cx.new(|cx| ProjectsView::new(self.workspace.clone(), window, cx));
        self.subscriptions.push(
            cx.subscribe_in(&page, window, |this, _, event, window, cx| match *event {
                ProjectsEvent::Open(id) => this.open_tasks(Scope::Project(id), window, cx),
                ProjectsEvent::Edit(id) => this.open_project_facts(id, window, cx),
                ProjectsEvent::Create => this.open_new_project(window, cx),
            }),
        );
        self.manage.projects = Some(page);
    }

    /// Asks who a project is for, when it should be done, and how it goes.
    pub(super) fn open_project_facts(
        &mut self,
        id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let project = data.project(id).filter(|_| data.can_set_project_facts(id));
        let Some(project) = project.cloned() else {
            return;
        };
        let workspace = self.workspace.clone();
        let form = cx.new(|cx| ProjectForm::new(workspace, &project, window, cx));
        let field = form.clone();
        Form {
            title: text_with("project.facts_of", "name", &project.name),
            confirm: "project.save",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |_, cx| form.update(cx, |form, cx| form.save(cx))),
        }
        .open(window, cx);
    }

    /// Asks who works on a project, and whether only they see it.
    pub(super) fn open_project_members(
        &mut self,
        id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let project = data
            .project(id)
            .filter(|_| data.can_set_project_members(id));
        let Some(project) = project.cloned() else {
            return;
        };
        let workspace = self.workspace.clone();
        let form = cx.new(|cx| MembersForm::new(workspace, &project, window, cx));
        let field = form.clone();
        Form {
            title: text_with("project.people_of", "name", &project.name),
            confirm: "project.save",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |_, cx| form.update(cx, |form, cx| form.save(cx))),
        }
        .open(window, cx);
    }

    /// Shows what people said about how a project goes.
    pub(crate) fn open_project_updates(
        &mut self,
        id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_shown = matches!(&self.panel, Some(Panel::Updates(panel))
            if self.is_panel_open && panel.read(cx).follows(id));
        if is_shown || !self.workspace.read(cx).sees_project_updates(id) {
            return;
        }
        let Some(remote) = remote::current(cx) else {
            return;
        };
        let workspace = self.workspace.clone();
        let panel = cx.new(|cx| UpdatesPanel::new(id, workspace, remote, cx));
        self.open_panel(Panel::Updates(panel), window, cx);
    }

    pub fn open_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.workspace.read(cx).may(Permission::SetUpProjects) {
            return;
        }
        let form = cx.new(|cx| NewProject::new(self.workspace.clone(), window, cx));
        let (field, shell) = (form.clone(), cx.weak_entity());
        Form {
            title: text("project.new_title"),
            confirm: "project.create_confirm",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let Some(draft) = form.update(cx, |form, cx| form.draft(window, cx)) else {
                    return false;
                };
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| shell.create_project(&draft, window, cx));
                true
            }),
        }
        .open(window, cx);
    }

    fn create_project(
        &mut self,
        draft: &ProjectDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let created = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.create_project(draft)
        });
        // The form accepts only what is free.
        let Ok(id) = created else {
            return;
        };
        // The dialog first gives the keyboard back.
        cx.defer_in(window, move |this, window, cx| {
            this.open_tasks(Scope::Project(id), window, cx);
        });
    }

    pub(super) fn open_rename_project(
        &mut self,
        id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let Some(project) = data.project(id).filter(|_| data.can_manage_project(id)) else {
            return;
        };
        let words = NameWords {
            title: text("project.rename_title"),
            hint: Some(text_with("project.rename_hint", "prefix", &project.prefix)),
            placeholder: "project.name",
            confirm: "project.save",
            taken: "name.taken",
            too_long: "name.too_long",
        };
        let (start, workspace) = (SharedString::from(&project.name), self.workspace.clone());
        ask_name(
            &self.workspace,
            words,
            start,
            window,
            cx,
            move |data, typed| data.check_project_name(typed, Some(id)),
            move |name, _, cx| {
                workspace.update(cx, |data, cx| {
                    // The dialog accepts only names that are free.
                    if data.rename_project(id, name) == Ok(true) {
                        cx.notify();
                    }
                });
            },
        );
    }

    /// Puts a project away and offers to take that back, or opens it again.
    pub(crate) fn set_project_archived(
        &mut self,
        id: ProjectId,
        is_archived: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let Some(project) = data.project(id) else {
            return;
        };
        let name = project.name.clone();
        if is_archived && data.can_manage_project(id) && data.is_last_project(id) {
            let sorry = notice(move || text_with("project.last_one", "name", &name));
            let sorry = sorry.id1::<LastProject>(("last-project", id.0));
            window.push_notification(sorry.autohide(true), cx);
            return;
        }
        let is_changed = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.set_project_archived(id, is_archived)
        });
        if !is_changed || !is_archived {
            return;
        }
        let shell = cx.weak_entity();
        let undo = notice(move || text_with("project.archived_note", "name", &name))
            .id1::<ProjectArchived>(("project-archived", id.0))
            .action(undo_button("undo-archive-project", move |_, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    shell.mark(cx, |data| data.set_project_archived(id, false));
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    // Menus

    /// What stands beside the heading of the projects.
    pub(super) fn projects_buttons(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let all = self.is_open_to_me(Place::Projects, cx).then(|| {
            Button::new("all-projects")
                .ghost()
                .size(rems(1.5))
                .icon(AppIcon::List)
                .selected(self.mode == Mode::Work && self.place == Place::Projects)
                .accessibility_label(text("project.all"))
                .tooltip(text("project.all"))
                .on_click(cx.listener(|this, _, window, cx| this.open_projects(window, cx)))
        });
        let menu = self.projects_menu(cx);
        (all.is_some() || menu.is_some()).then(|| {
            h_flex()
                .gap_0p5()
                .children(all)
                .children(menu)
                .into_any_element()
        })
    }

    /// Makes a project, and leads to those that were put away.
    fn projects_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.workspace.read(cx).may(Permission::SetUpProjects) {
            return None;
        }
        let shell = cx.entity();
        let button = add_button("projects-menu", "project.add_or_find");
        let menu = button.dropdown_menu(move |menu, window, cx| {
            let menu = menu.item(entry(
                &shell,
                text("project.create"),
                Self::open_new_project,
            ));
            let data = shell.read(cx).workspace.read(cx);
            if data.archived_projects().is_empty() {
                return menu;
            }
            let shell = shell.clone();
            menu.submenu(text("project.archived"), window, cx, move |menu, _, cx| {
                let data = shell.read(cx).workspace.read(cx);
                let archived = data.archived_projects().into_iter();
                archived
                    .fold(menu, |menu, project| {
                        let (id, name) = (project.id, SharedString::from(&project.name));
                        menu.item(entry(&shell, name, move |this, window, cx| {
                            this.open_tasks(Scope::Project(id), window, cx);
                        }))
                    })
                    .scrollable(true)
            })
        });
        Some(menu.into_any_element())
    }

    /// What can be done with one project, if anything.
    pub(super) fn project_menu(&self, project: &Project, cx: &Context<Self>) -> Option<RowMenu> {
        let data = self.workspace.read(cx);
        let id = project.id;
        if !data.can_manage_project(id) {
            return None;
        }
        let shell = cx.entity();
        Some(Rc::new(move |menu, _, cx| {
            let data = shell.read(cx).workspace.read(cx);
            let Some(project) = data.project(id) else {
                return menu;
            };
            let can_tell = data.can_set_project_facts(id);
            let can_choose = data.can_set_project_members(id);
            let menu = menu.label(shortened(&project.name));
            if project.is_archived {
                return menu.item(entry(
                    &shell,
                    text("project.reopen"),
                    move |this, window, cx| this.set_project_archived(id, false, window, cx),
                ));
            }
            let menu = menu
                .item(entry(
                    &shell,
                    text("project.rename"),
                    move |this, window, cx| this.open_rename_project(id, window, cx),
                ))
                .item(entry(
                    &shell,
                    text("project.settings"),
                    move |this, window, cx| {
                        this.open_project_setup(id, Section::default(), window, cx);
                    },
                ));
            let menu = if can_tell {
                menu.item(entry(
                    &shell,
                    text("project.facts_more"),
                    move |this, window, cx| this.open_project_facts(id, window, cx),
                ))
            } else {
                menu
            };
            let menu = if can_choose {
                menu.item(entry(
                    &shell,
                    text("project.people_more"),
                    move |this, window, cx| this.open_project_members(id, window, cx),
                ))
            } else {
                menu
            };
            menu.separator().item(entry(
                &shell,
                text("project.archive"),
                move |this, window, cx| this.set_project_archived(id, true, window, cx),
            ))
        }))
    }
}

/// Adds what concerns the project itself to the buttons of its settings.
pub(super) fn with_manage_buttons(
    footer: DialogFooter,
    project: ProjectId,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> DialogFooter {
    let muted = cx.theme().muted_foreground;
    let button = |id: &'static str, icon, label: &str| {
        Button::new(id)
            .ghost()
            .icon(icon)
            .text_color(muted)
            .label(text(label))
    };
    let (renaming, archiving) = (shell.clone(), shell.clone());
    footer
        .child(
            button("rename-project", AppIcon::Pencil, "project.rename").on_click(
                move |_, window, cx| {
                    // An error means the window closed.
                    _ = renaming.update(cx, |shell, cx| {
                        shell.open_rename_project(project, window, cx);
                    });
                },
            ),
        )
        .child(
            button("archive-project", AppIcon::Archive, "project.archive").on_click(
                move |_, window, cx| {
                    window.close_dialog(cx);
                    // An error means the window closed.
                    _ = archiving.update(cx, |shell, cx| {
                        shell.set_project_archived(project, true, window, cx);
                    });
                },
            ),
        )
}
