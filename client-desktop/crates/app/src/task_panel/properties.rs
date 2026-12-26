//! The properties of a task in its panel, each as a button that changes it.

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::DropdownMenu,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{Capability, ProjectId, Task, Workspace};
use inupm_tasks::{
    DateField, TaskAction, helpers_named,
    menus::{self, Ask, Property},
    note_bounds, tag_names, tag_pills, team,
};
use inupm_ui::{
    PersonToken, StatusGlyph, Tint, TokenSize, TypeScale, date_label, due_date_label, due_label,
    priority_label, stage_tint, task_status_label, text,
};

use super::TaskPanel;

impl TaskPanel {
    /// The value of a property as a button that offers the other values.
    fn picker(&self, property: Property, value: Value, cx: &Context<Self>) -> AnyElement {
        // Moving gives a task another key, which has its own way to the server.
        let is_offered = property != Property::Project
            || TaskAction::MoveTo(ProjectId(0)).is_offered(self.workspace.read(cx));
        if self.is_fixed(cx) || !is_offered {
            return plain(value).into_any_element();
        }
        let (id, name) = match property {
            Property::Status => ("task-status", "task.status"),
            Property::Owner => ("task-owner", "task.owner"),
            Property::Priority => ("task-priority", "task.priority"),
            Property::Due => ("task-due", "task.due"),
            Property::Project => ("task-project", "task.project"),
        };
        let panel = cx.entity().downgrade();
        let (task, workspace) = (self.task, self.workspace.clone());
        let due_focus = self.due_focus.clone();
        let (label, face, tint) = (value.label, value.face, value.tint);
        let spoken = format!("{}: {label}", text(name));
        let spot = note_bounds(&self.spots[property as usize]);
        h_flex()
            .relative()
            .child(spot)
            .child(
                Button::new(id)
                    .when(property == Property::Due, |button| {
                        button.track_focus(&self.due_focus)
                    })
                    .ghost()
                    .h_8()
                    .px(rems(0.625))
                    .rounded(px(16.))
                    .map(|button| match tint {
                        Some(tint) => button.bg(tint.fill).text_color(tint.ink),
                        // Lines the text up with values that are not buttons.
                        None => button.ml(rems(-0.625)),
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .children(face)
                            .child(
                                // The longest names still leave room for the arrow.
                                div().max_w(rems(10.5)).truncate().child(label),
                            )
                            .child(Icon::new(IconName::ChevronDown).xsmall()),
                    )
                    .accessibility_label(spoken)
                    .dropdown_menu(move |menu, _, cx| {
                        let Some(task) = workspace.read(cx).task(task).cloned() else {
                            return menu;
                        };
                        let ask = Self::answer(panel.clone(), due_focus.clone());
                        menus::property(menu, property, &task, &workspace, ask, cx)
                    }),
            )
            .into_any_element()
    }

    /// Does what a menu cannot do itself. The calendar later returns the
    /// keyboard to `home`.
    pub(super) fn answer(
        panel: WeakEntity<Self>,
        home: FocusHandle,
    ) -> impl Fn(Ask, &mut Window, &mut App) + 'static {
        move |ask, window, cx| {
            // An error means the panel closed.
            _ = panel.update(cx, |panel, cx| match ask {
                Ask::Calendar(field) => panel.open_calendar(field, home.clone(), window, cx),
                Ask::Project(to) => panel.act(TaskAction::MoveTo(to), window, cx),
                Ask::Repeat => Self::open_repeat_after_menu(home.clone(), window, cx),
            });
        }
    }

