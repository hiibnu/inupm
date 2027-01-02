//! Who does a step and until when. Most steps need neither, so both appear only
//! once someone chose them.

use gpui_kit::{
    Context, IntoElement, ParentElement, SharedString, Styled, WeakEntity, Window,
    component::{ActiveTheme, WindowExt, h_flex, menu::PopupMenu},
    div, point, px, rems,
};
use inupm_domain::{Dates, Due, MemberId, Step, StepId, TaskId, Workspace};
use inupm_tasks::{
    Calendar, DateField, TaskAction,
    menus::{self, Floating, More},
    refuse_archived,
};
use inupm_ui::{
    PersonToken, TokenSize, TypeScale, choose, due_date_label, notice, people_in, text, text_with,
    undo_button,
};

use super::{Entry, TaskPanel};

/// Identifies the notification about the person or date of a step.
struct StepChanged;

/// What a step can have besides its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepDetail {
    Owner(Option<MemberId>),
    Due(Option<Due>),
}

impl StepDetail {
    fn set(self, data: &mut Workspace, task: TaskId, step: StepId) -> bool {
        match self {
            Self::Owner(owner) => data.set_step_owner(task, step, owner),
            Self::Due(due) => data.set_step_due(task, step, due),
        }
    }

    /// The same detail as the step has it now.
    fn now(self, step: &Step) -> Self {
        match self {
            Self::Owner(_) => Self::Owner(step.owner),
            Self::Due(_) => Self::Due(step.due),
        }
    }

    fn said(self, data: &Workspace) -> SharedString {
        match self {
            Self::Owner(Some(owner)) => {
                let name = data.member(owner).map_or("", |owner| &owner.name);
                text_with("step.given", "name", name)
            }
            Self::Owner(None) => text("step.not_given"),
            Self::Due(Some(due)) => {
                text_with("step.due_set", "day", &due_date_label(due, data.now()))
            }
            Self::Due(None) => text("step.due_cleared"),
        }
    }
}

/// Which detail a menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepChoice {
    Owner,
    Due,
}

