//! That every application ends with the rules that the server has and with what
//! they did, whatever people do at the same time, while connections end and one
//! of them now sees a home and now does not.
#![cfg(debug_assertions)]

mod common;

use std::{collections::BTreeMap, time::Instant};

use common::{goals::gives, inbox::*, rules::*, work::*, *};
use inupm_protocol::{
    Access, Command, ConversationId, InboxSource, MemberId, MessageId, Outcome, Priority,
    ProjectId, RuleCondition, RuleDeed, RuleHome, RuleId, RulePlan, RuleTrigger, RunOutcome, TagId,
    TaskField,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

const WORDS: [&str; 4] = ["rusak", "siap", "tolong", "kirim"];

/// One application of a person.
struct Device<'a> {
    person: &'a Person,
    dice: Dice,
    people: [MemberId; 3],
    /// Everyone is in the first one, and who is in the second one changes.
    channels: [ConversationId; 2],
    projects: [ProjectId; 2],
    tags: [TagId; 2],
    /// Only Rani changes who is where.
    is_manager: bool,
    rules: Vec<RuleId>,
    said: Vec<MessageId>,
}

impl Device<'_> {
    fn is_even(&mut self) -> bool {
        self.dice.roll(2) == 0
    }

    fn one<T: std::marker::Copy>(&mut self, from: &[T]) -> T {
        self.dice.pick(from).unwrap()
    }

    fn deed(&mut self, has_task: bool, project: ProjectId) -> RuleDeed {
        let member = self.one(&self.people.clone());
        let word = self.one(&WORDS);
        let kinds = if has_task { 7 } else { 4 };
        match self.dice.roll(kinds) {
            0 => posts(
                self.one(&self.channels.clone()),
                &format!("{word} @{{nama}} {{tugas}}"),
            ),
            1 => makes(project, "Urus {pesan}{tempat}", member),
            2 => asks_for(member, "Boleh {tugas}{tempat}?"),
            3 => tells(member, "Ada {tempat}"),
            4 => gives_to(member),
            5 => puts_in(stage(project, self.dice.roll(3) as u64)),
            _ => puts_on(self.one(&self.tags.clone())),
        }
    }

    fn rule(&mut self) -> RulePlan {
        let project = self.one(&self.projects.clone());
        let (home, trigger) = if self.is_even() {
            let trigger = match self.dice.roll(4) {
                0 => RuleTrigger::Joined,
                _ => on_word(self.one(&WORDS)),
            };
            (in_chat_home(self.one(&self.channels.clone())), trigger)
        } else {
            let trigger = match self.dice.roll(5) {
                0 | 1 => RuleTrigger::Tagged {
                    tag: self.one(&self.tags.clone()),
                },
                2 => RuleTrigger::Late,
                _ => RuleTrigger::Stage {
                    stage: stage(project, self.dice.roll(3) as u64),
                },
            };
            (in_project_home(project), trigger)
        };
        let has_task = matches!(home, RuleHome::Project { .. });
        let deeds = (0..=self.dice.roll(2)).map(|_| self.deed(has_task, project));
        let plan = rule_plan(home, trigger, deeds.collect());
        if has_task && self.dice.roll(3) == 0 {
            let member = self.one(&self.people.clone());
            return only_if(plan, vec![RuleCondition::Owner { member }]);
        }
        plan
    }

    fn manage_rules(&mut self, copy: &Copy) -> Option<Command> {
        let all: Vec<_> = copy.rules().map(|it| it.id).collect();
        Some(match self.dice.roll(7) {
            0 | 1 if all.len() < 12 => creates_rule(rule_id(), &self.rule()),
            2 | 3 => changes_rule(self.dice.pick(&all)?, &self.rule()),
            4 => switches(self.dice.pick(&all)?, self.dice.roll(3) > 0),
            5 => {
                let rule = self.dice.pick(&all)?;
                self.rules.push(rule);
                deletes_rule(rule)
            }
            _ => restores_rule(self.rules.pop()?),
        })
    }

    fn work(&mut self, copy: &Copy) -> Option<Command> {
        let tasks: Vec<_> = copy.tasks().iter().map(|it| (it.id, it.project)).collect();
        if self.dice.roll(5) == 0 {
            let project = self.one(&self.projects.clone());
            let owner = self.one(&self.people.clone());
            return Some(Command::CreateTask(new_task(project, "Tugas", owner)));
        }
        let (task, project) = self.dice.pick(&tasks)?;
        Some(match self.dice.roll(8) {
            0..=2 => to_stage(task, stage(project, self.dice.roll(3) as u64)),
            3 | 4 => tags(task, self.one(&self.tags.clone()), self.dice.roll(3) > 0),
            5 => moves(task, project, self.one(&self.projects.clone())),
            6 => is_due(task, None, self.is_even().then_some(20_000)),
            _ => {
                let value = Priority::Urgent;
                sets(task, TaskField::Priority { value })
            }
        })
    }

    fn talk(&mut self) -> Command {
        let place = self.one(&self.channels.clone());
        if self.dice.roll(6) == 0
            && let Some(message) = self.said.pop()
        {
            return Command::DeleteMessage { message };
        }
        let id = message_id();
        self.said.push(id);
        says(id, place, &format!("ini {} ya", self.one(&WORDS)))
    }

    fn come_and_go(&mut self, copy: &Copy) -> Option<Command> {
        let (hidden, member) = (self.channels[1], self.people[1 + self.dice.roll(2)]);
        if !self.is_manager {
            return None;
        }
        let here = copy.conversations().find(|it| it.id == hidden)?;
        Some(if self.dice.roll(3) == 0 {
            let to = match copy.access(self.people[2])? {
                Access::Guest => Access::Member,
                _ => Access::Guest,
            };
            gives(self.people[2], to)
        } else if here.members.contains(&member) {
            removes(hidden, member)
        } else {
            adds(hidden, member)
        })
    }

    fn inbox(&mut self, copy: &Copy) -> Option<Command> {
        let all: Vec<_> = copy.items().map(|it| (it.id, it.source)).collect();
        let (id, source) = self.dice.pick(&all)?;
        let up_to = copy.cursor;
        Some(match source {
            InboxSource::Approval { approval } if self.is_even() => approvals::yes(approval),
            _ if self.is_even() => reads(subject(source), up_to),
            _ if self.is_even() => clears(&[id], self.is_even(), up_to),
            _ => puts_off(&[id], Some(own::ahead(own::DAY)), up_to),
        })
    }

    fn anything(&mut self, copy: &Copy) -> Command {
        loop {
            let command = match self.dice.roll(12) {
                0..=2 => self.manage_rules(copy),
                3..=5 => self.work(copy),
                6..=8 => Some(self.talk()),
                9 => self.come_and_go(copy),
                _ => self.inbox(copy),
            };
            if let Some(command) = command {
                return command;
            }
        }
    }
}

