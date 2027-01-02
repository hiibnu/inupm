//! What people said from time to time about how a project goes, in the right
//! panel. Nothing tells of a new one, so it asks again and again while it is open.

mod form;

use std::{rc::Rc, time::Duration};

use gpui_kit::{
    App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Task, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{MemberId, ProjectId, Workspace, WorkspaceId};
use inupm_protocol::{ProjectUpdate, ProjectUpdateId, ProjectUpdates, limits};
use inupm_ui::{
    PersonToken, TokenSize, Tools, TypeScale, goal_status_label, goal_status_mark, notice, text,
    text_with, undo_button, when_label,
};

use crate::{
    members::request_words,
    remote::{Failure, Remote},
    sales::problem_line,
    shell::Form,
};
use form::UpdateForm;

const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// Identify the notifications of this panel.
struct Refused;
struct Deleted;

/// A project in the workspace that was open when somebody asked for it.
type Place = (WorkspaceId, ProjectId);

pub struct UpdatesPanel {
    place: Place,
    workspace: Entity<Workspace>,
    remote: Entity<Remote>,
    scroll: ScrollHandle,
    /// The newest pages that were read, as one.
    known: Option<ProjectUpdates>,
    /// Why what is shown may be old or missing.
    failure: Option<Failure>,
    /// Goes on asking while the panel is open.
    looking: Option<Task<()>>,
    asking_older: Option<Task<()>>,
    /// The server is asked to take one back, or to bring it back.
    is_busy: bool,
    _subscription: Subscription,
}

impl UpdatesPanel {
    pub fn new(
        project: ProjectId,
        workspace: Entity<Workspace>,
        remote: Entity<Remote>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.observe(&workspace, |this, _, cx| {
            if !this.is_theirs(cx) {
                this.rest();
                (this.known, this.asking_older, this.failure) = (None, None, None);
            }
            cx.notify();
        });
        let mut this = Self {
            place: (workspace.read(cx).id(), project),
            workspace,
            remote,
            scroll: ScrollHandle::new(),
            known: None,
            failure: None,
            looking: None,
            asking_older: None,
            is_busy: false,
            _subscription: subscription,
        };
        this.look(cx);
        this
    }

    /// Whether it shows this project, and still asks for news of it.
    pub fn follows(&self, project: ProjectId) -> bool {
        self.place.1 == project && self.looking.is_some()
    }

    /// Whether the current member may read this.
    pub fn is_theirs(&self, cx: &App) -> bool {
        let data = self.workspace.read(cx);
        data.id() == self.place.0 && data.sees_project_updates(self.place.1)
    }

    /// Asks no more, because the panel closed.
    pub fn rest(&mut self) {
        self.looking = None;
    }

    /// Asks from now on. What was asked before says nothing any more.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.looking = Some(cx.spawn(async move |this, cx| {
            loop {
                let asked = this.update(cx, |this, cx| {
                    let place = this.place;
                    let remote = &this.remote;
                    remote.update(cx, |remote, cx| remote.ask_updates(place, None, cx))
                });
                // An error means that the panel is gone.
                let Ok(asked) = asked else {
                    return;
                };
                let told = asked.await;
                let heard = this.update(cx, |this, cx| {
                    this.failure = told.as_ref().err().copied();
                    if let Ok(page) = told {
                        this.take(page, cx);
                    }
                    cx.notify();
                });
                if heard.is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        }));
    }

    /// Drops what was asked before a change, but not once the panel closed.
    fn look_on(&mut self, cx: &mut Context<Self>) {
        if self.looking.is_some() {
            self.look(cx);
        }
    }

    fn take(&mut self, page: ProjectUpdates, cx: &App) {
        if self.is_theirs(cx) {
            self.known = Some(joined(self.known.take(), page));
        }
    }

    fn ask_older(&mut self, cx: &mut Context<Self>) {
        let last = self.known.as_ref().and_then(|it| it.updates.last());
        let Some(last) = last.map(|it| it.id) else {
            return;
        };
        let place = self.place;
        let asked = self
            .remote
            .update(cx, |remote, cx| remote.ask_updates(place, Some(last), cx));
        self.asking_older = Some(cx.spawn(async move |this, cx| {
            let told = asked.await;
            // An error means that the panel is gone.
            _ = this.update(cx, |this, cx| {
                this.asking_older = None;
                match (told, &mut this.known) {
                    (Ok(page), Some(known))
                        if known.updates.last().is_some_and(|it| it.id == last) =>
                    {
                        known.updates.extend(page.updates);
                        known.has_older = page.has_older;
                    }
                    (Err(failure), _) => this.failure = Some(failure),
                    _ => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The server took something new, and said what there is now.
    fn said(&mut self, page: ProjectUpdates, cx: &mut Context<Self>) {
        self.take(page, cx);
        self.look_on(cx);
        cx.notify();
    }

    /// The server was asked to take one back, or to bring it back.
    fn settle(
        &mut self,
        id: ProjectUpdateId,
        is_deleted: bool,
        told: Result<ProjectUpdates, Failure>,
        cx: &mut Context<Self>,
    ) {
        self.is_busy = false;
        if let Ok(page) = told {
            if is_deleted && let Some(known) = &mut self.known {
                known.updates.retain(|it| it.id != id);
            } else {
                // It may belong further back, so that is read anew.
                self.known = None;
            }
            self.take(page, cx);
        }
        self.look_on(cx);
        cx.notify();
    }

    fn delete(&mut self, id: ProjectUpdateId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_busy {
            self.is_busy = true;
            cx.notify();
            let change = Change {
                place: self.place,
                id,
                remote: self.remote.clone(),
                panel: cx.weak_entity(),
            };
            change.ask(true, window, cx);
        }
    }

    fn open_form(&self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(project) = data.project(self.place.1) else {
            return;
        };
        let title = text_with("project_update.new_of", "name", &project.name);
        let (health, remote) = (project.facts.health, self.remote.clone());
        let (place, panel) = (self.place, cx.weak_entity());
        let form = cx.new(|cx| UpdateForm::new(place, health, remote, panel, window, cx));
        let (begin, asking) = (form.clone(), form.clone());
        Form {
            title,
            confirm: "project_update.say",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                begin.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                form.update(cx, |form, cx| form.send(window, cx));
                false
            }),
        }
        .open_with(move |cx| asking.read(cx).is_asking(), window, cx);
    }

    // Drawing

    fn render_top(&self, is_open: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let project = data.project(self.place.1);
        let name = project.map_or_default(|it| SharedString::from(&it.name));
        v_flex()
            .gap_5()
            .child(div().type_title().child(name))
            .children(is_open.then(|| {
                Button::new("new-update")
                    .primary()
                    .large()
                    .label(text("project_update.new"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_form(window, cx)))
            }))
    }

    fn render_problem(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let words = match self.failure? {
            Failure::Unreachable => text("project_update.offline"),
            Failure::Failing | Failure::Malformed => text("project_update.failing"),
            other => request_words(other),
        };
        let again = Button::new("updates-again")
            .outline()
            .border_color(cx.theme().border)
            .label(text("project_update.again"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.failure = None;
                this.look(cx);
                cx.notify();
            }));
        Some(
            v_flex()
                .gap_3()
                .child(problem_line("updates-problem", words, cx))
                .child(h_flex().child(again)),
        )
    }

    fn render_update(
        &self,
        update: &ProjectUpdate,
        is_open: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let muted = cx.theme().muted_foreground;
        let (id, health) = (update.id, Some(update.health.into()));
        let author = MemberId::from(update.by);
        let by = data.member(author);
        let name = by.map_or_default(|it| SharedString::from(&it.name));
        let when = when_label(data.moment_of(update.at), data.now());
        let status = goal_status_label(health);
        let note = SharedString::from(&update.note);
        let group = SharedString::from(format!("project-update-{id}"));
        let remove = (is_open && author == data.me()).then(|| {
            let label = text("project_update.delete");
            let remove = Button::new(("delete-update", id.get()))
                .ghost()
                .small()
                .size(rems(1.75))
                .icon(AppIcon::Trash)
                .disabled(self.is_busy)
                .accessibility_label(label.clone())
                .tooltip(label)
                .on_click(cx.listener(move |this, _, window, cx| this.delete(id, window, cx)));
            Tools::new(("update-tools", id.get()), group.clone(), remove)
        });
        h_flex()
            .id(("project-update", id.get()))
            .test_support()
            .role(Role::ListItem)
            .aria_label(format!("{name}, {when}, {status}, {note}"))
            .group(group)
            .relative()
            .items_start()
            .gap_3()
            .children(by.map(|by| PersonToken::new(by).size(TokenSize::Small)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .type_row()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .type_meta()
                                    .tabular()
                                    .text_color(muted)
                                    .child(when),
                            ),
                    )
                    .child(goal_status_mark(health, cx))
                    .child(div().type_row().child(note)),
            )
            .children(remove)
    }

    fn render_list(
        &self,
        known: &ProjectUpdates,
        is_open: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let rows = known.updates.iter();
        let rows: Vec<_> = rows.map(|it| self.render_update(it, is_open, cx)).collect();
        let none = rows.is_empty().then(|| {
            div()
                .id("no-updates")
                .test_support()
                .type_row()
                .text_color(cx.theme().muted_foreground)
                .child(text(if is_open {
                    "project_update.none"
                } else {
                    "project_update.none_closed"
                }))
        });
        let older = known.has_older.then(|| {
            Button::new("older-updates")
                .outline()
                .border_color(cx.theme().border)
                .loading(self.asking_older.is_some())
                .label(text("project_update.older"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.asking_older.is_none() {
                        this.ask_older(cx);
                    }
                }))
        });
        v_flex()
            .id("project-updates")
            .role(Role::List)
            .aria_label(text("project_update.title"))
            .gap_5()
            .children(none)
            .children(rows)
            .children(older.map(|older| h_flex().child(older)))
    }
}

impl Render for UpdatesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let is_theirs = self.is_theirs(cx);
        let is_open = is_theirs && self.workspace.read(cx).is_project_open(self.place.1);
        let is_loading = is_theirs && self.known.is_none() && self.failure.is_none();
        let known = self.known.as_ref();
        div()
            .id("updates-panel")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                v_flex()
                    .px_6()
                    .pb_6()
                    .gap_6()
                    .children(is_theirs.then(|| self.render_top(is_open, cx)))
                    .children(self.render_problem(cx))
                    .children(known.map(|it| self.render_list(it, is_open, cx)))
                    .when(is_loading, |body| body.child(Spinner::new().color(muted))),
            )
    }
}

