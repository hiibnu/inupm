//! Drawing the calendar.

use gpui_kit::{
    AnyElement, ClickEvent, Context, Div, DragMoveEvent, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Role, SharedString, StatefulInteractiveElement,
    Styled, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    canvas,
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{Due, TaskId};
use inupm_ui::{
    TypeScale, app_tokens, days_label, full_date_label, month_label, switch_option, text,
    text_count, text_with,
};

use super::{
    MonthState,
    chip::{Look, Part},
    scale::{CHIP, CHIP_GAP, DAY_LINE, Detail, GAP, LOOSE, MORE, Scale},
};
use crate::{
    TasksView,
    agenda::{Slot, Weeks, fit, weekdays},
    board::DraggedTask,
    lanes::{Bar, DayPlan, plan},
    menus::midday,
};

/// Between the edge of a day and its tasks.
const DAY_EDGE: f32 = 0.375;

impl TasksView {
    pub(crate) fn render_month(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let scale = Scale::new(&self.month, window.rem_size());
        let settle = self.settle(window, cx);
        let weeks = self.month.weeks;
        let rows: Vec<_> = (0..weeks.count())
            .zip(weeks.rows())
            .map(|(week, id)| {
                self.render_week(weeks, week, scale, settle, cx)
                    .child(self.month.marks().note(id, &self.month.scroll))
            })
            .collect();
        let names = weekdays().map(|weekday| {
            div()
                .flex_1()
                .min_w_0()
                .pl_3()
                .truncate()
                .child(text(&format!("date.weekday_{weekday}")))
        });
        v_flex()
            .size_full()
            .px_6()
            .pb_5()
            .child(self.render_month_bar(cx))
            .child(self.render_undated(scale, settle, cx))
            .child(
                h_flex()
                    .flex_none()
                    .gap(rems(GAP))
                    .pb_2()
                    .type_meta()
                    .text_color(cx.theme().muted_foreground)
                    .children(names),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(watch_area(&self.month, cx.entity().downgrade()))
                    .child(self.month.marks().settle())
                    .child(
                        v_flex()
                            .id("month")
                            .test_support()
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.month.scroll)
                            .gap(rems(GAP))
                            .on_drag_move(cx.listener(
                                |this, event: &DragMoveEvent<DraggedTask>, _, cx| {
                                    this.scroll_weeks(event, cx);
                                },
                            ))
                            .children(rows),
                    )
                    .vertical_scrollbar(&self.month.scroll),
            )
            .child(reveal_after_drawing(cx.entity().downgrade()))
    }

    /// The days of one week, with the tasks that cross them on top.
    fn render_week(
        &self,
        weeks: Weeks,
        week: u32,
        scale: Scale,
        settle: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let agenda = &self.month.agenda;
        let days: [_; 7] = std::array::from_fn(|weekday| {
            let weekday = u32::try_from(weekday).ok()?;
            weeks.day(week, weekday)
        });
        let meetings = self.meetings_in(days, cx);
        let opened = self.month.opened.and_then(|(slot, limit)| match slot {
            Slot::Day(day) if days.contains(&Some(day)) => Some((day, limit)),
            _ => None,
        });
        let room = opened.map_or(scale.room, |(_, limit)| limit.max(scale.room));
        let plan = plan(agenda, days, room, self.selected);
        // Whether the opened day can close again.
        let is_full = opened.is_some_and(|(day, _)| agenda.on(day) > scale.room);
        let cells: Vec<_> = days
            .into_iter()
            .zip(plan.days)
            .zip(&meetings.days)
            .map(|((day, plan), its)| {
                let Some(day) = day else {
                    return div().flex_1().into_any_element();
                };
                let note = if plan.hidden > 0 {
                    Some((plan.hidden, Some((Slot::Day(day), room + MORE))))
                } else if is_full && opened.is_some_and(|(opened, _)| opened == day) {
                    Some((0, None))
                } else {
                    None
                };
                let note = note.map(|(hidden, next)| {
                    Self::render_note(Slot::Day(day), scale.detail, hidden, next, cx)
                });
                let its = self.render_meetings(its, meetings.is_cut, scale, cx);
                self.render_day(day, (plan, note, its), scale, settle, cx)
            })
            .collect();
        let bars: Vec<_> = plan
            .bars
            .into_iter()
            .filter_map(|bar| self.render_bar(bar, (weeks, week), scale, settle, cx))
            .collect();
        // Taller than the others once a full day is opened.
        div()
            .relative()
            .flex()
            .flex_none()
            .min_h(scale.week)
            .gap(rems(GAP))
            .children(cells)
            .children(bars)
    }

    /// A task that takes several days, from the edge of the first to the edge
    /// of the last. Where it goes on in another week it has no end.
    fn render_bar(
        &self,
        bar: Bar,
        (weeks, week): (Weeks, u32),
        scale: Scale,
        settle: f32,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let due = *self.month.agenda.days_of(bar.task)?.end();
        let last_day = weeks.days().end.saturating_sub(1);
        let part = if weeks.week_of(due.min(last_day)) == Some(week) {
            Part::Main
        } else {
            Part::Rest { week: week.into() }
        };
        let detail = scale.detail_across(bar.to - bar.from + 1);
        let look = Look {
            part,
            detail,
            starts: bar.starts,
            ends: bar.ends,
        };
        let chip = self.render_chip(bar.task, look, settle, cx)?;
        let sevenths = |days: usize| f32::from(u8::try_from(days).unwrap_or(7)) / 7.;
        let (left, right) = (sevenths(bar.from), 1. - sevenths(bar.to + 1));
        let lane = f32::from(u8::try_from(bar.lane).unwrap_or(u8::MAX));
        let edge = |is_end: bool| if is_end { DAY_EDGE } else { 0. };
        Some(
            div()
                .absolute()
                // Below the outline of the day.
                .top(rems(0.0625 + DAY_LINE + lane * (CHIP + CHIP_GAP)))
                .left(relative(left))
                .right(relative(right))
                .pl(rems(left * GAP + edge(bar.starts)))
                .pr(rems(right * GAP + edge(bar.ends)))
                .child(chip),
        )
    }

    /// The way to other pages, the page, and the way back. The arrows come
    /// first, so a longer name does not push them from under the pointer.
    fn render_month_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let weeks = self.month.weeks;
        let agenda = &self.month.agenda;
        let now = self.workspace.read(cx).now();
        let count = agenda.count(weeks.own_days());
        // Without this a filter could seem to match nothing at all.
        let elsewhere = (agenda.count(weeks.days()) == 0)
            .then(|| agenda.nearest(weeks.own_days().start))
            .flatten();
        let (is_month, is_compact) = (weeks.is_month(), self.is_compact());
        let name = page_name(&weeks, is_compact);
        let (none, one, many) = if is_month {
            ("calendar.none", "calendar.one", "calendar.count")
        } else {
            (
                "calendar.none_week",
                "calendar.one_week",
                "calendar.count_week",
            )
        };
        let (previous, next) = if is_month {
            ("date.previous_month", "date.next_month")
        } else {
            ("date.previous_week", "date.next_week")
        };
        let turn = |id: &'static str, icon, name: &str, forward| {
            Button::new(id)
                .ghost()
                .icon(icon)
                .accessibility_label(text(name))
                .tooltip(text(name))
                .on_click(cx.listener(move |this, _, _, cx| this.turn_page(forward, cx)))
        };
        h_flex()
            .flex_none()
            .pt_1p5()
            .pb_3()
            .gap_1()
            .child(
                turn("calendar-previous", AppIcon::ChevronLeft, previous, false)
                    .disabled(weeks.turned(false).is_none()),
            )
            .child(turn("calendar-next", AppIcon::ChevronRight, next, true))
            .child(
                div()
                    .id("calendar-month")
                    .test_support()
                    .min_w_0()
                    .truncate()
                    .type_heading()
                    .pl_2()
                    .child(name),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl_2()
                    .truncate()
                    .type_meta()
                    .tabular()
                    .text_color(cx.theme().muted_foreground)
                    // A cut sentence says nothing.
                    .when(!is_compact, |words| {
                        words.child(match count {
                            0 => text(none),
                            _ => text_count(one, many, count as u64),
                        })
                    }),
            )
            .children(elsewhere.map(|day| {
                Button::new("calendar-nearest")
                    .ghost()
                    .accessibility_label(text("calendar.nearest"))
                    .map(|button| {
                        if self.is_compact() {
                            button
                                .icon(AppIcon::CalendarDays)
                                .tooltip(text("calendar.nearest"))
                        } else {
                            button.label(text("calendar.nearest"))
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.month.show_day(day);
                        cx.notify();
                    }))
            }))
            .child(self.render_span(cx))
            .child(
                Button::new("calendar-today")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("date.today"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.month.show(this.month.page_of(now.day()));
                        this.month.show_day(now.day());
                        cx.notify();
                    })),
            )
    }

    /// The switch between a month and a week.
    fn render_span(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_month = self.month.weeks.is_month();
        let options = [
            (
                "calendar-by-month",
                "calendar.month",
                AppIcon::Calendar,
                true,
            ),
            (
                "calendar-by-week",
                "calendar.week",
                AppIcon::CalendarRange,
                false,
            ),
        ];
        let options = options.map(|(id, label, icon, by_month)| {
            let has_words = !self.is_snug();
            let choose = cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                this.show_by_month(by_month, cx);
                this.focus.focus(window, cx);
            });
            let is_chosen = is_month == by_month;
            switch_option(id, text(label), icon, is_chosen, has_words, cx, choose)
        });
        h_flex()
            .id("calendar-span")
            .role(Role::TabList)
            .flex_none()
            .mr_2()
            .p(rems(0.1875))
            .gap(rems(0.1875))
            .rounded(rems(0.8125))
            .bg(cx.theme().tab_bar_segmented)
            .children(options)
    }

    /// Tasks without a date in one row, which can also take a date away.
    pub(crate) fn render_undated(
        &self,
        scale: Scale,
        settle: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let slot = Slot::Undated;
        let (ids, note) = self.fill_undated(scale.loose, cx);
        let is_opened = self.month.opened.is_some_and(|(opened, _)| opened == slot);
        let is_empty = ids.is_empty();
        let chips: Vec<_> = ids
            .into_iter()
            .filter_map(|id| self.render_chip(id, Look::whole(Detail::Title), settle, cx))
            .map(|chip| div().w(rems(LOOSE)).max_w_full().min_w_0().child(chip))
            .collect();
        let theme = cx.theme();
        let count = self.month.agenda.tasks(slot).len();
        self.slot_area(slot, cx)
            .test_support()
            .aria_label(format!("{}, {count}", text("task.no_due")))
            .flex_none()
            .mb_3()
            .p(rems(0.375))
            .pl_3()
            .flex()
            .items_start()
            .gap_3()
            .child(
                h_flex()
                    .flex_none()
                    .h(rems(CHIP))
                    .gap_2()
                    .type_meta()
                    .text_color(theme.muted_foreground)
                    .child(text("task.no_due"))
                    .child(div().tabular().child(count.to_string())),
            )
            .child(
                h_flex()
                    .id("undated-tasks")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .gap(rems(GAP))
                    .when(is_opened, |row| {
                        row.flex_wrap()
                            .max_h(rems(9.))
                            .overflow_y_scroll()
                            .track_scroll(&self.month.undated_scroll)
                    })
                    .children(chips)
                    .children(note)
                    .when(is_empty, |row| {
                        row.h(rems(CHIP)).child(
                            div()
                                .type_meta()
                                .truncate()
                                .text_color(theme.muted_foreground)
                                .child(text("calendar.drop_undated")),
                        )
                    }),
            )
    }

    /// The surface of a day or of the row without dates: it takes a dropped
    /// task and lights up under one.
    fn slot_area(&self, slot: Slot, cx: &Context<Self>) -> gpui_kit::Stateful<gpui_kit::Div> {
        let theme = cx.theme();
        let is_target = cx.has_active_drag() && self.month.over == Some(slot);
        let id = match slot {
            Slot::Day(day) => ("calendar-day", u64::from(day)).into(),
            Slot::Undated => gpui_kit::ElementId::from("calendar-undated"),
        };
        div()
            .id(id)
            .role(Role::Group)
            .rounded(rems(0.875))
            .border_1()
            .border_color(if is_target {
                theme.ring
            } else {
                theme.transparent
            })
            .bg(app_tokens(cx).lane)
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DraggedTask>, _, cx| {
                    this.drag_over_slot(slot, event, cx);
                }),
            )
            // Also under the tasks, so a drag knows which day it began on.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| this.month.grabbed = Some(slot)),
            )
            .on_drop(cx.listener(move |this, dragged: &DraggedTask, _, cx| {
                this.drop_on(dragged.id, slot, cx);
            }))
    }

    fn render_day(
        &self,
        day: u32,
        (plan, note, meetings): (DayPlan, Option<Button>, Vec<AnyElement>),
        scale: Scale,
        settle: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slot = Slot::Day(day);
        let count = self.month.agenda.on(day);
        let detail = if note.is_none() {
            scale
                .beside(meetings.len())
                .detail_below(plan.under_bars, plan.chips.len())
        } else {
            scale.detail
        };
        let is_tall = detail.lines() > 1;
        let lanes = plan.chips.iter().map(|(lane, _)| lane + 1).max();
        let lanes = lanes.unwrap_or(0).max(plan.under_bars);
        let mut chips = plan.chips.into_iter().peekable();
        // The bars lie on top of the days, so these leave their lanes empty.
        let mut rows: Vec<AnyElement> = Vec::with_capacity(lanes);
        for lane in 0..lanes {
            let chip = match chips.peek() {
                Some((next, _)) if !is_tall && *next == lane => chips.next(),
                _ if is_tall && lane >= plan.under_bars => chips.next(),
                _ => None,
            };
            let chip = chip.and_then(|(_, id)| {
                self.render_chip(id, Look::whole(detail), settle, cx)
                    .map(IntoElement::into_any_element)
            });
            if chip.is_some() || lane < plan.under_bars {
                rows.push(chip.unwrap_or_else(|| div().h(rems(CHIP)).into_any_element()));
            }
        }
        rows.extend(chips.filter_map(|(_, id)| {
            let chip = self.render_chip(id, Look::whole(detail), settle, cx)?;
            Some(chip.into_any_element())
        }));
        let theme = cx.theme();
        let is_today = self.workspace.read(cx).now().day() == day;
        let (month, number) = midday(day).date();
        let weeks = self.month.weeks;
        let is_outside = weeks.is_month() && month != weeks.month();
        let name = full_date_label(midday(day));
        let group = SharedString::from(format!("calendar-day-{day}"));
        self.slot_area(slot, cx)
            .test_support()
            .aria_label(format!("{name}, {count}"))
            .group(group.clone())
            .flex_1()
            .min_w_0()
            .px(rems(match detail {
                Detail::Number | Detail::Status => 0.25,
                _ => DAY_EDGE,
            }))
            .pb(rems(0.375))
            .when(is_outside, |area| {
                area.bg(app_tokens(cx).lane.opacity(0.45))
            })
            .child(
                h_flex()
                    .h(rems(DAY_LINE))
                    .justify_between()
                    .child(
                        h_flex()
                            .justify_center()
                            .min_w(rems(1.625))
                            .h(rems(1.625))
                            .rounded_full()
                            .type_meta()
                            .tabular()
                            .map(|label| {
                                if is_today {
                                    label
                                        .bg(theme.primary)
                                        .text_color(theme.primary_foreground)
                                        .font_weight(FontWeight::SEMIBOLD)
                                } else if is_outside {
                                    label.text_color(theme.muted_foreground)
                                } else {
                                    label.font_weight(FontWeight::MEDIUM)
                                }
                            })
                            .child(number.to_string()),
                    )
                    // The narrowest days have no room beside the number.
                    .children(
                        (scale.detail != Detail::Status && self.archived(cx).is_none())
                            .then(|| Self::render_add(day, group, cx)),
                    ),
            )
            .child(
                v_flex()
                    .gap(rems(CHIP_GAP))
                    .children(rows)
                    .children(note.map(|note| h_flex().child(note)))
                    .children(meetings),
            )
            .into_any_element()
    }

    /// Appears under the pointer to make a task for that day.
    fn render_add(day: u32, group: SharedString, cx: &Context<Self>) -> impl IntoElement + use<> {
        let add = text_with("task.new_in", "status", &full_date_label(midday(day)));
        div().invisible().group_hover(group, Styled::visible).child(
            Button::new(("new-task-on", day))
                .ghost()
                .xsmall()
                .icon(IconName::Plus)
                // Forty more stops would bury the rest. The form offers the
                // same date.
                .tab_stop(false)
                .accessibility_label(add.clone())
                .tooltip(add)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.create_due(None, Some(Due::on(day)), cx);
                })),
        )
    }

    /// The tasks without a date to draw, and a button for the rest or, once
    /// opened, for the way back.
    fn fill_undated(&self, room: usize, cx: &Context<Self>) -> (Vec<TaskId>, Option<Button>) {
        let slot = Slot::Undated;
        let tasks = self.month.agenda.tasks(slot);
        let opened = self.month.opened.filter(|(opened, _)| *opened == slot);
        let limit = opened.map_or(room, |(_, limit)| limit.max(room));
        let (ids, hidden) = fit(tasks, limit, self.selected);
        let next = (hidden > 0).then_some((slot, limit + MORE));
        let note =
            (tasks.len() > room).then(|| Self::render_note(slot, Detail::Title, hidden, next, cx));
        (ids, note)
    }

    /// Shows what a slot leaves out, or closes it again when nothing is.
    fn render_note(
        slot: Slot,
        detail: Detail,
        hidden: usize,
        next: Option<(Slot, usize)>,
        cx: &Context<Self>,
    ) -> Button {
        let label = if hidden > 0 {
            text_with("calendar.more", "count", &hidden.to_string())
        } else {
            text("calendar.less")
        };
        let id = match slot {
            Slot::Day(day) => ("calendar-more", u64::from(day)).into(),
            Slot::Undated => gpui_kit::ElementId::from("calendar-more-undated"),
        };
        Button::new(id)
            .ghost()
            .xsmall()
            .tab_stop(false)
            .accessibility_label(label.clone())
            .map(|button| {
                if detail.has_title() {
                    button.label(label)
                } else if hidden > 0 {
                    // The words are wider than such a day.
                    button.label(format!("+{hidden}")).tooltip(label)
                } else {
                    button.icon(AppIcon::ChevronUp).tooltip(label)
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_slot(slot, next, cx);
                this.focus.focus(window, cx);
            }))
    }
}

