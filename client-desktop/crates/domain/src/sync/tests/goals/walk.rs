//! Three people work on the same few goals, lose the connection, lose their
//! applications, and become guests, in any order that a die comes up with.

use super::{
    super::{
        client::Request,
        walk::{Dice, keep_little},
    },
    *,
};
use crate::{DeletedTask, TaskId};
use wire::Epoch;

struct Walk {
    dice: Dice,
    words: u32,
}

/// What a person can still take back.
#[derive(Default)]
struct Notices {
    changes: Vec<SetupChange>,
    tasks: Vec<DeletedTask>,
}

const PEOPLE: [u64; 3] = [RANI, DEWI, BUDI];

impl Walk {
    fn word(&mut self) -> String {
        self.words += 1;
        format!("kata{}", self.words)
    }

    fn task(&mut self, data: &Workspace) -> Option<TaskId> {
        let there = data.task_order.iter().copied();
        let there: Vec<_> = there.filter(|id| data.task(*id).is_some()).collect();
        self.dice.pick(&there)
    }

    fn act(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let ids: Vec<_> = data.living_goals().map(|it| it.id).collect();
        let Some(id) = self.dice.pick(&ids).filter(|_| self.dice.roll(9) > 0) else {
            let mut new = plan(&self.word());
            new.owner = MemberId(self.dice.pick(&PEOPLE).expect("one"));
            new.tasks.extend(self.task(data));
            notices
                .changes
                .extend(data.save_goal(None, new).ok().and_then(|it| it.1));
            return;
        };
        let change = match self.dice.roll(20) {
            0..=5 => {
                let mut plan = data.goal(id).expect("picked").plan.clone();
                for _ in 0..=self.dice.roll(2) {
                    self.edit(&mut plan);
                }
                data.save_goal(Some(id), plan).ok().and_then(|it| it.1)
            }
            6 | 7 => self.task(data).and_then(|task| {
                let is_linked = data.goal(id).expect("it").plan.tasks.contains(&task);
                data.link_goal_task(id, task, !is_linked)
            }),
            8..=10 => {
                let results = &data.goal(id).expect("it").plan.results;
                let values = results.iter().filter(|_| self.dice.roll(2) == 0);
                let values: Vec<_> = values.map(|it| it.id).collect();
                let values = values.into_iter().map(|it| {
                    let value = i64::try_from(self.dice.roll(9)).expect("small");
                    (it, Amount::whole(value))
                });
                let values: Vec<_> = values.collect();
                let status = self.dice.pick(&GoalStatus::ALL).expect("one");
                data.check_in(id, status, &self.word(), &values)
            }
            11 | 12 => {
                let said: Vec<_> = data.goal(id).expect("it").check_ins().collect();
                let said: Vec<_> = said.iter().map(|it| it.id).collect();
                let news = self.dice.pick(&said);
                news.and_then(|it| data.delete_check_in(id, it))
            }
            13 => data.delete_goal(id),
            14 => {
                let project = self.dice.pick(&[STORE, STORE, OWN]).expect("one");
                data.create_task(&draft(&self.word(), project));
                None
            }
            15 => {
                let task = self.task(data);
                notices
                    .tasks
                    .extend(task.and_then(|it| data.delete_task(it)));
                None
            }
            16 => {
                if let Some(deleted) = notices.tasks.pop() {
                    data.restore_task(&deleted);
                }
                None
            }
            _ => {
                if !notices.changes.is_empty() {
                    let ix = self.dice.roll(notices.changes.len());
                    data.undo_setup(notices.changes.swap_remove(ix));
                }
                None
            }
        };
        notices.changes.extend(change);
    }

