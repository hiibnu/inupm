//! Which members see the deals besides the managers.

use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, Task, Window,
    component::{ActiveTheme, WindowExt, v_flex},
    div,
};
use inupm_channels::PeoplePicker;
use inupm_domain::{Access, MemberId, Permission, Workspace, WorkspaceId};
use inupm_protocol::Sales;
use inupm_ui::{TypeScale, text};

use super::{change_words, problem_line};
use crate::remote::{Failure, Remote};

pub struct PeopleForm {
    of: WorkspaceId,
    remote: Entity<Remote>,
    picker: Entity<PeoplePicker>,
    /// Who was chosen when the server was heard last.
    known: Vec<MemberId>,
    /// For whom a change may have gone through although it seemed to fail.
    unsure: Vec<MemberId>,
    problem: Option<SharedString>,
    /// The server is asked. Dropping it drops the answer.
    pub asking: Option<Task<()>>,
}

impl PeopleForm {
    pub fn new(
        workspace: &Entity<Workspace>,
        remote: Entity<Remote>,
        sales: &Sales,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = workspace.read(cx);
        // Managers see them anyway, and guests never do.
        let without = data.members().iter().filter(|member| {
            member.access == Access::Guest || member.access.may(Permission::ManageMembers)
        });
        let without: Vec<_> = without.map(|it| it.id).collect();
        let chosen = sales.people.iter().map(|it| MemberId::from(*it));
        let known: Vec<_> = chosen.filter(|id| !without.contains(id)).collect();
        let (of, before) = (data.id(), known.clone());
        let workspace = workspace.clone();
        let picker = cx.new(|cx| {
            PeoplePicker::new(workspace, without, "channel.find_people", window, cx)
                .starting_with(before, cx)
        });
        Self {
            of,
            remote,
            picker,
            known,
            unsure: Vec::new(),
            problem: None,
            asking: None,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.picker.update(cx, |it, cx| it.focus(window, cx));
    }

    /// Asks for one change after the other. What went through before one that
    /// did not is not asked for again.
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.is_some() {
            return;
        }
        self.problem = None;
        let picked = self.picker.read(cx).picked().to_vec();
        let mut all = picked.clone();
        for id in self.known.iter().chain(&self.unsure) {
            if !all.contains(id) {
                all.push(*id);
            }
        }
        let changes = all.into_iter().filter_map(|id| {
            let is_in = picked.contains(&id);
            let is_open = self.unsure.contains(&id) || self.known.contains(&id) != is_in;
            is_open.then_some((id, is_in))
        });
        let changes: Vec<_> = changes.collect();
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let mut failure = None;
            for (member, is_in) in changes {
                let asked = this.update(cx, |this, cx| {
                    let Some(on_wire) = member.on_wire() else {
                        return Task::ready(Err(Failure::Unavailable));
                    };
                    let of = this.of;
                    this.remote.update(cx, |remote, cx| {
                        remote.set_sales_person(of, on_wire, is_in, cx)
                    })
                });
                // An error means that the dialog closed.
                let Ok(asked) = asked else {
                    return;
                };
                failure = asked.await.err();
                let told = this.update(cx, |this, _| {
                    this.unsure.retain(|id| *id != member);
                    if failure.is_some() {
                        this.unsure.push(member);
                        return;
                    }
                    this.known.retain(|id| *id != member);
                    if is_in {
                        this.known.push(member);
                    }
                });
                if told.is_err() {
                    return;
                }
                if failure.is_some() {
                    break;
                }
            }
            _ = this.update_in(cx, |this, window, cx| {
                this.asking = None;
                this.problem = failure.map(change_words);
                if failure.is_some() {
                    // Whoever opens the form again begins with what is so now.
                    this.remote.update(cx, Remote::ask_sales).detach();
                }
                cx.notify();
                if failure.is_none() {
                    window.close_dialog(cx);
                }
            });
        }));
        cx.notify();
    }
}

impl Render for PeopleForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = self.problem.clone();
        v_flex()
            .id("sales-people-form")
            .pt_2()
            .gap_4()
            .child(
                div()
                    .type_row()
                    .text_color(cx.theme().muted_foreground)
                    .child(text("sales.people_hint")),
            )
            .child(self.picker.clone())
            .children(problem.map(|words| problem_line("sales-people-problem", words, cx)))
    }
}