fn name_of(command: &Command) -> String {
    let command = serde_json::to_value(command).unwrap();
    command["command"].as_str().unwrap().to_owned()
}

async fn walk(mut device: Device<'_>) -> (Copy, BTreeMap<String, usize>) {
    let person = device.person;
    let mut copy = person.copy().await;
    let mut accepted = BTreeMap::new();
    for _ in 0..4 {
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
    (copy, accepted)
}

async fn everyone_ends_the_same(pool: PgPool, seed: u64) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let hidden = rani.make_channel("sembunyi", true, &[dewi.id]).await;
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    // A guest still sees this one.
    world.link(umum, kantor).await;
    let people = [rani.id, dewi.id, budi.id];
    let tags = [
        rani.make_tag("Siap", None).await,
        rani.make_tag("Cepat", None).await,
    ];
    for project in [gudang, kantor] {
        for _ in 0..3 {
            rani.plan(project, "Rak").await;
        }
    }
    // Asleep from the beginning to the end.
    let mut copies = Vec::new();
    for person in [rani, dewi, budi] {
        copies.push((person, person.inbox().await.0));
    }
    let mut devices = Vec::new();
    for (nth, person) in [rani, dewi, budi, dewi].into_iter().enumerate() {
        devices.push(walk(Device {
            person,
            dice: Dice(seed + u64::try_from(nth).unwrap()),
            people,
            channels: [umum, hidden],
            projects: [gudang, kantor],
            tags,
            is_manager: nth == 0,
            rules: Vec::new(),
            said: Vec::new(),
        }));
    }
    let [a, b, c, d] = devices.try_into().ok().unwrap();
    let ends = tokio::join!(a, b, c, d);
    world.answered().await;
    let mut done = BTreeMap::<String, usize>::new();
    for (person, (copy, accepted)) in [
        (rani, ends.0),
        (dewi, ends.1),
        (budi, ends.2),
        (dewi, ends.3),
    ] {
        copies.push((person, copy));
        for (name, count) in accepted {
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
            for rule in copy.rules() {
                assert!(copy.has(rule.plan.home.scope()));
            }
        }
        let now = copies[0].1.access(budi.id);
        let to = if now == Some(Access::Guest) {
            Access::Member
        } else {
            Access::Guest
        };
        rani.act(gives(budi.id, to)).await;
        world.answered().await;
    }
    let (mut did, mut stopped) = (0, 0);
    for rule in rani.rules().await {
        for run in rani.runs(rule.id).await {
            match run.outcome {
                RunOutcome::Did { .. } => did += 1,
                _ => stopped += 1,
            }
        }
    }
    println!("{done:?}, {did} runs, {stopped} stopped");
    for name in [
        "create_rule",
        "change_rule",
        "delete_rule",
        "send_message",
        "change_task",
        "tag_task",
    ] {
        assert!(done.contains_key(name), "{name}: {done:?}");
    }
    let failed = "SELECT count(*) FROM jobs WHERE tries > 0";
    assert_eq!(world.number(failed).await, 0);
    world.counts_every_byte().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_application_ends_with_the_same_rules(pool: PgPool) {
    // A new one each time, so that running it again says something new.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    println!("seed {seed}");
    let began = Instant::now();
    everyone_ends_the_same(pool, seed).await;
    println!("took {:?}", began.elapsed());
}
