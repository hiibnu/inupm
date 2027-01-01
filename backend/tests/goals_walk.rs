//! That every application ends with the goals that the server has, whatever
//! people do at the same time, while connections end and one of them is now a
//! guest and now is not.
#![cfg(debug_assertions)]

mod common;

use std::collections::BTreeMap;

use common::{goals::*, inbox::*, work::*, *};
use inupm_protocol::{
    Access, CheckInId, Command, Goal, GoalChange, GoalId, KeyResult, MemberId, Outcome, ProjectId,
    Quarter, Scope, TaskId,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// One application of a person.
struct Device<'a> {
    person: &'a Person,
    dice: Dice,
    people: [MemberId; 3],
    /// Whose role changes, if this one changes it.
    changes: Option<MemberId>,
    /// Two that are shared, and the private one.
    projects: [ProjectId; 3],
    goals: Vec<GoalId>,
    check_ins: Vec<CheckInId>,
    tasks: Vec<TaskId>,
    gone: Vec<(GoalId, KeyResult)>,
}

impl Device<'_> {
    fn is_even(&mut self) -> bool {
        self.dice.roll(2) == 0
    }

    fn result(&mut self) -> KeyResult {
        let title = format!("Hasil {}", self.dice.roll(9));
        if self.is_even() {
            counted(&title)
        } else {
            shared(&title)
        }
    }

    fn goal(&mut self, copy: &Copy) -> Option<Goal> {
        let all: Vec<_> = copy.goals().collect();
        self.dice.pick(&all).cloned()
    }

    fn create(&mut self) -> Command {
        let results: Vec<_> = (0..=self.dice.roll(5)).map(|_| self.result()).collect();
        let mut new = plan_goal(self.people[self.dice.roll(3)], &results);
        new.projects = self.projects[..self.dice.roll(3)].to_vec();
        creates_goal(&new)
    }

    fn change(&mut self, copy: &Copy) -> Option<Command> {
        let goal = self.goal(copy)?;
        let mut to = GoalChange::default();
        for _ in 0..=self.dice.roll(2) {
            match self.dice.roll(8) {
                0 => to.title = Some(format!("Sasaran {}", self.dice.roll(4))),
                1 => to.owner = Some(self.people[self.dice.roll(3)]),
                2 => {
                    let year = 2026 + u16::from(self.is_even());
                    to.quarter = Some(Quarter { year, number: 2 });
                }
                3 => to.results = vec![self.result()],
                4 => {
                    let mut result = goal.results[self.dice.roll(goal.results.len())].clone();
                    result.title = format!("Lain {}", self.dice.roll(9));
                    to.results = vec![result];
                }
                5 => {
                    let result = &goal.results[self.dice.roll(goal.results.len())];
                    to.without_results = vec![result.id];
                    self.gone.push((goal.id, result.clone()));
                }
                6 => to.projects = vec![self.projects[self.dice.roll(2)]],
                _ => to.without_projects = vec![self.projects[self.dice.roll(2)]],
            }
        }
        if self.dice.roll(4) == 0 {
            // It comes back, if nobody brought it back before.
            let (goal, result) = self.gone.pop()?;
            return Some(writes_results(goal, &[result]));
        }
        Some(changes_goal(goal.id, to))
    }

    fn say(&mut self, copy: &Copy) -> Option<Command> {
        let goal = self.goal(copy)?;
        let mine = copy.check_ins(goal.id).into_iter();
        let mine: Vec<_> = mine.filter(|it| it.by == copy.me).map(|it| it.id).collect();
        Some(match self.dice.roll(6) {
            0 => {
                let check_in = self.dice.pick(&mine)?;
                self.check_ins.push(check_in);
                unsays(check_in)
            }
            1 => says_again(self.check_ins.pop()?),
            _ => {
                let all = goal.results.iter();
                let values: Vec<_> = all.map(|it| (it.id, 1_000)).collect();
                let count = self.dice.roll(values.len() + 1);
                checks_in(check_in_id(), goal.id, &values[..count])
            }
        })
    }

    fn manage(&mut self, copy: &Copy) -> Option<Command> {
        let roll = self.dice.roll(5);
        Some(match (roll, self.changes) {
            (0, _) => {
                let goal = self.goal(copy)?.id;
                self.goals.push(goal);
                deletes_goal(goal)
            }
            (1, _) => restores_goal(self.goals.pop()?),
            (2 | 3, Some(member)) => {
                let now = copy.access(member)?;
                let to = if now == Access::Guest {
                    Access::Member
                } else {
                    Access::Guest
                };
                gives(member, to)
            }
            _ => self.create(),
        })
    }

    fn work(&mut self, copy: &Copy) -> Option<Command> {
        let tasks: Vec<_> = copy.tasks().iter().map(|it| it.id).collect();
        let goal = self.goal(copy);
        Some(match self.dice.roll(8) {
            0 | 1 => {
                let project = self.projects[self.dice.roll(2)];
                let owner = self.people[self.dice.roll(3)];
                Command::CreateTask(new_task(project, "Tugas", owner))
            }
            2 => {
                let task = self.dice.pick(&tasks)?;
                self.tasks.push(task);
                Command::DeleteTask { task }
            }
            3 => Command::RestoreTask {
                task: self.tasks.pop()?,
            },
            4 => {
                let task = self.dice.pick(&tasks)?;
                let from = copy.task(task)?.project;
                moves(task, from, self.projects[self.dice.roll(3)])
            }
            5 => {
                let goal = goal?;
                links_task(goal.id, self.dice.pick(&goal.tasks)?, false)
            }
            _ => links_task(goal?.id, self.dice.pick(&tasks)?, true),
        })
    }

    fn inbox(&mut self, copy: &Copy) -> Option<Command> {
        let all: Vec<_> = copy.items().map(|it| (it.id, it.source)).collect();
        let (id, source) = self.dice.pick(&all)?;
        let up_to = copy.cursor;
        Some(match self.dice.roll(4) {
            0 | 1 => reads(subject(source), up_to),
            2 => clears(&[id], self.is_even(), up_to),
            _ => puts_off(&[id], Some(own::ahead(own::DAY)), up_to),
        })
    }

    fn anything(&mut self, copy: &Copy) -> Command {
        loop {
            let command = match self.dice.roll(12) {
                0..=2 => self.change(copy),
                3..=5 => self.say(copy),
                6 | 7 => self.manage(copy),
                8..=10 => self.work(copy),
                _ => self.inbox(copy),
            };
            if let Some(command) = command {
                return command;
            }
        }
    }
}

