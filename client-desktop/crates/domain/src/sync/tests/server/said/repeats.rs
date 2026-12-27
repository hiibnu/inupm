//! How the server of the tests makes the next task of one that repeats.

use inupm_protocol::{
    Day, Due, Handoff, Happened, NewDetails, NewStep, Repeat, StageMark, StepId, TaskDetails,
};

use super::{super::work::goes, *};

impl Data {
    /// Looks at what a change of a task brings along.
    pub(in super::super) fn follow(&mut self, by: MemberId, old: &Task) {
        if !self.said.is_on {
            return;
        }
        let new = self.tasks[&old.id].it.clone();
        if old.title != new.title {
            let (from, to) = (old.title.clone(), new.title.clone());
            self.write_down(by, new.id, Happened::Title { from, to });
        }
        if old.owner != new.owner {
            let (from, to, at) = (old.owner, new.owner, real_time());
            self.said.handoffs.insert(new.id, Handoff { from, to, at });
            self.write_down(by, new.id, Happened::Owner { from, to });
        }
        if old.stage == new.stage {
            return;
        }
        let mark = |id| StageMark {
            id,
            kind: self.work.kind(id),
            name: None,
        };
        let (from, to) = (mark(old.stage), mark(new.stage));
        self.write_down(
            by,
            new.id,
            Happened::Stage {
                from: from.clone(),
                to: to.clone(),
            },
        );
        match (from.kind, to.kind) {
            (StageKind::Done, StageKind::Done) => {}
            (_, StageKind::Done) => {
                self.said.finished.insert(new.id, real_time());
                if let Some(repeat) = self.said.repeats.remove(&new.id) {
                    self.make_next(by, &new, repeat);
                }
                self.touch(new.id);
            }
            (StageKind::Done, _) => {
                self.said.finished.remove(&new.id);
                self.take_next_back(new.id);
                self.touch(new.id);
            }
            _ => {}
        }
    }

    // Tasks that come back

    /// Every rhythm is "tomorrow" here: the application never counts the days.
    fn make_next(&mut self, by: MemberId, old: &Task, repeat: Repeat) {
        let mut made = Vec::new();
        let first = self.near_stage(old.project, StageKind::NotStarted);
        let mut next = None;
        let whole = self.work.wholes.get(&old.id).copied();
        let whole = whole.filter(|it| self.is_there(*it));
        for id in [vec![old.id], self.living_parts(old.id)].concat() {
            let task = self.tasks[&id].it.clone();
            let new = mint(self.tasks.len());
            let new = TaskId::new(new).expect("small");
            let tomorrow = |it: Due| Due {
                day: Day::new(it.day.get() + 1).expect("early"),
                ..it
            };
            let mut dates = task.dates;
            dates.due = dates.due.map(tomorrow);
            let mut details = self.details(by, &task);
            let steps = std::mem::take(&mut details.steps).into_iter();
            let count = self.work.steps.len();
            let steps = (count..).zip(steps).map(|(ix, step)| NewStep {
                id: StepId::new(mint(ix)).expect("small"),
                text: step.text,
                owner: step.owner,
                due: step.due.map(tomorrow),
            });
            let living = |it: &wire::TagId| self.work.meant(*it).is_some();
            let details = NewDetails {
                whole: next.or(whole),
                steps: steps.collect(),
                tags: details.tags.into_iter().filter(living).collect(),
                values: details.values,
                files: details.files.iter().map(|it| it.file.id).collect(),
                repeat: next.is_none().then_some(repeat),
                ..NewDetails::default()
            };
            let new = NewTask {
                id: new,
                project: task.project,
                title: task.title,
                description: task.description,
                stage: first,
                priority: task.priority,
                owner: task.owner,
                dates,
                after: Some(next.unwrap_or(old.id)),
                details,
            };
            if self.create(by, &new).is_err() {
                // Only a full list of tags or parts could say no.
                return;
            }
            next.get_or_insert(new.id);
            made.push(new.id);
        }
        let made = made.into_iter().map(|id| {
            let task = self.tasks[&id].it.clone();
            let details = self.details(by, &task);
            (task, details)
        });
        self.said.follows.push(Follow {
            finished: old.id,
            next: next.expect("the first one"),
            made: made.collect(),
            repeat,
            is_over: false,
        });
    }

    fn take_next_back(&mut self, id: TaskId) {
        let mut follows = self.said.follows.iter();
        let Some(ix) = follows.position(|it| it.finished == id && !it.is_over) else {
            return;
        };
        let follow = self.said.follows[ix].clone();
        let is_fresh = |(task, details): &(Task, TaskDetails)| {
            let now = self.tasks[&task.id].it.clone();
            let is_talked_about = self.messages.values().any(|it| {
                let link = it.it.task.as_ref();
                !it.is_deleted && link.is_some_and(|it| it.task == task.id)
            });
            !is_talked_about
                && self.details(task.created_by, &now) == *details
                && Task {
                    rank: task.rank,
                    ..now
                } == *task
        };
        let made = follow.made.iter();
        let mut there = made.filter(|it| self.is_there(it.0.id));
        if there.all(is_fresh) {
            for (task, _) in &follow.made {
                self.put_away(task.id);
            }
            self.said.follows[ix].is_over = true;
            self.said.repeats.insert(id, follow.repeat);
        }
    }

    fn put_away(&mut self, id: TaskId) {
        let kept = self.tasks.get_mut(&id).expect("it");
        if !kept.is_deleted {
            kept.is_deleted = true;
            let id = kept.it.project;
            let task = kept.it.id;
            let scope = Some(Scope::Project { id });
            self.note(RecordKey::Task { id: task }, scope, None);
        }
    }

    /// The series goes on in one place.
    pub(in super::super) fn is_back(&mut self, id: TaskId) {
        let mut follows = self.said.follows.iter();
        let Some(ix) = follows.position(|it| it.next == id && it.is_over) else {
            return;
        };
        let finished = self.said.follows[ix].finished;
        let mut follows = self.said.follows.iter();
        if follows.any(|it| it.finished == finished && !it.is_over) {
            self.said.repeats.remove(&id);
        } else if self.said.repeats.remove(&finished).is_some() {
            self.said.follows[ix].is_over = false;
        }
        self.touch(id);
        self.touch(finished);
    }

    pub(in super::super) fn set_repeat(
        &mut self,
        by: MemberId,
        id: TaskId,
        to: Option<Repeat>,
        only_if: Option<&TaskField>,
    ) -> Outcomes {
        let task = self.living_task(by, id)?;
        let is_done = self.work.kind(task.stage) == StageKind::Done;
        if to.is_some_and(|it| !it.is_possible()) {
            return Err(Invalid);
        }
        if is_done && to.is_some() {
            return Err(Unavailable);
        }
        let now = self.said.repeats.get(&id).copied();
        let only_if = match only_if {
            Some(TaskField::Repeat { value }) => Some(value),
            _ => None,
        };
        if goes(&now, &to, only_if) {
            match to {
                Some(to) => _ = self.said.repeats.insert(id, to),
                None => _ = self.said.repeats.remove(&id),
            }
            self.touch(id);
        }
        Ok(())
    }
}
