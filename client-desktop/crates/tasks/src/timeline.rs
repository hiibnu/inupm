//! The timeline: every task with a date as a bar across its days, in the rows
//! of the list.

mod arrows;
mod axis;
mod bar;
mod draw;
mod returning;

use std::{collections::HashMap, rc::Rc};

use gpui_kit::{Context, Pixels, Point, ScrollStrategy, UniformListScrollHandle, Window, px, rems};
use inupm_domain::{Dates, End, Layout, Row, Task, TaskId};

use crate::{TasksView, agenda::Slot, view::Spot};

use axis::Axis;
pub use axis::Zoom;
use returning::Left;

/// Dragging this close to an edge scrolls.
const EDGE: Pixels = px(40.);
const SCROLL_STEP: Pixels = px(14.);
/// Between a revealed bar and the edge, in rem.
const MARGIN: f32 = 2.5;

/// New dates for a task while its bar is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pull {
    task: TaskId,
    to: Dates,
}

pub struct TimelineState {
    zoom: Zoom,
    axis: Axis,
    left: Option<Left>,
    pub scroll: UniformListScrollHandle,
    /// The row of every task that has one.
    places: HashMap<TaskId, usize>,
    /// Where the days were drawn last.
    track: Spot,
    /// A task to bring into view once the width is known.
    to_reveal: Option<TaskId>,
    /// Only meaningful while a drag is active.
    pull: Option<Pull>,
    /// The day where the pointer went down.
    grabbed: u32,
}

impl TimelineState {
    pub fn new(today: u32) -> Self {
        let zoom = Zoom::default();
        Self {
            zoom,
            axis: Axis::around(today, zoom),
            left: None,
            scroll: UniformListScrollHandle::new(),
            places: HashMap::new(),
            track: Rc::default(),
            to_reveal: None,
            pull: None,
            grabbed: today,
        }
    }

    pub fn end_drag(&mut self) {
        self.pull = None;
    }

    /// The day under the pointer, if it is over the days.
    fn day_under(&self, pointer: Point<Pixels>) -> Option<u32> {
        let track = self.track.get()?;
        (track.left()..track.right())
            .contains(&pointer.x)
            .then(|| self.axis.day_at(pointer.x - track.left()))
    }

    /// Follows the rows, which hold every task that is drawn.
    pub fn follow(&mut self, rows: &[Row]) {
        let rows = rows.iter().enumerate();
        self.places = rows
            .filter_map(|(ix, row)| match row {
                Row::Task(id) => Some((*id, ix)),
                Row::Heading { .. } => None,
            })
            .collect();
    }
}

impl TasksView {
    pub fn zoom(&self) -> Zoom {
        self.timeline.zoom
    }

    pub(crate) fn timeline_shown(&self) -> Vec<TaskId> {
        let rows = self.rows.iter().filter_map(|row| match row {
            Row::Task(id) => Some(*id),
            Row::Heading { .. } => None,
        });
        let undated = self.month.agenda.tasks(Slot::Undated);
        rows.chain(undated.iter().copied()).collect()
    }

    pub(crate) fn reveal_bar(&mut self, id: TaskId) {
        let Some(ix) = self.timeline.places.get(&id) else {
            self.month.reveal(id);
            return;
        };
        self.timeline
            .scroll
            .scroll_to_item(*ix, ScrollStrategy::Nearest);
        self.timeline.to_reveal = Some(id);
    }

    /// Turns to the days of a task, once the page is as wide as it is.
    fn finish_reveal_bar(&mut self, window: &Window, cx: &mut Context<Self>) {
        let id = self.timeline.to_reveal.take();
        let task = id.and_then(|id| self.workspace.read(cx).task(id));
        if let Some(days) = task.and_then(Task::days) {
            let margin = rems(MARGIN).to_pixels(window.rem_size());
            self.timeline.axis = self.timeline.axis.showing(&days, margin);
        }
        cx.notify();
    }

    /// Takes over the size that the page was drawn with.
    fn fit_axis(&mut self, width: Pixels, window: &Window, cx: &mut Context<Self>) {
        let day = rems(self.timeline.zoom.day()).to_pixels(window.rem_size());
        let axis = match self.timeline.left.take() {
            Some(left) => Axis::starting(left.start, day),
            None => self.timeline.axis,
        };
        self.timeline.axis = axis.sized(day, width);
        cx.notify();
    }