/// Asks for one more frame when a task waits to be revealed, because only
/// drawing tells where it stands.
pub(crate) fn reveal_after_drawing(view: WeakEntity<TasksView>) -> impl IntoElement {
    canvas(
        move |_, window, cx| {
            // An error means the page closed.
            if let Some(id) = view
                .read_with(cx, |view, _| {
                    view.month.in_sight.set(view.task_in_sight());
                    view.month.to_reveal
                })
                .unwrap_or_default()
            {
                window.on_next_frame(move |_, cx| {
                    _ = view.update(cx, |view, cx| view.finish_reveal(id, cx));
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_0()
}

/// Notes where the weeks are drawn. A new size is known only while drawing, so
/// the weeks follow it in the next frame. A selected task that was in view
/// stays there.
fn watch_area(state: &MonthState, view: WeakEntity<TasksView>) -> impl IntoElement + use<> {
    let (area, in_sight) = (state.area.clone(), state.in_sight.clone());
    canvas(
        move |bounds, window, _| {
            let before = area.replace(Some(bounds));
            if before.map(|before| before.size) != Some(bounds.size) {
                let seen = in_sight.get();
                window.on_next_frame(move |_, cx| {
                    // An error means the page closed.
                    _ = view.update(cx, |view, cx| {
                        if seen.is_some() && seen == view.selected {
                            view.month.to_reveal = seen;
                        }
                        view.month.finish_turn();
                        cx.notify();
                    });
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}

/// "Januari 2027", or the days of a week.
fn page_name(weeks: &Weeks, is_compact: bool) -> SharedString {
    if weeks.is_month() {
        return month_label(weeks.month());
    }
    let days = weeks.own_days();
    days_label(midday(days.start), midday(days.end - 1), is_compact)
}