/// Puts the newest page before what was read further back.
fn joined(known: Option<ProjectUpdates>, page: ProjectUpdates) -> ProjectUpdates {
    let Some(known) = known.filter(|_| page.has_older) else {
        return page;
    };
    let last = page.updates.last().map(|it| it.id);
    let place = known.updates.iter().position(|it| Some(it.id) == last);
    // Without it there may be some between the two.
    let Some(place) = place else {
        return page;
    };
    let further: Vec<_> = known.updates.into_iter().skip(place + 1).collect();
    if further.is_empty() {
        return page;
    }
    let mut updates = page.updates;
    updates.extend(further);
    ProjectUpdates {
        updates,
        has_older: known.has_older,
    }
}

/// Taking one's own update back, and bringing it back. It needs no panel, which
/// may close before somebody thinks better of it.
#[derive(Clone)]
struct Change {
    place: Place,
    id: ProjectUpdateId,
    remote: Entity<Remote>,
    panel: WeakEntity<UpdatesPanel>,
}

impl Change {
    fn ask(self, is_deleted: bool, window: &mut Window, cx: &mut App) {
        let (place, id) = (self.place, self.id);
        let asked = self.remote.update(cx, |remote, cx| {
            remote.set_update_deleted(place, id, is_deleted, cx)
        });
        window
            .spawn(cx, async move |cx| {
                let told = asked.await;
                // An error means that the window closed.
                _ = cx.update(|window, cx| self.hear(is_deleted, told, window, cx));
            })
            .detach();
    }

