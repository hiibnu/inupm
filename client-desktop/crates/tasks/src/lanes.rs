//! How the tasks of one week share its rows: tasks that take several days as
//! bars, each in one lane, and the others in the lanes left on their day.

use inupm_domain::TaskId;

use crate::agenda::{Agenda, Slot};

/// A task that takes more than one day, as far as one week shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub task: TaskId,
    /// Days of the week, from Monday.
    pub from: usize,
    pub to: usize,
    /// Whether these are the real ends, or the task goes on in another week.
    pub starts: bool,
    pub ends: bool,
    pub lane: usize,
}

impl Bar {
    fn covers(&self, weekday: usize) -> bool {
        (self.from..=self.to).contains(&weekday)
    }

    fn meets(&self, other: &Self) -> bool {
        self.from <= other.to && other.from <= self.to
    }
}

/// One day of a week.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DayPlan {
    /// The tasks of this day alone, with their lanes from the top.
    pub chips: Vec<(usize, TaskId)>,
    /// How many tasks of the day are not drawn.
    pub hidden: usize,
    /// How many lanes the bars take from the top, with those between them.
    pub under_bars: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeekPlan {
    pub bars: Vec<Bar>,
    pub days: [DayPlan; 7],
}

/// Fits a week into `room` lanes. A day with more takes one lane for the note
/// about the rest. A bar is drawn on all its days of the week or on none, and
/// the selected task is always drawn.
pub fn plan(
    agenda: &Agenda,
    days: [Option<u32>; 7],
    room: usize,
    selected: Option<TaskId>,
) -> WeekPlan {
    let mut week = Week {
        bars: bars(agenda, days),
        singles: days.map(|day| day.map_or_default(|day| agenda.singles(Slot::Day(day)))),
        kept: None,
        room: room.max(1),
    };
    let selected_bar = selected.and_then(|id| week.bars.iter().position(|it| it.0.task == id));
    week.hide_what_overflows();
    if let Some(ix) = selected_bar.filter(|ix| !week.bars[*ix].1) {
        week.keep(ix);
    }
    if let Some((weekday, id)) = selected.and_then(|id| week.day_of(id)) {
        // The bars above it may fill the whole day.
        while !week.fill(weekday, Some(id)).0.iter().any(|it| it.1 == id) {
            let last = week
                .bars
                .iter_mut()
                .filter(|it| it.1 && it.0.covers(weekday));
            let Some(last) = last.max_by_key(|it| it.0.lane) else {
                break;
            };
            last.1 = false;
            week.hide_what_overflows();
        }
    }
    let days = std::array::from_fn(|weekday| {
        let (chips, hidden) = week.fill(weekday, selected);
        DayPlan {
            chips,
            hidden,
            under_bars: week.under_bars(weekday),
        }
    });
    let bars = week.bars.into_iter().filter(|it| it.1).map(|it| it.0);
    WeekPlan {
        bars: bars.collect(),
        days,
    }
}

/// The bars of a week in the lowest lanes that are free.
fn bars(agenda: &Agenda, days: [Option<u32>; 7]) -> Vec<(Bar, bool)> {
    let mut spans: Vec<_> = agenda
        .spans()
        .filter_map(|(task, span)| {
            let is_in = |day: &Option<u32>| day.is_some_and(|day| span.contains(&day));
            let from = days.iter().position(is_in)?;
            let to = days.iter().rposition(is_in)?;
            let starts = days[from] == Some(*span.start());
            let ends = days[to] == Some(*span.end());
            Some((
                *span.start(),
                to,
                task,
                Bar {
                    task,
                    from,
                    to,
                    starts,
                    ends,
                    lane: 0,
                },
            ))
        })
        .collect();
    // The longer of two that start together comes first.
    spans.sort_by_key(|(start, to, ..)| (*start, 6 - to));
    let mut bars: Vec<(Bar, bool)> = Vec::with_capacity(spans.len());
    for (.., mut bar) in spans {
        while bars
            .iter()
            .any(|(it, _)| it.lane == bar.lane && it.meets(&bar))
        {
            bar.lane += 1;
        }
        bars.push((bar, true));
    }
    bars
}