struct Ended {
    copy: Copy,
    accepted: BTreeMap<String, usize>,
}

fn name_of(command: &Command) -> String {
    let command = serde_json::to_value(command).unwrap();
    command["command"].as_str().unwrap().to_owned()
}

async fn walk(mut device: Device<'_>) -> Ended {
    let person = device.person;
    let mut copy = person.copy().await;
    let mut accepted = BTreeMap::new();
    for _ in 0..5 {
        let mut live = person.follow(&copy).await;
        for turn in 0..20 {
            if device.dice.roll(8) == 0 {
                let filter = LISTS[device.dice.roll(4)];
                copy.load_list(&mut live, filter).await;
            }
            // Now and then several at once, which can undo each other.
            let count = 1 + device.dice.roll(6) / 4;
            let commands: Vec<_> = (0..count).map(|_| device.anything(&copy)).collect();
            let names: Vec<_> = commands.iter().map(name_of).collect();
            let answer = person.send(&batch(commands)).await;
            if answer.outcome == Outcome::Accepted {
                for name in names {
                    *accepted.entry(name).or_default() += 1;
                }
            }
            // The cable is cut before the last delivery arrives.
            if turn < 19 && device.dice.roll(3) == 0 {
                copy.follow_to(&mut live, answer.seq).await;
            }
        }
    }
    Ended { copy, accepted }
}

async fn everyone_ends_the_same(pool: PgPool, seed: u64) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    // A guest still sees this one.
    world.link(umum, kantor).await;
    let people = [rani.id, dewi.id, budi.id];
    for owner in people {
        let results = [counted("Satu"), shared("Dua")];
        let goal = rani.begin_goal(owner, &results).await;
        dewi.check_in(goal, &[(results[0].id, 500)]).await;
    }
    // Asleep from the beginning to the end.
    let mut copies = Vec::new();
    for person in [rani, dewi, budi] {
        copies.push((person, person.inbox().await.0));
    }
    let mut devices = Vec::new();
    for (nth, person) in [rani, dewi, budi, dewi].into_iter().enumerate() {
        let own = person.project("Pribadi").await;
        devices.push(walk(Device {
            person,
            dice: Dice(seed + u64::try_from(nth).unwrap()),
            people,
            changes: (nth == 0).then_some(budi.id),
            projects: [gudang, kantor, own],
            goals: Vec::new(),
            check_ins: Vec::new(),
            tasks: Vec::new(),
            gone: Vec::new(),
        }));
    }
    let [a, b, c, d] = devices.try_into().ok().unwrap();
    let ends = tokio::join!(a, b, c, d);
    let mut done = BTreeMap::<String, usize>::new();
    for (person, end) in [
        (rani, ends.0),
        (dewi, ends.1),
        (budi, ends.2),
        (dewi, ends.3),
    ] {
        copies.push((person, end.copy));
        for (name, count) in end.accepted {
            *done.entry(name).or_default() += count;
        }
    }
    // Everyone compares once in the role they ended with, and once in the other.
    for _ in 0..2 {
        let last = rani.say_seq(umum).await;
        for (person, copy) in &mut copies {
            let mut live = person.follow(copy).await;
            copy.follow_to(&mut live, last).await;
            copy.must_match(person).await;
            let is_guest = copy.access(person.id) == Some(Access::Guest);
            assert!(!(is_guest && copy.has(Scope::Goals)));
            assert!(is_guest || copy.goals().count() > 0);
            for goal in copy.goals() {
                assert!((1..=5).contains(&goal.results.len()));
            }
            for item in copy.items() {
                if let inupm_protocol::InboxSource::CheckIn { goal, check_in } = item.source {
                    let said = copy.check_in(check_in).expect("none without it");
                    assert_eq!((said.goal, said.by), (goal, item.from));
                    assert_ne!(said.by, person.id);
                }
            }
        }
        let now = copies[0].1.access(budi.id);
        let to = if now == Some(Access::Guest) {
            Access::Member
        } else {
            Access::Guest
        };
        rani.act(gives(budi.id, to)).await;
    }
    for name in [
        "create_goal",
        "change_goal",
        "link_goal_task",
        "delete_goal",
        "check_in_goal",
        "delete_check_in",
        "set_access",
        "read_inbox",
    ] {
        assert!(done.contains_key(name), "{name}: {done:?}");
    }
    println!("{done:?}");
    world.counts_every_byte().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_application_ends_with_the_same_goals(pool: PgPool) {
    // A new one each time, so that running it again says something new.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let seed = std::env::var("SEED").map_or(seed, |it| it.parse().unwrap());
    println!("seed {seed}");
    Box::pin(everyone_ends_the_same(pool, seed)).await;
}
