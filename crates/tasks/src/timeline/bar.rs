//! A task in the timeline: a bar from its start to its due date, or a round
//! mark on the day it is due.

use std::ops::RangeInclusive;

use gpui_kit::{
    AnyElement, AppContext, Context, ElementId, FontWeight, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{End, Moment, Task, TaskId};
use inupm_ui::{
    Elevation, StatusGlyph, TypeScale, date_label, days_label, due_label, stage_tint, text_with,
};

use super::draw::ROW;
use crate::{TasksView, board::DraggedTask, menus::midday};

/// The height of a bar, and the size of a round mark, in rem.
pub const BAR: f32 = 1.625;
/// The height of the words beside a bar.
const LATE: f32 = 1.125;
/// The width of the part that changes a date, half of it outside the bar.
const GRIP: f32 = 0.875;

/// Stronger than behind a word, because a bar has only its colour.
const FILL: f32 = 0.22;

/// One end of a bar while it is dragged.
#[derive(Clone)]
pub struct DraggedEnd {
    pub id: TaskId,
    pub end: End,
}

/// Says under the pointer which days a dragged task would take.
struct DateTip {
    view: WeakEntity<TasksView>,
    /// Where the pointer took hold of the bar.
    at: Pixels,
}

impl Render for DateTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // An error means the page closed.
        let label = self.view.read_with(cx, |view, cx| {
            let days = view.timeline.pull?.to;
            let due = days.due?.day();
            let start = days.start.map_or(due, Moment::day);
            Some(if start == due {
                date_label(midday(due), view.workspace.read(cx).now())
            } else {
                days_label(midday(start), midday(due), true)
            })
        });
        let theme = cx.theme();
        div().children(label.ok().flatten().map(|label| {
            h_flex()
                .ml(self.at)
                .mt(rems(BAR + 0.5))
                .h(rems(1.75))
                .px_3()
                .rounded_full()
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .floating(cx)
                .type_meta()
                .tabular()
                .text_color(theme.foreground)
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .child(label)
        }))
    }
}

/// Left edge and width.
#[derive(Clone, Copy)]
struct Place {
    x: Pixels,
    width: Pixels,
    is_mark: bool,
}

impl TasksView {
    /// The days a task takes, or would take where it is dragged to.
    pub(super) fn days_drawn(
        &self,
        task: &Task,
        cx: &Context<Self>,
    ) -> Option<RangeInclusive<u32>> {
        let pull = self.timeline.pull.filter(|_| cx.has_active_drag());
        match pull.filter(|pull| pull.task == task.id) {
            Some(pull) => {
                let due = pull.to.due?.day();
                Some(pull.to.start.map_or(due, Moment::day)..=due)
            }
            None => task.days(),
        }
    }

    fn place_of(&self, task: &Task, days: &RangeInclusive<u32>, rem: Pixels) -> Place {
        let axis = &self.timeline.axis;
        let (left, right) = (axis.x(*days.start()), axis.x(*days.end() + 1));
        if days.start() == days.end() && task.start.is_none() {
            let width = rem * BAR;
            return Place {
                x: (left + right - width) / 2.,
                width,
                is_mark: true,
            };
        }
        Place {
            x: left + px(1.),
            width: (right - left - px(2.)).max(px(3.)),
            is_mark: false,
        }
    }

    pub(super) fn render_track(
        &self,
        task: &Task,
        rem: Pixels,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let days = self.days_drawn(task, cx)?;
        let place = self.place_of(task, &days, rem);
        let axis = &self.timeline.axis;
        if place.x + place.width < px(4.) || place.x > axis.width - px(4.) {
            return Some(self.render_way(task, &days, place.x < px(0.), cx));
        }
        let id = task.id;
        let group = SharedString::from(format!("timeline-bar-{}", id.0));
        let grips = [(End::Start, place.x), (End::Due, place.x + place.width)];
        let grips = grips.map(|(end, x)| Self::render_grip(id, end, x, rem, group.clone(), cx));
        let data = self.workspace.read(cx);
        let (now, can_move) = (data.now(), data.can_change_task(id));
        let late = task.is_late(now).then(|| due_label(task, now)).flatten();
        Some(
            div()
                .group(group)
                .absolute()
                .inset_0()
                .child(self.render_shape(task, place, rem, cx))
                .children(late.map(|late| {
                    div()
                        .absolute()
                        .left(place.x + place.width + rem * 0.5)
                        .top(rems((ROW - LATE) / 2.))
                        .px_1()
                        .rounded(rems(0.25))
                        // Above the lines that cross it.
                        .bg(cx.theme().background)
                        .type_meta()
                        .tabular()
                        .whitespace_nowrap()
                        .text_color(cx.theme().danger)
                        .child(late)
                }))
                .children(grips.into_iter().filter(|_| can_move))
                .into_any_element(),
        )
    }