    pub(super) fn render_properties(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_late = task.is_late(data.now());
        let late = (task.days_late(data.now()) > 0)
            .then(|| due_label(task, data.now()))
            .flatten();
        let owner = data.member(task.owner);
        let project = data.project(task.project);
        let project = project.map_or_default(|project| (&project.name).into());
        let project = self.picker(Property::Project, Value::text(project), cx);
        let due = task.due.map_or_else(
            || text("task.no_due"),
            |due| due_date_label(due, data.now()),
        );
        let status = self.picker(
            Property::Status,
            Value {
                label: task_status_label(task, data),
                face: Some(StatusGlyph::of(task, data).into_any_element()),
                tint: data.stage(task.stage()).map(|stage| stage_tint(stage, cx)),
            },
            cx,
        );
        let is_private = data.is_private_task(task.id);
        let has_details = data.offers(Capability::TaskDetails);
        let owner = self.picker(
            Property::Owner,
            Value {
                label: owner.map_or_default(|owner| (&owner.name).into()),
                face: owner.map(|owner| {
                    PersonToken::new(owner)
                        .size(TokenSize::Small)
                        .into_any_element()
                }),
                tint: None,
            },
            cx,
        );
        let due = h_flex()
            .gap_1()
            .tabular()
            // Its time passed today, which no number of days says.
            .when(is_late && late.is_none(), |due| {
                due.text_color(cx.theme().danger)
            })
            .child(self.picker(Property::Due, Value::text(due), cx))
            .children(late.map(|late| div().text_color(cx.theme().danger).child(late)));
        let priority = Value::text(priority_label(task.priority));
        let priority = self.picker(Property::Priority, priority, cx);
        v_flex()
            .type_row()
            .child(property(AppIcon::CircleDot, "task.status", status, cx))
            .map(|rows| {
                if is_private {
                    // Nobody else can hold it or help.
                    let only_you = text("private.only_you");
                    return rows.child(property(AppIcon::Lock, "private.seen_by", only_you, cx));
                }
                rows.child(property(AppIcon::UserRound, "task.owner", owner, cx))
                    .children(has_details.then(|| {
                        let helpers = Self::render_helpers(task, data, cx);
                        property(AppIcon::HandHelping, "helper.title", helpers, cx)
                    }))
            })
            .children(self.render_start(task, data, cx))
            .child(property(AppIcon::CalendarDays, "task.due", due, cx))
            .children(self.render_repeat(task, data, cx))
            .child(property(AppIcon::Flag, "task.priority", priority, cx))
            .children(has_details.then(|| {
                let tags = self.render_tags(task, data, cx);
                property(AppIcon::Tag, "tag.title", tags, cx)
            }))
            .child(property(AppIcon::FolderKanban, "task.project", project, cx))
            .children(self.render_parent(task, data, cx))
            .children(self.render_fields(task, data, cx))
    }

