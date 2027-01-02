//! The form that says how a project goes.

use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window,
    component::{
        ActiveTheme, WindowExt, h_flex,
        input::{InputEvent, Textarea, TextareaState},
        v_flex,
    },
    rems,
};
use inupm_domain::GoalStatus;
use inupm_protocol::{ProjectUpdateId, SayUpdate, limits};
use inupm_ui::{goal_status_icon, goal_status_label, switch_option, text};

use super::{Place, UpdatesPanel, change_words};
use crate::{
    goals::{end_at, full_note},
    remote::{Remote, new_update},
    sales::problem_line,
};

pub struct UpdateForm {
    place: Place,
    remote: Entity<Remote>,
    panel: WeakEntity<UpdatesPanel>,
    /// The same for every try, so that none makes a second update.
    id: ProjectUpdateId,
    health: GoalStatus,
    note: Entity<TextareaState>,
    is_missing: bool,
    problem: Option<SharedString>,
    /// The server is asked. Dropping it drops the answer.
    asking: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl UpdateForm {
    /// `health` is what the project says now.
    pub fn new(
        place: Place,
        health: Option<GoalStatus>,
        remote: Entity<Remote>,
        panel: WeakEntity<UpdatesPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(text("goal.note_hint"))
        });
        let subscriptions = [
            end_at(&note, limits::UPDATE_NOTE, window, cx),
            cx.subscribe(&note, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.is_missing = false;
                    cx.notify();
                }
            }),
        ];
        Self {
            place,
            remote,
            panel,
            id: new_update(),
            health: health.unwrap_or(GoalStatus::OnTrack),
            note,
            is_missing: false,
            problem: None,
            asking: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.note.update(cx, |note, cx| note.focus(window, cx));
    }

    /// The dialog closes once the server has it.
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_asking() {
            return;
        }
        cx.notify();
        self.problem = None;
        let note = self.note.read(cx).value();
        let note = limits::clean_text(&note).to_owned();
        if note.is_empty() {
            self.is_missing = true;
            self.focus(window, cx);
            return;
        }
        let said = SayUpdate {
            health: self.health.into(),
            note,
        };
        let (place, id) = (self.place, self.id);
        let asked = self
            .remote
            .update(cx, |remote, cx| remote.say_update(place, id, &said, cx));
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let told = asked.await;
            // An error means that the dialog closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.asking = None;
                match told {
                    Ok(page) => {
                        // An error means that the panel is gone.
                        _ = this.panel.update(cx, |panel, cx| panel.said(page, cx));
                        window.close_dialog(cx);
                    }
                    Err(failure) => this.problem = Some(change_words(failure)),
                }
                cx.notify();
            });
        }));
    }
}

impl Render for UpdateForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ids = ["say-on-track", "say-at-risk", "say-behind"];
        let options = ids.into_iter().zip(GoalStatus::ALL).map(|(id, health)| {
            switch_option(
                id,
                goal_status_label(Some(health)),
                goal_status_icon(Some(health)),
                self.health == health,
                true,
                cx,
                cx.listener(move |this, _, _, cx| {
                    this.health = health;
                    cx.notify();
                }),
            )
        });
        let options: Vec<_> = options.collect();
        let note = self.note.read(cx).value();
        let missing = self
            .is_missing
            .then(|| problem_line("update-lack", text("project_update.note_missing"), cx));
        let problem = self.problem.clone();
        v_flex()
            .id("update-form")
            .pt_2()
            .gap_5()
            .child(
                h_flex().child(
                    h_flex()
                        .id("update-health")
                        .role(Role::TabList)
                        .aria_label(text("project.health"))
                        .p(rems(0.1875))
                        .gap(rems(0.1875))
                        .rounded(rems(0.8125))
                        .bg(cx.theme().tab_bar_segmented)
                        .children(options),
                ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(Textarea::new(&self.note).aria_label(text("project_update.note")))
                    .children(missing)
                    .children(full_note(&note, limits::UPDATE_NOTE, cx)),
            )
            .children(problem.map(|words| problem_line("update-problem", words, cx)))
    }
}