    fn hear(
        self,
        is_deleted: bool,
        told: Result<ProjectUpdates, Failure>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let failure = told.as_ref().err().copied();
        // An error means that the panel is gone.
        _ = self
            .panel
            .update(cx, |panel, cx| panel.settle(self.id, is_deleted, told, cx));
        let words = match failure {
            None if is_deleted => text("project_update.deleted"),
            None => return,
            Some(failure) => change_words(failure),
        };
        // The server may have done it all the same, and bringing back what was
        // never deleted does no harm.
        let is_sure = !matches!(
            failure,
            Some(Failure::Unreachable | Failure::Failing | Failure::Malformed)
        );
        if is_sure && failure.is_some() {
            let words = notice(move || words.clone());
            window.push_notification(words.id::<Refused>().autohide(true), cx);
            return;
        }
        let id = self.id.get();
        let undo = notice(move || words.clone())
            .id1::<Deleted>(("update-deleted", id))
            .action(undo_button("undo-update", move |window, cx| {
                self.clone().ask(false, window, cx);
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }
}

/// Why a change did not work.
fn change_words(failure: Failure) -> SharedString {
    match failure {
        Failure::Unavailable => text("project_update.closed"),
        Failure::NoRoom => {
            let most = limits::PROJECT_UPDATES.to_string();
            text_with("project_update.full", "count", &most)
        }
        // The server may have taken it, and only its answer got lost.
        Failure::Unreachable | Failure::Failing | Failure::Malformed => {
            text("project_update.unsure")
        }
        other => request_words(other),
    }
}

#[cfg(test)]
mod tests {
    use inupm_protocol::{GoalStatus, MemberId, Timestamp};

    use super::*;

    fn page(ids: impl IntoIterator<Item = u64>, has_older: bool) -> ProjectUpdates {
        let updates = ids.into_iter().map(|id| ProjectUpdate {
            id: ProjectUpdateId::new(id).expect("an ID"),
            by: MemberId::new(1).expect("an ID"),
            at: Timestamp::from_unix_millis(0),
            health: GoalStatus::OnTrack,
            note: String::new(),
        });
        ProjectUpdates {
            updates: updates.collect(),
            has_older,
        }
    }

    #[test]
    fn what_was_read_further_back_stays() {
        assert_eq!(joined(None, page([3, 2], true)), page([3, 2], true));
        let known = || Some(page([4, 3, 2, 1], false));
        assert_eq!(
            joined(known(), page([5, 4, 3], true)),
            page([5, 4, 3, 2, 1], false)
        );
        // All there is, whatever was there before.
        assert_eq!(joined(known(), page([4], false)), page([4], false));
        // So many are new that some may be missing between them.
        assert_eq!(joined(known(), page([9, 8], true)), page([9, 8], true));
        // Nothing was known behind the last one, and now there is something.
        assert_eq!(joined(known(), page([2, 1], true)), page([2, 1], true));
    }
}
