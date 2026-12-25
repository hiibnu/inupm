//! Finding a task by its title or key, wherever a dialog needs one.

use std::{ops::Range, rc::Rc};

use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        input::{Input, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    uniform_list,
};
use inupm_domain::{Query, Task, TaskId, Workspace};
use inupm_ui::{PersonToken, StatusGlyph, TokenSize, TypeScale, task_status_label, text};

use crate::{
    NextChoice, PICK_CONTEXT, PickChoice, PreviousChoice,
    pick_list::{PickList, pick_row, say_choice},
};

type Find = Rc<dyn Fn(&Workspace, &Query) -> Vec<TaskId>>;
type PickHandler = Rc<dyn Fn(TaskId, &mut Window, &mut App)>;

/// A search field over the tasks it finds. The keyboard stays in the field, and
/// picking a row is the whole answer.
pub struct TaskFinder {
    workspace: Entity<Workspace>,
    field: Entity<InputState>,
    tasks: PickList<TaskId>,
    find: Find,
    on_pick: PickHandler,
    _subscriptions: [Subscription; 2],
}

impl TaskFinder {
    /// `find` returns what can be picked, the likeliest first.
    pub fn new(
        workspace: Entity<Workspace>,
        find: impl Fn(&Workspace, &Query) -> Vec<TaskId> + 'static,
        on_pick: impl Fn(TaskId, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("attach.find")));
        let subscriptions = [
            cx.observe(&workspace, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.start_over(cx);
                }
            }),
        ];
        let mut this = Self {
            workspace,
            field,
            tasks: PickList::new(),
            find: Rc::new(find),
            on_pick: Rc::new(on_pick),
            _subscriptions: subscriptions,
        };
        this.arrange(cx);
        this
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.focus(window, cx));
    }

    /// Searches again from the best row, for something else that was asked.
    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        self.arrange(cx);
        self.tasks.restart();
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = Query::new(&self.field.read(cx).value());
        let found = (self.find)(self.workspace.read(cx), &query);
        self.tasks.fill(found);
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.tasks.step(forward);
        cx.notify();
    }

    fn render_row(&self, ix: usize, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let id = self.tasks.get(ix)?;
        let data = self.workspace.read(cx);
        let task = data.task(id)?;
        let owner = data.member(task.owner);
        let on_pick = self.on_pick.clone();
        Some(
            pick_row(
                ("attach-to", id.0),
                label(task, data),
                self.tasks.is_active(ix),
                cx,
            )
            .test_support()
            .gap_3()
            .on_click(move |_, window, cx| on_pick(id, window, cx))
            .child(StatusGlyph::of(task, data))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .type_row()
                    .child(SharedString::from(&task.title)),
            )
            .child(
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(cx.theme().muted_foreground)
                    .child(SharedString::from(&task.key)),
            )
            .children(owner.map(|owner| PersonToken::new(owner).size(TokenSize::Small))),
        )
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = uniform_list(
            "tasks",
            self.tasks.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|ix| this.render_row(ix, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.tasks.scroll())
        .size_full();
        self.tasks
            .frame("attach-list", text("nav.tasks"), rows.into_any_element())
    }
}

fn label(task: &Task, data: &Workspace) -> SharedString {
    format!(
        "{}, {}, {}",
        task.title,
        task.key,
        task_status_label(task, data)
    )
    .into()
}

impl Render for TaskFinder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let data = self.workspace.read(cx);
        let active = self.tasks.active().and_then(|id| data.task(id));
        let choice = active.map_or_default(|task| label(task, data));
        v_flex()
            .relative()
            .gap_3()
            .key_context(PICK_CONTEXT)
            .on_action(cx.listener(|this, _: &NextChoice, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousChoice, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &PickChoice, window, cx| {
                // Without a row, Enter must not close the dialog either.
                if let Some(id) = this.tasks.active() {
                    (this.on_pick)(id, window, cx);
                }
            }))
            .child(
                Input::new(&self.field)
                    .large()
                    .aria_label(text("attach.find"))
                    .prefix(Icon::new(IconName::Search).small().text_color(muted)),
            )
            .child(say_choice("task-choice", choice))
            .map(|form| {
                if self.tasks.is_empty() {
                    form.child(
                        div()
                            .px_2()
                            .py_3()
                            .type_row()
                            .text_color(muted)
                            .child(text("task.no_match")),
                    )
                } else {
                    form.child(self.render_list(cx))
                }
            })
    }
}
