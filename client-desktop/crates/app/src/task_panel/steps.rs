//! The checklist of a task in its panel.

use gpui_kit::{
    AnyElement, App, AppContext, ClipboardItem, Context, DragMoveEvent, Entity, Focusable, Hsla,
    InteractiveElement, IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement,
    Styled, Subscription, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, WindowExt,
        checkbox::Checkbox,
        h_flex,
        input::InputState,
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Step, StepId, Task, Workspace};
use inupm_tasks::note_bounds;
use inupm_ui::{notice, soft_input, text, text_with, undo_button};

use super::{
    CancelStep, CancelStepDrag, ChooseStepDue, ChooseStepOwner, DeleteEntry, EditEntry, Entry,
    MoveStepDown, MoveStepUp, STEP_CONTEXT, TaskPanel, ToggleStep, counted_heading, entry_tools,
    step_details::StepChoice,
    step_moves::{DraggedStep, Gap, StepPreview},
};

/// Between two steps, in rem.
const STEP_GAP: f32 = 0.25;

/// Identifies the notification about a deleted step.
struct StepDeleted;

/// The text of a step while it is being changed.
pub struct StepEditor {
    id: StepId,
    field: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

impl TaskPanel {
    fn edit_step(&mut self, id: StepId, window: &mut Window, cx: &mut Context<Self>) {
        self.save_step(cx);
        let task = self.workspace.read(cx).task(self.task);
        let Some(step) = task.and_then(|task| task.step(id)) else {
            return;
        };
        let body = SharedString::from(&step.text);
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx);
            // This leaves the caret after the text.
            field.insert(body, window, cx);
            field
        });
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                this.save_step(cx);
                this.close_step(window, cx);
            }
            // While only another application has the keyboard, the field stays
            // as it is for whoever returns.
            InputEvent::Blur if window.is_window_active() => {
                this.save_step(cx);
                this.step_editor = None;
                cx.notify();
            }
            InputEvent::Blur | InputEvent::Focus | InputEvent::Change => {}
        });
        // No blur follows a click elsewhere that also brings the window back.
        let returns = cx.observe_window_activation(window, |_, window, cx| {
            cx.on_next_frame(window, |this, window, cx| {
                let editor = this.step_editor.as_ref();
                let is_left =
                    editor.is_some_and(|editor| !editor.field.focus_handle(cx).is_focused(window));
                if is_left && window.is_window_active() {
                    this.save_step(cx);
                    this.step_editor = None;
                    cx.notify();
                }
            });
        });
        field.update(cx, |field, cx| field.focus(window, cx));
        // Only the field may say where to scroll.
        self.resting = None;
        self.step_editor = Some(StepEditor {
            id,
            field,
            _subscriptions: [events, returns],
        });
        Self::reveal_entry(window, cx);
    }

    /// Keeps the text that was typed. A blank one changes nothing.
    pub(super) fn save_step(&self, cx: &mut Context<Self>) {
        if let Some(editor) = &self.step_editor {
            let (id, typed) = (editor.id, editor.field.read(cx).value());
            self.edit(cx, |data, task| data.rename_step(task, id, &typed));
        }
    }

    /// Returns the keyboard to the step, so the next key can act on it.
    fn close_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.step_editor.take() {
            self.rest_on(Entry::Step(editor.id), window, cx);
            Self::reveal_entry(window, cx);
        }
    }

    /// Closes the field of a step that is gone.
    pub(super) fn follow_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.workspace.read(cx).task(self.task);
        let editor = self.step_editor.as_ref();
        let is_gone =
            editor.is_some_and(|editor| task.is_none_or(|task| task.step(editor.id).is_none()));
        if is_gone && let Some(editor) = self.step_editor.take() {
            if editor.field.focus_handle(cx).is_focused(window) {
                self.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    /// The step that has the keyboard once this one is gone.
    pub(super) fn step_near(&self, id: StepId, cx: &Context<Self>) -> Option<StepId> {
        let steps = &self.workspace.read(cx).task(self.task)?.steps;
        let ix = steps.iter().position(|step| step.id == id)?;
        let near = steps.get(ix + 1).or_else(|| steps.get(ix.checked_sub(1)?));
        near.map(|step| step.id)
    }

    pub(super) fn go_on_near(
        &mut self,
        near: Option<StepId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match near {
            Some(near) => {
                self.rest_on(Entry::Step(near), window, cx);
                Self::reveal_entry(window, cx);
            }
            // One more press must not delete the task.
            None => self
                .new_step
                .update(cx, |field, cx| field.focus(window, cx)),
        }
    }

    /// Deletes a step and offers to undo it.
    fn delete_step(&mut self, id: StepId, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.task;
        let near = self.step_near(id, cx);
        let workspace = self.workspace.clone();
        let deleted = workspace.update(cx, |workspace, cx| {
            let deleted = workspace.delete_step(task, id)?;
            cx.notify();
            Some(deleted)
        });
        let Some(deleted) = deleted else {
            return;
        };
        self.go_on_near(near, window, cx);
        let undo = notice(|| text("task.step_deleted"))
            .id1::<StepDeleted>(("step-deleted", id.0))
            .action(undo_button("undo-delete-step", move |_, cx| {
                workspace.update(cx, |workspace, cx| {
                    if workspace.restore_step(&deleted) {
                        cx.notify();
                    }
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    pub(super) fn render_steps(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let is_fixed = self.is_fixed(cx);
        if is_fixed && task.steps.is_empty() {
            return None;
        }
        let steps: Vec<_> = task
            .steps
            .iter()
            .map(|step| match &self.step_editor {
                _ if is_fixed => Self::render_fixed_step(step, data, cx),
                Some(editor) if editor.id == step.id => self.render_editor(editor, cx),
                _ => self.render_step(step, task, data, cx),
            })
            .collect();
        let gap = self.gap.filter(|_| cx.has_active_drag());
        let count = (!steps.is_empty()).then(|| (task.steps_done(), task.steps.len()));
        let section = v_flex()
            .id("task-steps")
            .test_support()
            .gap_3()
            .child(counted_heading(text("task.steps"), count, cx))
            .when(!steps.is_empty(), |section| {
                // The boxes line up with the heading.
                section.child(
                    v_flex()
                        .id("step-list")
                        .relative()
                        .mx(rems(-0.375))
                        .gap(rems(STEP_GAP))
                        .on_drag_move(cx.listener(
                            |this, event: &DragMoveEvent<DraggedStep>, _, cx| {
                                this.drag_past_steps(event, cx);
                            },
                        ))
                        .on_drop(cx.listener(|this, dragged: &DraggedStep, window, cx| {
                            this.drop_step(dragged, window, cx);
                        }))
                        .children(steps)
                        // After the last step.
                        .when(gap == Some(Gap(None)), |list| {
                            list.child(gap_line(cx).bottom(rems(-STEP_GAP)))
                        }),
                )
            })
            .children(
                (!is_fixed)
                    .then(|| soft_input(&self.new_step, cx).aria_label(text("task.add_step"))),
            );
        Some(section)
    }

    fn render_fixed_step(step: &Step, data: &Workspace, cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let checkbox = Checkbox::new(("step", step.id.0))
            .checked(step.is_done)
            .disabled(true)
            .label(SharedString::from(&step.text))
            .when(step.is_done, |step| step.text_color(muted));
        h_flex()
            .items_start()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(rems(0.375))
                    .py_1p5()
                    .child(checkbox),
            )
            .children(Self::step_details(step, data, cx))
            .into_any_element()
    }

    fn render_editor(&self, editor: &StepEditor, cx: &Context<Self>) -> AnyElement {
        div()
            .id("step-editor")
            .test_support()
            .relative()
            .child(note_bounds(&self.entry_spot))
            .key_context("StepEditor")
            .on_action(cx.listener(|this, _: &CancelStep, window, cx| this.close_step(window, cx)))
            .child(
                soft_input(&editor.field, cx)
                    .border_color(cx.theme().ring)
                    .aria_label(text("task.step_text")),
            )
            .into_any_element()
    }

    fn render_step(
        &self,
        step: &Step,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = step.id;
        let theme = cx.theme();
        let (muted, ring) = (theme.muted_foreground, theme.ring);
        let menu = self.step_menu(cx.entity().downgrade(), step, task, data);
        let dragged = DraggedStep {
            task: task.id,
            id,
            text: (&step.text).into(),
        };
        let is_marked = cx.has_active_drag() && self.gap == Some(Gap(Some(id)));
        let group = SharedString::from(format!("step-{}", id.0));
        let toggle = cx.listener(move |this, _: &ToggleStep, _, cx| this.toggle_step(id, cx));
        let checkbox = Checkbox::new(("step", id.0))
            .checked(step.is_done)
            .label(SharedString::from(&step.text))
            .when(step.is_done, |step| step.text_color(muted))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_step(id, cx)));
        // Space acts on the step itself, not on its other controls.
        let face = div()
            .id("step-face")
            .key_context("StepFace")
            .on_action(toggle)
            .when(self.resting == Some(Entry::Step(id)), |face| {
                face.track_focus(&self.entry_focus)
                    .role(Role::Group)
                    .aria_label(SharedString::from(&step.text))
                    .relative()
                    .child(note_bounds(&self.entry_spot))
            })
            .flex_1()
            .min_w_0()
            .px(rems(0.3125))
            .py_1p5()
            .rounded(rems(0.5))
            .border_1()
            .border_color(theme.transparent)
            .focus_visible(move |face| face.border_color(ring))
            .child(checkbox);
        let label = text_with("task.step_actions", "name", &step.text);
        h_flex()
            .id(("step-row", id.0))
            .test_support()
            .group(group.clone())
            .relative()
            .key_context(STEP_CONTEXT)
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| {
                this.rest_on(Entry::Step(id), window, cx);
                window.prevent_default();
            }))
            .on_action(cx.listener(move |this, _: &EditEntry, window, cx| {
                this.edit_step(id, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &DeleteEntry, window, cx| {
                this.delete_step(id, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &MoveStepUp, window, cx| {
                this.nudge_step(id, true, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &MoveStepDown, window, cx| {
                this.nudge_step(id, false, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &ChooseStepOwner, window, cx| {
                this.choose_step_detail(id, StepChoice::Owner, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &ChooseStepDue, window, cx| {
                this.choose_step_detail(id, StepChoice::Due, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CancelStepDrag, window, cx| {
                this.cancel_step_drag(window, cx);
            }))
            .on_drag(dragged, |dragged, _, _, cx| {
                let dragged = dragged.clone();
                cx.new(|_| StepPreview(dragged))
            })
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DraggedStep>, _, cx| {
                    this.drag_over_step(id, event, cx);
                }),
            )
            .items_start()
            .gap_1()
            .when(is_marked, |row| {
                row.child(gap_line(cx).top(rems(-STEP_GAP / 2. - 0.0625)))
            })
            .child(grip(&group, muted))
            .child(face)
            .children(Self::step_details(step, data, cx))
            .child(entry_tools(
                ("step-more", id.0),
                group,
                label,
                None,
                menu.clone(),
            ))
            .context_menu(menu)
            .into_any_element()
    }

    fn toggle_step(&self, id: StepId, cx: &mut Context<Self>) {
        self.edit(cx, |data, task| data.toggle_step(task, id));
    }

    fn step_menu(
        &self,
        panel: WeakEntity<Self>,
        step: &Step,
        task: &Task,
        data: &Workspace,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + 'static
    {
        let (id, words) = (step.id, SharedString::from(&step.text));
        // Nobody else can work on a private task, and there is one level of
        // subtasks.
        let has_others = !data.is_private_task(task.id);
        let can_have_parts = data.parent_of(task.id).is_none();
        let (task, workspace) = (task.id, self.workspace.clone());
        move |menu, window, cx| {
            let words = words.clone();
            let item = |name: &str, act: fn(&mut Self, StepId, &mut Window, &mut Context<Self>)| {
                let panel = panel.clone();
                PopupMenuItem::new(text(name)).on_click(move |_, window, cx| {
                    // An error means the panel closed.
                    _ = panel.update(cx, |panel, cx| act(panel, id, window, cx));
                })
            };
            let mut menu = menu
                .item(item("task.edit_step", Self::edit_step))
                .item(
                    PopupMenuItem::new(text("chat.copy_text")).on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(words.to_string()));
                    }),
                )
                .separator();
            let choices = [
                (StepChoice::Owner, "step.owner"),
                (StepChoice::Due, "task.due"),
            ];
            for (choice, name) in choices.into_iter().skip(usize::from(!has_others)) {
                let (panel, workspace) = (panel.clone(), workspace.clone());
                menu = menu.submenu(text(name), window, cx, move |menu, _, cx| {
                    Self::step_choices(&panel, menu, (task, id), choice, workspace.read(cx))
                });
            }
            menu = menu
                .separator()
                .item(item("step.to_task", |panel, id, window, cx| {
                    panel.convert_step(id, false, window, cx);
                }));
            if can_have_parts {
                menu = menu.item(item("step.to_subtask", |panel, id, window, cx| {
                    panel.convert_step(id, true, window, cx);
                }));
            }
            menu.separator()
                .item(item("task.delete_step", Self::delete_step))
        }
    }
}

/// Where a dragged step would land.
fn gap_line(cx: &App) -> gpui_kit::Div {
    div()
        .absolute()
        .left(rems(0.375))
        .right(rems(0.375))
        .h(rems(0.1875))
        .rounded_full()
        .bg(cx.theme().link)
}

/// Says that a step can be dragged. It stands in the margin, so that the boxes
/// stay below the heading.
fn grip(group: &SharedString, color: Hsla) -> impl IntoElement + use<> {
    div()
        .absolute()
        .left(rems(-0.9375))
        .top(rems(0.5625))
        .invisible()
        .group_hover(group.clone(), Styled::visible)
        .child(Icon::new(AppIcon::GripVertical).xsmall().text_color(color))
}
