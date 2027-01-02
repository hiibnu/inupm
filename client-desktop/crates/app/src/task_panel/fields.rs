//! The fields of the project, below the properties that every task has.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, Subscription, TestSupportExt, Window,
    base::input::InputEvent,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        input::InputState,
        menu::DropdownMenu,
        v_flex,
    },
    div, point,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Amount, Dates, Due, Field, FieldId, FieldKind, FieldValue, Task, Workspace};
use inupm_tasks::{
    Calendar, DateField, Spot, decimal_mark, field_icon, field_mark, field_value_label, menus,
    note_bounds,
};
use inupm_ui::{Choices, TypeScale, choose, people_in, soft_input, text};

use super::{CancelField, TaskPanel, properties::named_property};

/// Where the value of a field is, and what gives it the keyboard.
pub(super) struct FieldPlace {
    id: FieldId,
    spot: Spot,
    focus: FocusHandle,
}

/// A text or number while it is being changed.
pub(super) struct FieldEditor {
    id: FieldId,
    input: Entity<InputState>,
    /// Someone tried to keep a number that is none.
    is_wrong: bool,
    _subscription: Subscription,
}

/// Something else was typed where a number is needed.
struct NotANumber;

impl TaskPanel {
    /// Fields may come and go while the panel is open.
    pub(super) fn follow_fields(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(task) = data.task(self.task) else {
            return;
        };
        let fields: Vec<_> = data.fields(task.project).map(|field| field.id).collect();
        if let Some(editor) = &self.field_editor
            && !fields.contains(&editor.id)
        {
            self.field_editor = None;
        }
        let mut places = std::mem::take(&mut self.field_places);
        self.field_places = fields
            .into_iter()
            .map(|id| match places.iter().position(|place| place.id == id) {
                Some(ix) => places.swap_remove(ix),
                None => FieldPlace {
                    id,
                    spot: Spot::default(),
                    focus: cx.focus_handle().tab_stop(true),
                },
            })
            .collect();
    }

    fn set_field(&self, id: FieldId, value: Option<FieldValue>, cx: &mut Context<Self>) {
        self.edit(cx, |data, task| data.set_task_field(task, id, value));
    }

    /// What was typed, where a blank field empties the value.
    fn typed_value(
        &self,
        editor: &FieldEditor,
        cx: &App,
    ) -> Result<Option<FieldValue>, NotANumber> {
        let typed = editor.input.read(cx).value();
        let typed = typed.trim();
        if typed.is_empty() {
            return Ok(None);
        }
        let field = self.workspace.read(cx).field(editor.id);
        if field.is_some_and(|field| field.kind == FieldKind::Number) {
            let amount = Amount::parse(typed, decimal_mark()).ok_or(NotANumber)?;
            return Ok(Some(FieldValue::Number(amount)));
        }
        Ok(Some(FieldValue::Text(typed.into())))
    }

    /// Whether what was typed could be kept.
    pub(super) fn save_field(&self, cx: &mut Context<Self>) -> bool {
        let Some(editor) = &self.field_editor else {
            return false;
        };
        let Ok(value) = self.typed_value(editor, cx) else {
            return false;
        };
        self.set_field(editor.id, value, cx);
        true
    }