/// A week while its tasks are placed.
struct Week {
    /// With whether each is drawn.
    bars: Vec<(Bar, bool)>,
    singles: [Vec<TaskId>; 7],
    /// The bar that is drawn whatever happens.
    kept: Option<usize>,
    room: usize,
}

impl Week {
    fn day_of(&self, id: TaskId) -> Option<(usize, TaskId)> {
        let weekday = self.singles.iter().position(|ids| ids.contains(&id))?;
        Some((weekday, id))
    }

    fn under_bars(&self, weekday: usize) -> usize {
        let drawn = self.bars.iter().filter(|it| it.1 && it.0.covers(weekday));
        drawn.map(|it| it.0.lane + 1).max().unwrap_or(0)
    }

    fn total(&self, weekday: usize) -> usize {
        let bars = self.bars.iter().filter(|it| it.0.covers(weekday));
        bars.count() + self.singles[weekday].len()
    }

    /// How many lanes a day has for tasks.
    fn lanes(&self, weekday: usize) -> usize {
        let is_left_out = self.bars.iter().any(|it| !it.1 && it.0.covers(weekday));
        if is_left_out || self.total(weekday) > self.room {
            (self.room - 1).max(1)
        } else {
            self.room
        }
    }

    /// Leaving a bar out can leave no room for the note on its other days, so
    /// this goes on until nothing changes.
    fn hide_what_overflows(&mut self) {
        while let Some(ix) = self
            .bars
            .iter()
            .enumerate()
            .position(|(ix, (bar, is_drawn))| {
                let lanes = || (bar.from..=bar.to).map(|weekday| self.lanes(weekday)).min();
                *is_drawn && self.kept != Some(ix) && lanes().is_some_and(|lanes| bar.lane >= lanes)
            })
        {
            self.bars[ix].1 = false;
        }
    }

    /// Draws a bar in the last lane there is, in place of whatever is there.
    fn keep(&mut self, ix: usize) {
        let bar = &mut self.bars[ix].0;
        bar.lane = self.room.saturating_sub(2);
        let bar = *bar;
        for (other, is_drawn) in &mut self.bars {
            if other.lane == bar.lane && other.meets(&bar) {
                *is_drawn = false;
            }
        }
        self.bars[ix].1 = true;
        self.kept = Some(ix);
        self.hide_what_overflows();
    }

    /// Puts the tasks of one day into the lanes that its bars leave.
    fn fill(&self, weekday: usize, selected: Option<TaskId>) -> (Vec<(usize, TaskId)>, usize) {
        let is_free = |lane: &usize| {
            let mut drawn = self.bars.iter().filter(|it| it.1);
            !drawn.any(|(bar, _)| bar.lane == *lane && bar.covers(weekday))
        };
        let singles = &self.singles[weekday];
        let free = (0..self.lanes(weekday)).filter(is_free);
        let mut chips: Vec<_> = free.zip(singles.iter().copied()).collect();
        let left_out = &singles[chips.len()..];
        if let Some(id) = selected.filter(|id| left_out.contains(id))
            && let Some(last) = chips.last_mut()
        {
            last.1 = id;
        }
        let bars = self.bars.iter().filter(|it| !it.1 && it.0.covers(weekday));
        let hidden = left_out.len() + bars.count();
        (chips, hidden)
    }
}

#[cfg(test)]
mod tests {
    use inupm_domain::{Dates, Due, Moment, Task, TaskId, Workspace, mock};

    use super::{WeekPlan, plan};
    use crate::agenda::Agenda;

    /// Monday to Sunday.
    const WEEK: [Option<u32>; 7] = [
        Some(95),
        Some(96),
        Some(97),
        Some(98),
        Some(99),
        Some(100),
        Some(101),
    ];

    /// Real tasks with the given first and last days, and nothing else.
    fn agenda(days: &[(u32, u32)]) -> (Agenda, Vec<TaskId>) {
        let mut data: Workspace = mock::workspace();
        let ids: Vec<_> = data
            .tasks()
            .filter(|task| task.status != inupm_domain::TaskStatus::Done)
            .map(|task| task.id)
            .take(days.len())
            .collect();
        for (id, (start, due)) in ids.iter().zip(days) {
            data.set_task_dates(
                *id,
                Dates {
                    start: (start != due).then(|| Moment::new(*start, 0, 0)),
                    due: Some(Due::on(*due)),
                },
            );
        }
        let tasks: Vec<&Task> = ids.iter().filter_map(|id| data.task(*id)).collect();
        (Agenda::new(&tasks), ids)
    }