impl TaskPanel {
    /// Changes a detail of a step and offers to undo it.
    fn set_step_detail(
        &mut self,
        id: StepId,
        to: StepDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (task, workspace) = (self.task, self.workspace.clone());
        let found = workspace.read(cx).task(task);
        let Some(from) = found.and_then(|task| task.step(id)).map(|it| to.now(it)) else {
            return;
        };
        self.rest_on(Entry::Step(id), window, cx);
        if from == to {
            return;
        }
        self.edit(cx, |data, task| to.set(data, task, id));
        let words = to.said(workspace.read(cx));
        let undo = notice(move || words.clone())
            .id1::<StepChanged>(("step-changed", id.0))
            .action(undo_button("undo-step-detail", move |window, cx| {
                if refuse_archived(&workspace, &[task], window, cx) {
                    return;
                }
                menus::edit(&workspace, cx, |data| {
                    let step = data.task(task).and_then(|task| task.step(id));
                    // A later choice stays.
                    step.is_some_and(|step| to.now(step) == to) && from.set(data, task, id)
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    /// Fills a menu with the people or the dates for a step.
    pub(super) fn step_choices(
        panel: &WeakEntity<Self>,
        menu: PopupMenu,
        (task, id): (TaskId, StepId),
        choice: StepChoice,
        data: &Workspace,
    ) -> PopupMenu {
        let Some(task) = data.task(task) else {
            return menu;
        };
        let Some(step) = task.step(id) else {
            return menu;
        };
        let set = {
            let panel = panel.clone();
            move |to, window: &mut Window, cx: &mut gpui_kit::App| {
                // An error means the panel closed.
                _ = panel.update(cx, |panel, cx| panel.set_step_detail(id, to, window, cx));
            }
        };
        match choice {
            StepChoice::Owner => {
                let everyone = people_in(data, task.project).into_iter();
                let everyone: Vec<_> = everyone.map(|(id, name)| (Some(id), name)).collect();
                let pick = move |owner, window: &mut Window, cx: &mut gpui_kit::App| {
                    set(StepDetail::Owner(owner), window, cx);
                };
                let nobody = [(None, text("step.nobody"))];
                let menu = choose(menu, &nobody, step.owner, pick.clone()).separator();
                choose(menu, &everyone, step.owner, pick)
            }
            StepChoice::Due => {
                let pick = move |due, window: &mut Window, cx: &mut gpui_kit::App| {
                    set(StepDetail::Due(due), window, cx);
                };
                let panel = panel.clone();
                let more = [More::Day(DateField::Due)];
                menus::choose_due(
                    menu,
                    data.now(),
                    step.due,
                    &more,
                    pick,
                    move |_, window, cx| {
                        // An error means the panel closed.
                        _ = panel.update(cx, |panel, cx| panel.open_step_calendar(id, window, cx));
                    },
                )
            }
        }
    }

    /// Opens the choices next to a step, for the keyboard.
    pub(super) fn choose_step_detail(
        &mut self,
        id: StepId,
        choice: StepChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if choice == StepChoice::Owner && self.workspace.read(cx).is_private_task(self.task) {
            // This explains why there is nobody to choose.
            self.act(TaskAction::Helpers, window, cx);
            return;
        }
        self.beside_step(id, window, cx, move |this, at, window, cx| {
            let (panel, workspace) = (cx.weak_entity(), this.workspace.clone());
            let step = (this.task, id);
            let menu = PopupMenu::build(window, cx, |menu, _, cx| {
                Self::step_choices(&panel, menu, step, choice, workspace.read(cx))
            });
            let home = this.entry_focus.clone();
            let clear = |this: &mut Self| this.menu = None;
            this.menu = Some(Floating::open(at, menu, window, cx, home, clear));
            cx.notify();
        });
    }

    fn open_step_calendar(&mut self, id: StepId, window: &mut Window, cx: &mut Context<Self>) {
        self.beside_step(id, window, cx, move |this, at, window, cx| {
            let data = this.workspace.read(cx);
            let Some(step) = data.task(this.task).and_then(|task| task.step(id)) else {
                return;
            };
            let dates = Dates {
                start: None,
                due: step.due,
            };
            let days = (data.now(), dates, DateField::Due);
            let (home, panel) = (this.entry_focus.clone(), cx.weak_entity());
            this.calendar = Some(Calendar::open(
                at,
                days,
                home,
                window,
                cx,
                |this: &mut Self| this.calendar = None,
                move |dates, window, cx| {
                    // An error means the panel closed.
                    _ = panel.update(cx, |panel, cx| {
                        panel.set_step_detail(id, StepDetail::Due(dates.due), window, cx);
                    });
                },
            ));
            cx.notify();
        });
    }

    /// Gives the keyboard to a step, scrolls to it, and goes on below it.
    fn beside_step(
        &mut self,
        id: StepId,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, gpui_kit::Point<gpui_kit::Pixels>, &mut Window, &mut Context<Self>)
        + 'static,
    ) {
        self.rest_on(Entry::Step(id), window, cx);
        Self::reveal_entry(window, cx);
        // It scrolls in the second frame, and is drawn where it stays by the
        // third.
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |_, window, cx| {
                cx.on_next_frame(window, |this, window, cx| {
                    if let Some(bounds) = this.entry_spot.get() {
                        let at = bounds.bottom_left() + point(px(24.), px(2.));
                        then(this, at, window, cx);
                    }
                });
            });
        });
    }

    /// The date and the person at the end of a step.
    pub(super) fn step_details(
        step: &Step,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let owner = step.owner.and_then(|id| data.member(id));
        if owner.is_none() && step.due.is_none() {
            return None;
        }
        let theme = cx.theme();
        let is_late = !step.is_done && step.due.is_some_and(|due| due.is_past(data.now()));
        let due = step.due.map(|due| due_date_label(due, data.now()));
        Some(
            h_flex()
                .flex_none()
                .h(rems(2.125))
                .gap_2()
                .children(due.map(|due| {
                    div()
                        .type_meta()
                        .tabular()
                        .text_color(if is_late {
                            theme.danger
                        } else {
                            theme.muted_foreground
                        })
                        .child(due)
                }))
                .children(owner.map(|owner| PersonToken::new(owner).size(TokenSize::Small))),
        )
    }
}
