//! The calendar: a month or a week of tasks on the days they take.

mod chip;
mod draw;
mod meetings;
mod returning;
mod scale;

pub(crate) use draw::reveal_after_drawing;
pub(crate) use scale::Scale;

use std::{cell::Cell, rc::Rc};

use gpui_kit::{Bounds, Context, DragMoveEvent, Pixels, ScrollHandle, point, px};
use inupm_domain::{Month, TaskId};
use inupm_ui::Marks;

use crate::{
    TasksEvent, TasksView,
    agenda::{Agenda, Slot, Weeks},
    board::DraggedTask,
    menus::midday,
    view::Spot,
};

/// Dragging this close to an edge scrolls.
const EDGE: Pixels = px(40.);
const SCROLL_STEP: Pixels = px(12.);
/// Between a revealed task and the edge, with its outline.
const MARGIN: Pixels = px(4.);

pub struct MonthState {
    pub weeks: Weeks,
    pub agenda: Agenda,
    scroll: ScrollHandle,
    undated_scroll: ScrollHandle,
    /// Where the weeks were drawn.
    marks: Marks,
    /// A day to scroll to once the weeks were drawn.
    waits_for: Option<u32>,
    /// A task to bring into view once it is drawn.
    to_reveal: Option<TaskId>,
    /// The selected task, if it was in view when drawn last.
    pub in_sight: Rc<Cell<Option<TaskId>>>,
    /// Where the weeks were drawn last. Their height depends on it.
    area: Spot,
    /// Only meaningful while a drag is active.
    over: Option<Slot>,
    /// Where the pointer went down, which can be any day of a long task.
    grabbed: Option<Slot>,
    /// The slot that shows more than fits, and how many tasks.
    opened: Option<(Slot, usize)>,
}

impl MonthState {
    pub fn new(month: Month) -> Self {
        Self {
            weeks: Weeks::of(month),
            agenda: Agenda::default(),
            scroll: ScrollHandle::new(),
            undated_scroll: ScrollHandle::new(),
            marks: Marks::default(),
            waits_for: None,
            to_reveal: None,
            in_sight: Rc::default(),
            area: Rc::default(),
            over: None,
            grabbed: None,
            opened: None,
        }
    }

    /// The tasks on screen, also those that a full day only counts.
    pub fn shown(&self) -> impl Iterator<Item = TaskId> {
        self.agenda.within(self.weeks.days())
    }

    fn show(&mut self, weeks: Weeks) {
        if self.weeks != weeks {
            self.weeks = weeks;
            self.opened = None;
            self.marks.forget();
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
    }

    /// The page of the same kind that has a day.
    fn page_of(&self, day: u32) -> Weeks {
        if self.weeks.is_month() {
            Weeks::of(midday(day).date().0)
        } else {
            Weeks::around(day)
        }
    }

    /// Turns to the page of a day unless the day is on screen, and scrolls to
    /// its week.
    pub fn show_day(&mut self, day: u32) {
        if self.weeks.week_of(day).is_none() {
            self.show(self.page_of(day));
        }
        self.marks.forget();
        let week = self.weeks.week_of(day);
        if let Some(week) = week.and_then(|week| usize::try_from(week).ok()) {
            self.scroll.scroll_to_item(week);
        }
    }

    pub fn reveal(&mut self, id: TaskId) {
        let Some((slot, _)) = self.agenda.find(id) else {
            return;
        };
        if let Slot::Day(due) = slot {
            // A long task can be on screen without the day it is due.
            let days = self.agenda.days_of(id);
            let mut days = days.into_iter().flatten().rev();
            let shown = days.find(|day| self.weeks.week_of(*day).is_some());
            let is_opened = self.opened.is_some_and(|(opened, _)| opened == slot);
            // An opened day can be taller than the page, so its week as a whole
            // says little about the task.
            if !(shown.is_some() && is_opened) {
                self.show_day(shown.unwrap_or(due));
            }
        }
        self.to_reveal = Some(id);
    }

    /// The first task to go to when none on screen can be.
    pub fn nearest(&self) -> Option<TaskId> {
        let day = self.agenda.nearest(self.weeks.own_days().start)?;
        self.agenda.tasks(Slot::Day(day)).first().copied()
    }

    /// Where the selection goes on from here. The days on screen come right
    /// before the tasks without a date, which belong to no page.
    pub fn path(&self, from: TaskId) -> Vec<TaskId> {
        let days = self.weeks.days();
        let is_undated = self.agenda.tasks(Slot::Undated).contains(&from);
        if is_undated && self.agenda.count(days) > 0 {
            self.shown().collect()
        } else {
            self.agenda.all().collect()
        }
    }

    fn scroll_of(&self, slot: Slot) -> &ScrollHandle {
        match slot {
            Slot::Day(_) => &self.scroll,
            Slot::Undated => &self.undated_scroll,
        }
    }

    /// Scrolls no further than needed to show a task that is drawn here, and
    /// tells how far it moves.
    pub fn scroll_to(&self, id: TaskId, task: Bounds<Pixels>) -> Pixels {
        let Some((slot, _)) = self.agenda.find(id) else {
            return px(0.);
        };
        let scroll = self.scroll_of(slot);
        let (area, offset) = (scroll.bounds(), scroll.offset());
        let (top, bottom) = (task.top() - MARGIN, task.bottom() + MARGIN);
        let step = if top < area.top() {
            area.top() - top
        } else {
            (area.bottom() - bottom).min(px(0.))
        };
        let furthest = (-scroll.max_offset().y).min(px(0.));
        let next = (offset.y + step).clamp(furthest, px(0.));
        scroll.set_offset(point(offset.x, next));
        next - offset.y
    }

    pub fn end_drag(&mut self) {
        self.over = None;
        self.grabbed = None;
    }
}

impl TasksView {
    /// Shows the month or week after or before the current one.
    pub fn turn_page(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(next) = self.month.weeks.turned(forward) {
            self.month.show(next);
            cx.notify();
        }
    }