    /// Looks closer or wider. The selected task stays where it is, or else
    /// today, or the middle of the page.
    pub fn set_zoom(&mut self, zoom: Zoom, window: &Window, cx: &mut Context<Self>) {
        if self.timeline.zoom == zoom {
            return;
        }
        let axis = self.timeline.axis;
        let data = self.workspace.read(cx);
        let selected = self.selected.and_then(|id| data.task(id)?.due);
        let seen = axis.days();
        let day = selected
            .map(inupm_domain::Due::day)
            .into_iter()
            .chain([data.now().day()])
            .find(|day| seen.contains(day))
            .unwrap_or_else(|| axis.day_at(axis.width / 2.));
        let width = rems(zoom.day()).to_pixels(window.rem_size());
        self.timeline.zoom = zoom;
        self.timeline.axis = axis.sized(width, axis.width).with_day_at(day, axis.x(day));
        cx.notify();
    }

    pub(crate) fn zoom_by_key(&mut self, closer: bool, window: &Window, cx: &mut Context<Self>) {
        if self.layout() != Layout::Timeline {
            cx.propagate();
        } else if let Some(zoom) = self.timeline.zoom.next(closer) {
            self.set_zoom(zoom, window, cx);
        }
    }

    /// Goes on by a few days, or by a page.
    pub(crate) fn turn_days(&mut self, by_page: bool, forward: bool, cx: &mut Context<Self>) {
        let (step, page) = self.timeline.zoom.steps();
        let days = if by_page { page } else { step };
        self.timeline.axis = self.timeline.axis.turned(days, forward);
        cx.notify();
    }

    fn show_today(&mut self, cx: &mut Context<Self>) {
        let today = self.workspace.read(cx).now().day();
        let (axis, zoom) = (self.timeline.axis, self.timeline.zoom);
        self.timeline.axis = Axis::around(today, zoom).sized(axis.day, axis.width);
        cx.notify();
    }

    // Changing dates

    /// Moves the selected task by some days. One without a due date stays
    /// without.
    pub(crate) fn move_bar(&mut self, days: i32, cx: &mut Context<Self>) {
        self.change_dates(|dates| dates.shifted(days), cx);
    }

    /// Moves one end of the selected task by a day.
    pub(crate) fn stretch_bar(&mut self, end: End, forward: bool, cx: &mut Context<Self>) {
        if self.layout() == Layout::Timeline {
            let days = if forward { 1 } else { -1 };
            self.change_dates(|dates| dates.stretched(end, days), cx);
        } else {
            cx.propagate();
        }
    }

    fn change_dates(&mut self, change: impl FnOnce(Dates) -> Dates, cx: &mut Context<Self>) {
        let Some(id) = self.selected.filter(|_| self.is_selection_shown()) else {
            return;
        };
        self.update_task(cx, |data| {
            let dates = data.task(id).map(Task::dates);
            dates.is_some_and(|dates| data.set_task_dates(id, change(dates)))
        });
        self.arrange(cx);
        self.select(id, cx);
    }

    /// Shows what dragging a bar, or one end of it, would do.
    fn pull(
        &mut self,
        id: TaskId,
        end: Option<End>,
        pointer: Point<Pixels>,
        is_inside: bool,
        cx: &mut Context<Self>,
    ) {
        self.dragging = Some(id);
        let day = self.timeline.day_under(pointer).filter(|_| is_inside);
        let task = self.workspace.read(cx).task(id);
        let next = day.zip(task).map(|(day, task)| {
            let dates = task.dates();
            let days = day.cast_signed() - self.timeline.grabbed.cast_signed();
            let to = match end {
                Some(end) => dates.stretched(end, days),
                None if dates.due.is_some() => dates.shifted(days),
                // Out of the row of tasks without a date.
                None => dates.moved_to(day),
            };
            Pull { task: id, to }
        });
        if day.is_some()
            && let Some(track) = self.timeline.track.get()
        {
            let step = if pointer.x < track.left() + EDGE {
                -SCROLL_STEP
            } else if pointer.x > track.right() - EDGE {
                SCROLL_STEP
            } else {
                px(0.)
            };
            self.timeline.axis = self.timeline.axis.panned(step);
        }
        self.timeline.pull = next;
        cx.notify();
    }

    fn finish_pull(&mut self, id: TaskId, cx: &mut Context<Self>) {
        self.dragging = None;
        let pull = self.timeline.pull.take();
        if let Some(pull) = pull.filter(|pull| pull.task == id) {
            self.selected = Some(id);
            self.change_dates(|_| pull.to, cx);
        }
        cx.notify();
    }
}