    /// The bar or the mark itself, which moves the task as a whole.
    fn render_shape(
        &self,
        task: &Task,
        place: Place,
        rem: Pixels,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let theme = cx.theme();
        let id = task.id;
        let is_selected = self.selected == Some(id);
        let can_move = data.can_change_task(id);
        let is_late = task.is_late(data.now());
        let tint = if is_late {
            theme.danger
        } else {
            data.stage(task.stage())
                .map_or(theme.muted_foreground, |stage| stage_tint(stage, cx).ink)
        };
        let tint = tint.opacity(FILL);
        let hover = theme.muted_foreground.opacity(0.45);
        let has_glyph = place.width >= rem * BAR;
        // Where the bar began before the first day on screen, its status stays
        // in sight.
        let hidden = (-place.x).max(px(0.));
        let hidden = hidden.min((place.width - rem * BAR).max(px(0.)));
        let radius = if place.is_mark { BAR / 2. } else { 0.5 };
        let (dragged, view) = (
            DraggedTask {
                id,
                workspace: self.workspace.clone(),
            },
            cx.weak_entity(),
        );
        h_flex()
            .id(("timeline-bar", id.0))
            .test_support()
            .aria_label(format!("{} {}", task.key, task.title))
            .absolute()
            .left(place.x)
            .w(place.width)
            .top(rems((ROW - BAR) / 2.))
            .h(rems(BAR))
            .rounded(rems(radius))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .raised(cx)
            .map(|bar| {
                if can_move {
                    bar.cursor_grab()
                } else {
                    bar.cursor_pointer()
                }
            })
            .map(|bar| {
                if is_selected {
                    bar.border_color(theme.ring)
                } else {
                    bar.hover(|style| style.border_color(hover))
                }
            })
            .child(
                h_flex()
                    .absolute()
                    .inset_0()
                    .rounded(rems(radius - 0.0625))
                    .bg(tint)
                    .map(|fill| {
                        if place.is_mark {
                            fill.justify_center()
                        } else {
                            fill.pl(rem * 0.25 + hidden)
                        }
                    })
                    .children(has_glyph.then(|| StatusGlyph::of(task, data))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _| this.grab(event)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.click(id, window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.open_context_menu(id, event.position, window, cx);
                }),
            )
            .when(can_move, |bar| {
                bar.on_drag(dragged, move |_, at, _, cx| {
                    let view = view.clone();
                    cx.new(|_| DateTip { view, at: at.x })
                })
            })
    }

    /// Changes the start or the due date. It shows while the pointer is over
    /// the task.
    fn render_grip(
        id: TaskId,
        end: End,
        x: Pixels,
        rem: Pixels,
        group: SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        let name = match end {
            End::Start => "timeline-start",
            End::Due => "timeline-due",
        };
        div()
            .id(ElementId::from((name, id.0)))
            .test_support()
            .absolute()
            .left(x - rem * (GRIP / 2.))
            .w(rems(GRIP))
            .top(rems((ROW - BAR) / 2.))
            .h(rems(BAR))
            .flex()
            .items_center()
            .justify_center()
            .cursor_ew_resize()
            .invisible()
            .group_hover(group, Styled::visible)
            .child(
                div()
                    .w(rems(0.25))
                    .h(rems(0.875))
                    .rounded_full()
                    .bg(cx.theme().ring),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.grab(event);
                    // The bar below would take it for its own.
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.click(id, window, cx)))
            .on_drag(DraggedEnd { id, end }, move |_, at, _, cx| {
                let view = view.clone();
                cx.new(|_| DateTip { view, at: at.x })
            })
    }

    fn grab(&mut self, event: &MouseDownEvent) {
        if let Some(day) = self.timeline.day_under(event.position) {
            self.timeline.grabbed = day;
        }
    }

    /// Leads to a task whose days are not on screen.
    fn render_way(
        &self,
        task: &Task,
        days: &RangeInclusive<u32>,
        is_before: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let day = if is_before { days.end() } else { days.start() };
        let day = date_label(midday(*day), self.workspace.read(cx).now());
        let id = task.id;
        let label = text_with("timeline.go_to", "key", &task.key);
        let icon = if is_before {
            AppIcon::ChevronLeft
        } else {
            AppIcon::ChevronRight
        };
        let icon = Icon::new(icon).xsmall();
        h_flex()
            .absolute()
            .inset_0()
            .px_1()
            .when(!is_before, Styled::justify_end)
            .child(
                Button::new(("timeline-way", id.0))
                    .ghost()
                    .small()
                    .bg(cx.theme().background)
                    .tab_stop(false)
                    .accessibility_label(format!("{label}, {day}"))
                    .tooltip(label)
                    .child(
                        h_flex()
                            .gap_1()
                            .type_meta()
                            .tabular()
                            .text_color(cx.theme().muted_foreground)
                            .map(|way| {
                                if is_before {
                                    way.child(icon).child(day)
                                } else {
                                    way.child(day).child(icon)
                                }
                            }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.focus.focus(window, cx);
                        this.select(id, cx);
                    })),
            )
            .into_any_element()
    }
}