    pub fn month(&self) -> Month {
        self.month.weeks.month()
    }

    /// Switches between a month and a week. The selected task stays in view,
    /// or else today, if it was.
    pub(crate) fn show_by_month(&mut self, by_month: bool, cx: &mut Context<Self>) {
        let weeks = self.month.weeks;
        if weeks.is_month() == by_month {
            return;
        }
        let selected = self.selected.filter(|_| self.is_selection_shown());
        let days = selected.and_then(|id| self.month.agenda.days_of(id));
        let mut days = days.into_iter().flatten().rev();
        let today = self.workspace.read(cx).now().day();
        let day = days
            .find(|day| weeks.week_of(*day).is_some())
            .or_else(|| weeks.own_days().contains(&today).then_some(today));
        let next = match (by_month, day) {
            (true, Some(day)) => Weeks::of(midday(day).date().0),
            (true, None) => Weeks::of(weeks.month()),
            (false, day) => Weeks::around(day.unwrap_or(weeks.own_days().start)),
        };
        self.month.show(next);
        if let Some(day) = day {
            self.month.show_day(day);
        }
        if let Some(id) = selected {
            self.month.reveal(id);
        }
        cx.notify();
    }

    /// Shows the week that a day is in.
    fn show_week_of(&mut self, day: u32, cx: &mut Context<Self>) {
        self.month.show(Weeks::around(day));
        cx.notify();
    }

    /// Moves the selection to the nearest day that has tasks.
    pub(crate) fn step_day(&mut self, forward: bool, cx: &mut Context<Self>) {
        let place = self.selected.and_then(|id| self.month.agenda.find(id));
        let Some((slot, ix)) = place.filter(|_| self.is_selection_shown()) else {
            self.step(true, cx);
            return;
        };
        let agenda = &self.month.agenda;
        let on_screen = (slot == Slot::Undated && !forward)
            .then(|| agenda.last_within(self.month.weeks.days()));
        let tasks = on_screen.flatten().or_else(|| agenda.beside(slot, forward));
        if let Some(id) = tasks.and_then(|tasks| tasks.get(ix.min(tasks.len() - 1)).copied()) {
            self.select(id, cx);
        }
    }

    /// Moves the selected task by some days, with its start. A task without a
    /// due date stays without.
    pub(crate) fn postpone(&mut self, days: i32, cx: &mut Context<Self>) {
        if !self.is_selection_shown() {
            return;
        }
        let Some(id) = self.selected else {
            return;
        };
        if let Some((Slot::Day(day), _)) = self.month.agenda.find(id)
            && let Some(day) = day.checked_add_signed(days)
        {
            self.put_on(id, Slot::Day(day), cx);
            self.select(id, cx);
        }
    }

