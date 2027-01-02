//! The form that says who works on a project, and whether only they see it.

use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{ActiveTheme, v_flex},
    div,
};
use inupm_channels::{PeoplePicker, switch_row};
use inupm_domain::{MemberId, Project, ProjectId, Workspace};
use inupm_ui::{TypeScale, text, text_with};

pub struct MembersForm {
    workspace: Entity<Workspace>,
    project: ProjectId,
    /// What was known when the form opened.
    before: (bool, Vec<MemberId>),
    is_restricted: bool,
    picker: Entity<PeoplePicker>,
    _subscriptions: [Subscription; 2],
}

impl MembersForm {
    pub fn new(
        workspace: Entity<Workspace>,
        project: &Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let before = (project.is_restricted, project.members.clone());
        let data = workspace.read(cx);
        // Until someone says who works on it, its tasks do.
        let people = if before == (false, Vec::new()) {
            data.people_at_work(project.id)
        } else {
            let members = before.1.iter().copied();
            members.filter(|id| data.is_active(*id)).collect()
        };
        let shared = workspace.clone();
        let picker = cx.new(|cx| {
            PeoplePicker::new(shared, Vec::new(), "channel.find_people", window, cx)
                .starting_with(people, cx)
        });
        let subscriptions = [
            // Whether it can still be saved.
            cx.observe(&workspace, |_, _, cx| cx.notify()),
            // Who would lose sight of their tasks.
            cx.observe(&picker, |_, _, cx| cx.notify()),
        ];
        Self {
            workspace,
            project: project.id,
            is_restricted: before.0,
            before,
            picker,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.picker.update(cx, |it, cx| it.focus(window, cx));
    }

    /// Saves what this person changed. What others changed meanwhile stays.
    /// False if the project takes no changes any more, which the form says.
    pub fn save(&self, cx: &mut Context<Self>) -> bool {
        let data = self.workspace.read(cx);
        let id = self.project;
        let project = data
            .project(id)
            .filter(|_| data.can_set_project_members(id));
        let Some(project) = project else {
            cx.notify();
            return false;
        };
        let (was_restricted, known) = &self.before;
        let is_restricted = if self.is_restricted == *was_restricted {
            project.is_restricted
        } else {
            self.is_restricted
        };
        let picked = self.picker.read(cx).picked();
        let stays = |it: &&MemberId| picked.contains(it) || !known.contains(it);
        let mut people: Vec<_> = project.members.iter().filter(stays).copied().collect();
        people.extend(picked.iter().filter(|it| !known.contains(it)));
        self.workspace.update(cx, |data, cx| {
            if data.set_project_members(id, is_restricted, &people) {
                cx.notify();
            }
        });
        true
    }

    /// Who has open tasks here and would no longer see them.
    fn left_out(&self, cx: &Context<Self>) -> Option<SharedString> {
        let data = self.workspace.read(cx);
        let picked = self.picker.read(cx).picked();
        let project = data.project(self.project)?;
        let people = data.people_at_work(self.project).into_iter();
        let people = people.filter(|id| {
            let after = (self.is_restricted, picked.contains(id));
            *id != data.me() && !data.would_see(project, *id, after)
        });
        let names = people.filter_map(|id| data.member(id).map(|it| it.name.to_string()));
        let names: Vec<_> = names.collect();
        (!names.is_empty())
            .then(|| text_with("project.people_left_out", "names", &names.join(", ")))
    }
}

impl Render for MembersForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_closed = !self
            .workspace
            .read(cx)
            .can_set_project_members(self.project);
        let problem = is_closed.then(|| text("project.facts_closed"));
        let problem = problem.or_else(|| self.left_out(cx));
        v_flex()
            .id("project-members-form")
            .test_support()
            .pt_2()
            .gap_4()
            .child(
                div()
                    .type_row()
                    .text_color(cx.theme().muted_foreground)
                    .child(text("project.people_hint")),
            )
            .child(self.picker.clone())
            .child(switch_row(
                "project-restricted",
                AppIcon::Lock,
                ("project.restrict", "project.restrict_hint"),
                self.is_restricted,
                cx.listener(|this, is_on: &bool, _, cx| {
                    this.is_restricted = *is_on;
                    cx.notify();
                }),
                cx,
            ))
            .children(problem.map(|words| {
                div()
                    .id("project-members-problem")
                    .test_support()
                    .role(Role::Alert)
                    .type_meta()
                    .text_color(cx.theme().danger)
                    .child(words)
            }))
    }
}