    fn lanes(week: &WeekPlan) -> Vec<(TaskId, usize)> {
        week.bars.iter().map(|bar| (bar.task, bar.lane)).collect()
    }

    #[test]
    fn a_bar_keeps_its_lane_and_shows_where_it_goes_on() {
        let (agenda, ids) = agenda(&[(90, 96), (96, 98), (97, 110)]);
        let week = plan(&agenda, WEEK, 5, None);
        // The third takes the lane that the first left free.
        assert_eq!(lanes(&week), [(ids[0], 0), (ids[1], 1), (ids[2], 0)]);
        let ends: Vec<_> = week.bars.iter().map(|bar| (bar.starts, bar.ends)).collect();
        assert_eq!(ends, [(false, true), (true, true), (true, false)]);
        assert_eq!((week.bars[2].from, week.bars[2].to), (2, 6));
        assert!(week.days.iter().all(|day| day.hidden == 0));
    }

    #[test]
    fn single_days_fill_the_lanes_that_bars_leave() {
        let (agenda, ids) = agenda(&[(95, 96), (96, 97), (97, 97), (97, 97)]);
        let week = plan(&agenda, WEEK, 5, None);
        assert_eq!(lanes(&week), [(ids[0], 0), (ids[1], 1)]);
        assert_eq!(week.days[2].chips, [(0, ids[2]), (2, ids[3])]);
        assert_eq!(week.days[2].under_bars, 2);
    }

    #[test]
    fn a_full_day_counts_what_it_leaves_out() {
        let (agenda, ids) = agenda(&[(95, 97), (95, 98), (96, 99), (96, 96), (99, 99)]);
        let week = plan(&agenda, WEEK, 3, None);
        // Tuesday has four. The third bar goes, on all its days.
        assert_eq!(lanes(&week), [(ids[1], 0), (ids[0], 1)]);
        let hidden: Vec<_> = week.days.iter().map(|day| day.hidden).collect();
        assert_eq!(hidden, [0, 2, 1, 1, 1, 0, 0]);
        assert_eq!(week.days[4].chips, [(0, ids[4])]);
    }

    #[test]
    fn the_selected_task_is_always_drawn() {
        let (agenda, ids) = agenda(&[(95, 97), (95, 98), (96, 99), (96, 96), (99, 99)]);
        for room in 1..=4 {
            for id in &ids {
                let week = plan(&agenda, WEEK, room, Some(*id));
                let is_bar = week.bars.iter().any(|bar| bar.task == *id);
                let mut chips = week.days.iter().flat_map(|day| &day.chips);
                assert!(
                    is_bar || chips.any(|chip| chip.1 == *id),
                    "{id:?} in {room}"
                );
            }
        }
    }

    #[test]
    fn nothing_overlaps_and_nothing_is_lost() {
        let days = [
            (95, 101),
            (96, 97),
            (97, 99),
            (97, 97),
            (97, 97),
            (98, 100),
            (99, 99),
        ];
        let (agenda, ids) = agenda(&days);
        for room in 1..=8 {
            for selected in ids.iter().copied().map(Some).chain([None]) {
                let week = plan(&agenda, WEEK, room, selected);
                for (weekday, day) in week.days.iter().enumerate() {
                    let bars = week.bars.iter().filter(|bar| bar.covers(weekday));
                    let mut taken: Vec<_> = bars.map(|bar| bar.lane).collect();
                    taken.extend(day.chips.iter().map(|chip| chip.0));
                    let drawn = taken.len();
                    taken.sort_unstable();
                    taken.dedup();
                    assert_eq!(taken.len(), drawn);
                    let date = 95 + u32::try_from(weekday).expect("a weekday");
                    assert_eq!(drawn + day.hidden, agenda.on(date));
                }
            }
        }
    }
}