    pub(crate) fn put_on(&mut self, id: TaskId, slot: Slot, cx: &mut Context<Self>) {
        self.update_task(cx, |data| match slot {
            Slot::Day(day) => data.move_task_to_day(id, day),
            Slot::Undated => data.set_task_due(id, None),
        });
        self.arrange(cx);
    }

    fn drop_on(&mut self, id: TaskId, slot: Slot, cx: &mut Context<Self>) {
        self.month.over = None;
        self.dragging = None;
        let grabbed = self.month.grabbed.take();
        if self.selected != Some(id) {
            self.selected = Some(id);
            cx.emit(TasksEvent::Selected(id));
        }
        cx.notify();
        // The filters may have hidden the task while it was carried.
        let from = self.month.agenda.find(id);
        // The day under the pointer stays there, also in the middle of a task.
        let slot = match (slot, grabbed, from) {
            (Slot::Day(day), Some(Slot::Day(grabbed)), Some((Slot::Day(due), _))) => {
                Slot::Day(day + due.saturating_sub(grabbed))
            }
            _ => slot,
        };
        if from.is_none_or(|(from, _)| from != slot) {
            self.land(id);
            self.put_on(id, slot, cx);
        }
    }

    /// Notes the slot under the pointer, and scrolls near the edges.
    fn drag_over_slot(
        &mut self,
        slot: Slot,
        event: &DragMoveEvent<DraggedTask>,
        cx: &mut Context<Self>,
    ) {
        self.dragging = Some(event.drag(cx).id);
        let pointer = event.event.position;
        // Days that are scrolled away lie behind the rows above.
        let is_visible = slot == Slot::Undated
            || self
                .month
                .area
                .get()
                .is_some_and(|area| area.contains(&pointer));
        let next = if is_visible && event.bounds.contains(&pointer) {
            Some(slot)
        } else if self.month.over == Some(slot) {
            None
        } else {
            return;
        };
        if self.month.over != next {
            self.month.over = next;
            cx.notify();
        }
    }

    fn scroll_weeks(&self, event: &DragMoveEvent<DraggedTask>, cx: &mut Context<Self>) {
        let pointer = event.event.position;
        if !event.bounds.contains(&pointer) {
            return;
        }
        let step = if pointer.y < event.bounds.top() + EDGE {
            SCROLL_STEP
        } else if pointer.y > event.bounds.bottom() - EDGE {
            -SCROLL_STEP
        } else {
            return;
        };
        let scroll = &self.month.scroll;
        let (offset, furthest) = (scroll.offset(), -scroll.max_offset().y);
        let next = (offset.y + step).clamp(furthest.min(px(0.)), px(0.));
        if next != offset.y {
            scroll.set_offset(point(offset.x, next));
            cx.notify();
        }
    }

    /// Scrolls to a task that was drawn. Another one may have been selected
    /// since, which still has to be drawn.
    fn finish_reveal(&mut self, id: TaskId, cx: &mut Context<Self>) {
        if self.month.to_reveal != Some(id) {
            return;
        }
        self.month.to_reveal = None;
        if self.selected == Some(id)
            && let Some(bounds) = self.selected_bounds.get()
        {
            self.month.scroll_to(id, bounds);
            cx.notify();
        }
    }

    /// The selected task, if it is in view or about to be.
    fn task_in_sight(&self) -> Option<TaskId> {
        let id = self.selected.filter(|_| self.is_selection_shown())?;
        let (slot, _) = self.month.agenda.find(id)?;
        let area = self.month.scroll_of(slot).bounds();
        let bounds = self.selected_bounds.get()?;
        (self.month.to_reveal == Some(id) || area.contains(&bounds.center())).then_some(id)
    }

    /// Shows more of a full slot, or as much as fits again.
    fn open_slot(&mut self, slot: Slot, next: Option<(Slot, usize)>, cx: &mut Context<Self>) {
        let selected = self
            .selected
            .filter(|id| self.month.agenda.tasks(slot).contains(id));
        let before = self.month.opened.map(|(opened, _)| opened);
        self.month.opened = next;
        match (selected, slot) {
            (Some(id), _) => self.month.reveal(id),
            (None, Slot::Day(day)) => {
                // This day matters now, not a task on another one.
                self.month.in_sight.set(None);
                // Something above got shorter, so the day may have moved away.
                if next.is_none() || before.is_some_and(|before| before != slot) {
                    self.month.show_day(day);
                }
            }
            (None, Slot::Undated) => {}
        }
        cx.notify();
    }
}