    fn edit(&mut self, plan: &mut GoalPlan) {
        let ix = self.dice.roll(plan.results.len());
        match self.dice.roll(7) {
            0 => plan.title = self.word().into(),
            1 => plan.owner = MemberId(self.dice.pick(&PEOPLE).expect("one")),
            2 => plan.quarter = plan.quarter.next(),
            3 if plan.results.len() > 1 => _ = plan.results.remove(ix),
            4 if plan.results.len() < 5 => plan.results.push(number(&self.word(), 9)),
            5 => {
                let project = ProjectId(STORE);
                if plan.projects.contains(&project) {
                    plan.projects.clear();
                } else {
                    plan.projects.push(project);
                }
            }
            _ => plan.results[ix].title = self.word().into(),
        }
    }
}

fn walk(seed: u64, steps: usize, has_backups: bool) {
    at(0);
    let mut server = Server::with_goals();
    let people = [(RANI, 0), (DEWI, 0), (BUDI, 0), (RANI, 1)];
    let mut all = people.map(|(me, device)| Client::device(me, device, &server));
    let mut notices: Vec<Notices> = people.iter().map(|_| Notices::default()).collect();
    let mut walk = Walk {
        dice: Dice(seed),
        words: 0,
    };
    let (mut minute, mut is_guest) = (0, false);
    let mut backup = server.clone();
    all.iter_mut().for_each(keep_little);
    for step in 0..steps {
        // Often twice within the same minute.
        minute += i64::from(walk.dice.roll(3) == 0);
        at(minute);
        let who = walk.dice.roll(all.len());
        let client = &mut all[who];
        match walk.dice.roll(36) {
            0..=11 => client.act(|it| walk.act(it, &mut notices[who])),
            12 => client.act(|it| {
                walk.act(it, &mut notices[who]);
                walk.act(it, &mut notices[who]);
            }),
            13 => client.save(),
            14 => client.save_copy(),
            15 => {
                client.save();
                client.restart();
                notices[who] = Notices::default();
            }
            16 => client.cut(),
            17..=19 if client.wire.is_none() => client.reconnect(&mut server),
            20 | 21 => {
                client.save();
                client.send();
            }
            22 | 23 => client.reach(&mut server),
            24 | 25 => client.hear(),
            26 | 27 => client.stream(&server),
            28 | 29 => _ = client.receive(),
            30 => _ = client.ask(&server),
            // Something else comes before the change is noticed.
            31 | 32 => walk.act(&mut client.root, &mut notices[who]),
            33 if walk.dice.roll(3) == 0 => {
                is_guest = !is_guest;
                let access = if is_guest {
                    wire::Access::Guest
                } else {
                    wire::Access::Member
                };
                server.set_access(BUDI, access);
            }
            34 if walk.dice.roll(4) == 0 => {
                client.cut();
                client.load(&server);
            }
            35 if has_backups && walk.dice.roll(6) == 0 => {
                if walk.dice.roll(2) == 0 {
                    backup = server.clone();
                } else {
                    server = backup.clone();
                    let number = u8::try_from(step % 250).expect("small");
                    server.epoch = Epoch::from_bytes([number + 2; 16]);
                    all.iter_mut().for_each(Client::cut);
                }
            }
            _ => {
                if matches!(client.request, Some(Request::Sent(_))) {
                    client.reach(&mut server);
                    client.cut();
                }
            }
        }
    }
    for client in &mut all {
        client.notice();
        client.save();
        client.cut();
        client.reconnect(&mut server);
    }
    for _ in 0..2 {
        for client in &mut all {
            client.settle(&mut server);
        }
    }
    assert_converged(&server, &all.each_ref());
}

#[test]
fn goals_end_up_the_same_for_everybody() {
    for seed in 0..15 {
        walk(seed, 300, false);
    }
}

#[test]
fn goals_end_up_the_same_after_a_backup() {
    for seed in 100..110 {
        walk(seed, 300, true);
    }
}

#[test]
#[ignore = "takes long"]
fn goals_end_up_the_same_after_many_walks() {
    for seed in 1_000..2_000 {
        walk(seed, 400, seed % 2 == 0);
    }
}