    fn close_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.field_editor.take() else {
            return;
        };
        let place = self.field_places.iter().find(|place| place.id == editor.id);
        if let Some(place) = place {
            place.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn write_field(&mut self, id: FieldId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let (Some(task), Some(field)) = (data.task(self.task), data.field(id)) else {
            return;
        };
        let value = data.field_value(task, id);
        let value = value.map_or_default(|value| field_value_label(field, value, data));
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).default_value(value);
            input.select_all(window, cx);
            input
        });
        let subscription = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            match event {
                InputEvent::PressEnter { .. } => {
                    if this.save_field(cx) {
                        this.close_field(window, cx);
                    } else if let Some(editor) = &mut this.field_editor {
                        editor.is_wrong = true;
                        cx.notify();
                    }
                }
                // While only another application has the keyboard, the field
                // stays as it is for whoever returns.
                InputEvent::Blur if window.is_window_active() => {
                    this.save_field(cx);
                    this.field_editor = None;
                    cx.notify();
                }
                InputEvent::Change => {
                    if let Some(editor) = &mut this.field_editor {
                        editor.is_wrong = false;
                    }
                    cx.notify();
                }
                InputEvent::Blur | InputEvent::Focus => {}
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.field_editor = Some(FieldEditor {
            id,
            input,
            is_wrong: false,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn open_field_calendar(&mut self, id: FieldId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let place = self.field_places.iter().find(|place| place.id == id);
        let (Some(task), Some(place)) = (data.task(self.task), place) else {
            return;
        };
        let Some(button) = place.spot.get() else {
            return;
        };
        let due = match data.field_value(task, id) {
            Some(FieldValue::Date(day)) => Some(Due::on(*day)),
            _ => None,
        };
        let days = (data.now(), Dates { start: None, due }, DateField::Day);
        let (home, task, workspace) = (place.focus.clone(), task.id, self.workspace.clone());
        self.calendar = Some(Calendar::open(
            button.bottom_left() + point(px(0.), px(4.)),
            days,
            home,
            window,
            cx,
            |this: &mut Self| this.calendar = None,
            move |dates, _, cx| {
                let day = dates.due.map(|due| FieldValue::Date(due.day()));
                menus::edit(&workspace, cx, |data| data.set_task_field(task, id, day));
            },
        ));
        cx.notify();
    }

    pub(super) fn render_fields(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        data.fields(task.project)
            .filter_map(|field| {
                let place = self
                    .field_places
                    .iter()
                    .find(|place| place.id == field.id)?;
                let editor = self.field_editor.as_ref();
                let editor = editor.filter(|it| it.id == field.id && !self.is_fixed(cx));
                let value = match (editor, field.kind) {
                    (Some(editor), _) => Self::render_field_editor(editor, field, cx),
                    (None, FieldKind::Checkbox) => Self::render_check(task, field, data, cx),
                    // On the button itself, the margin would make a menu's
                    // button narrower than its value.
                    (None, _) => div()
                        .min_w_0()
                        .ml(rems(-0.625))
                        .child(self.render_field_value(task, field, place, data, cx))
                        .into_any_element(),
                };
                let value = h_flex()
                    .relative()
                    .min_w_0()
                    .child(note_bounds(&place.spot))
                    .child(value);
                let icon = field_icon(field.kind);
                let name = SharedString::from(&field.name);
                Some(named_property(icon, name, value, cx).into_any_element())
            })
            .collect()
    }

    fn render_check(
        task: &Task,
        field: &Field,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = field.id;
        let is_checked = data.field_value(task, id).is_some();
        let label = if is_checked {
            "field.checked"
        } else {
            "field.unchecked"
        };
        Checkbox::new(("task-field", id.0))
            .checked(is_checked)
            .disabled(!data.can_change_task(task.id))
            .accessibility_label(SharedString::from(&field.name))
            .label(text(label))
            .on_click(cx.listener(move |this, is_on: &bool, _, cx| {
                this.set_field(id, is_on.then_some(FieldValue::Checked), cx);
            }))
            .into_any_element()
    }

    fn render_field_editor(editor: &FieldEditor, field: &Field, cx: &Context<Self>) -> AnyElement {
        v_flex()
            .id("field-editor")
            .test_support()
            .key_context("FieldEditor")
            .on_action(cx.listener(|this, _: &CancelField, window, cx| {
                this.close_field(window, cx);
            }))
            .w_full()
            .py_1p5()
            .gap_1()
            .child(soft_input(&editor.input, cx).aria_label(SharedString::from(&field.name)))
            .when(editor.is_wrong, |editor| {
                editor.child(
                    div()
                        .type_meta()
                        .text_color(cx.theme().danger)
                        .child(text("field.not_a_number")),
                )
            })
            .into_any_element()
    }

    fn render_field_value(
        &self,
        task: &Task,
        field: &Field,
        place: &FieldPlace,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = field.id;
        let value = data.field_value(task, id);
        let words = value.map_or_else(
            || text("filter.empty"),
            |value| field_value_label(field, value, data),
        );
        let face = match value {
            Some(value @ (FieldValue::Choice(_) | FieldValue::Person(_))) => {
                field_mark(field, value, data, cx)
            }
            Some(_) => div()
                .min_w_0()
                .truncate()
                .tabular()
                .child(words.clone())
                .into_any_element(),
            None => div()
                .text_color(cx.theme().muted_foreground)
                .child(words.clone())
                .into_any_element(),
        };
        if self.is_fixed(cx) {
            // As far to the left as the values of the other properties.
            return div().px(rems(0.625)).child(face).into_any_element();
        }
        let has_menu = !matches!(field.kind, FieldKind::Text | FieldKind::Number);
        let button = Button::new(("task-field", id.0))
            .track_focus(&place.focus)
            .ghost()
            .h_8()
            .max_w_full()
            .min_w_0()
            .px(rems(0.625))
            .rounded(px(16.))
            .accessibility_label(format!("{}: {words}", field.name))
            .when(value.is_some(), |button| button.tooltip(words))
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .child(face)
                    .when(has_menu, |button| {
                        button.child(Icon::new(IconName::ChevronDown).xsmall())
                    }),
            );
        let choices: Choices<Option<FieldValue>> = match field.kind {
            FieldKind::Text | FieldKind::Number | FieldKind::Checkbox => {
                let write = cx.listener(move |this, _, window, cx| {
                    this.write_field(id, window, cx);
                });
                return button.on_click(write).into_any_element();
            }
            FieldKind::Date => {
                let open = cx.listener(move |this, _, window, cx| {
                    this.open_field_calendar(id, window, cx);
                });
                return button.on_click(open).into_any_element();
            }
            FieldKind::Choice => {
                let options = field.options();
                let options =
                    options.map(|it| (Some(FieldValue::Choice(it.id)), (&it.name).into()));
                options.collect()
            }
            FieldKind::Person => {
                let people = people_in(data, task.project).into_iter();
                let people = people.map(|(id, name)| (Some(FieldValue::Person(id)), name));
                people.collect()
            }
        };
        self.render_field_choices(button, id, choices, value)
    }

    fn render_field_choices(
        &self,
        button: Button,
        id: FieldId,
        choices: Choices<Option<FieldValue>>,
        current: Option<&FieldValue>,
    ) -> AnyElement {
        let (task, workspace) = (self.task, self.workspace.clone());
        // A menu tells its rows apart by a number.
        let place = choices
            .iter()
            .position(|(value, _)| value.as_ref() == current);
        let place = place.filter(|_| current.is_some());
        button
            .dropdown_menu(move |menu, _, _| {
                let rows: Choices<Option<usize>> = choices
                    .iter()
                    .enumerate()
                    .map(|(ix, (_, name))| (Some(ix), name.clone()))
                    .collect();
                let values: Vec<_> = choices.iter().map(|(value, _)| value.clone()).collect();
                let workspace = workspace.clone();
                let pick = move |ix: Option<usize>, _: &mut Window, cx: &mut App| {
                    let value = ix.and_then(|ix| values.get(ix).cloned()).flatten();
                    menus::edit(&workspace, cx, |data| data.set_task_field(task, id, value));
                };
                let empty = [(None, text("filter.empty"))];
                let menu = choose(menu, &empty, place, pick.clone());
                if rows.is_empty() {
                    return menu;
                }
                choose(menu.separator(), &rows, place, pick)
            })
            .into_any_element()
    }
}