    /// The first day of work, once someone chose one.
    fn render_start(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let day = date_label(task.start?, data.now());
        let label = text("date.start");
        if self.is_fixed(cx) {
            let day = plain(Value::text(day));
            return Some(
                property(AppIcon::CalendarRange, "date.start", day, cx).into_any_element(),
            );
        }
        let button = Button::new("task-start")
            .track_focus(&self.start_focus)
            .ghost()
            .h_8()
            .px(rems(0.625))
            .ml(rems(-0.625))
            .rounded(px(16.))
            .child(
                h_flex()
                    .gap_2()
                    .child(day.clone())
                    .child(Icon::new(IconName::ChevronDown).xsmall()),
            )
            .accessibility_label(format!("{label}: {day}"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_calendar(DateField::Start, this.start_focus.clone(), window, cx);
            }));
        let value = h_flex()
            .relative()
            .tabular()
            .child(note_bounds(&self.start_spot))
            .child(button);
        Some(property(AppIcon::CalendarRange, "date.start", value, cx).into_any_element())
    }

    fn render_tags(&self, task: &Task, data: &Workspace, cx: &Context<Self>) -> AnyElement {
        let tags = data.tags_on(task);
        let names = if tags.is_empty() {
            text("tag.no_tags")
        } else {
            tag_names(&tags, data).into()
        };
        let pills = tag_pills(&tags, 2, data, cx);
        let value = pills.map_or_else(|| names.clone().into_any_element(), Div::into_any_element);
        if self.is_fixed(cx) {
            return h_flex().min_w_0().h_8().child(value).into_any_element();
        }
        h_flex()
            .min_w_0()
            .relative()
            .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                this.closes_tags = this.tag_picker.is_some();
            }))
            .child(note_bounds(&self.tags_spot))
            .child(
                Button::new("task-tags")
                    .track_focus(&self.tags_focus)
                    .ghost()
                    .h_8()
                    .max_w_full()
                    .min_w_0()
                    .px(rems(0.625))
                    .ml(rems(-0.625))
                    .rounded(px(16.))
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_2()
                            .child(value)
                            .child(Icon::new(IconName::ChevronDown).xsmall()),
                    )
                    .tooltip(text("shortcuts.change_tags"))
                    .accessibility_label(format!("{}: {names}", text("tag.title")))
                    .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                        // The press already closed the list that was open.
                        if event.is_keyboard() || !this.closes_tags {
                            this.open_tags(this.tags_focus.clone(), window, cx);
                        }
                    })),
            )
            .into_any_element()
    }

    /// The way back to the task that this one is part of.
    fn render_parent(
        &self,
        task: &Task,
        data: &Workspace,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let parent = data.parent_of(task.id)?;
        let (shell, id) = (self.shell.clone(), parent.id);
        let title = SharedString::from(&parent.title);
        let button = Button::new("go-to-parent")
            .ghost()
            .h_8()
            .max_w_full()
            .px(rems(0.625))
            .ml(rems(-0.625))
            .rounded(px(16.))
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .child(StatusGlyph::of(parent, data))
                    .child(div().min_w_0().truncate().child(title.clone())),
            )
            .tooltip(title.clone())
            .accessibility_label(format!("{}: {} {title}", text("task.parent"), parent.key))
            .on_click(move |_, window, cx| Self::visit(&shell, id, window, cx));
        let leave = Button::new("leave-parent")
            .ghost()
            .small()
            .icon(AppIcon::Unlink)
            .text_color(cx.theme().muted_foreground)
            .accessibility_label(text("task.leave_whole"))
            .tooltip(text("task.leave_whole"))
            .on_click(cx.listener(|this, _, window, cx| this.act(TaskAction::Leave, window, cx)));
        let value = h_flex()
            .gap_1()
            .child(div().flex_1().min_w_0().child(button))
            .children((!self.is_fixed(cx)).then_some(leave));
        Some(property(AppIcon::ListTree, "task.parent", value, cx).into_any_element())
    }

    /// Whoever works on the task with its owner, as a button that asks for
    /// others.
    fn render_helpers(task: &Task, data: &Workspace, cx: &Context<Self>) -> AnyElement {
        let names = helpers_named(task, data);
        let words = names
            .clone()
            .map_or_else(|| text("helper.none"), Into::into);
        let mut helpers = task.helpers().filter_map(|id| data.member(id));
        let only = helpers.next().filter(|_| helpers.next().is_none());
        // One person has room for a name.
        let name = match (only, &names) {
            (Some(helper), _) => Some(SharedString::from(&helper.name)),
            (None, None) => Some(words.clone()),
            (None, Some(_)) => None,
        };
        let people = h_flex()
            .min_w_0()
            .gap_2()
            .children(team(task, data, 5, cx.theme().popover))
            .children(name.map(|name| div().max_w(rems(10.5)).truncate().child(name)));
        if !data.can_change_task(task.id) {
            return people.h_8().into_any_element();
        }
        let button = Button::new("task-helpers")
            .ghost()
            .h_8()
            .max_w_full()
            .px(rems(0.625))
            .ml(rems(-0.625))
            .rounded(px(16.))
            .child(people.child(Icon::new(IconName::ChevronDown).xsmall()))
            .tooltip(words.clone())
            .accessibility_label(format!("{}: {words}", text("helper.title")))
            .on_click(cx.listener(|this, _, window, cx| {
                this.act(TaskAction::Helpers, window, cx);
            }));
        h_flex().child(button).into_any_element()
    }
}

/// A property that cannot be changed, without the look of a button.
fn plain(value: Value) -> impl IntoElement {
    let Value { label, face, tint } = value;
    h_flex().child(
        h_flex()
            .h_8()
            .gap_2()
            .when_some(tint, |value, tint| {
                value
                    .px(rems(0.625))
                    .rounded(px(16.))
                    .bg(tint.fill)
                    .text_color(tint.ink)
            })
            .children(face)
            .child(div().min_w_0().truncate().child(label)),
    )
}

/// What a property button shows.
struct Value {
    label: SharedString,
    face: Option<AnyElement>,
    tint: Option<Tint>,
}

impl Value {
    fn text(label: SharedString) -> Self {
        Self {
            label,
            face: None,
            tint: None,
        }
    }
}

pub(super) fn property(
    icon: AppIcon,
    label: &str,
    value: impl IntoElement,
    cx: &App,
) -> impl IntoElement {
    named_property(icon, text(label), value, cx)
}

/// The same for something that people named themselves.
pub(super) fn named_property(
    icon: AppIcon,
    label: SharedString,
    value: impl IntoElement,
    cx: &App,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .min_h(rems(2.875))
        .gap_3()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(Icon::new(icon).small().text_color(muted))
        .child(div().flex_none().w(rems(5.)).text_color(muted).child(label))
        .child(div().flex_1().min_w_0().child(value.into_any_element()))
}
