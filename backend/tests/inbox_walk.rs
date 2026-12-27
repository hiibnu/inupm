//! That every device ends with the inbox that the server has, whatever people
//! say, change, read, and take away at the same time, while the clock runs,
//! connections end, and copies are loaded anew.
#![cfg(debug_assertions)]

mod common;

use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use common::{inbox::*, own::*, work::*, *};
use inupm_protocol::{
    Command, CommentId, ConversationId, InboxItem, InboxItemId, MemberId, MessageId, NewComment,
    NewMessage, NewTask, Outcome, ProjectId, TaskField, TaskId, TeamId,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// One of the devices of a person.
struct Device<'a> {
    person: &'a Person,
    dice: Dice,
    people: [MemberId; 3],
    team: TeamId,
    dalam: ConversationId,
    projects: [ProjectId; 2],
    /// The last morning at the beginning.
    day: i32,
    messages: Vec<MessageId>,
    comments: Vec<CommentId>,
    tasks: Vec<TaskId>,
    put_away: Vec<InboxItemId>,
}

impl Device<'_> {
    fn words(&mut self) -> String {
        let calls = [
            "@Rani", "@Dewi", "@Budi", "@kanal", "@sini", "@gudang", "invoice", "", "", "",
        ];
        let (one, other) = (self.dice.roll(10), self.dice.roll(10));
        format!("Halo {} {}", calls[one], calls[other])
    }

    fn message(&mut self, copy: &Copy) -> Option<MessageId> {
        let all: Vec<_> = copy.messages().iter().map(|it| it.id).collect();
        self.dice.pick(&all)
    }

    fn task(&mut self, copy: &Copy) -> Option<TaskId> {
        let all: Vec<_> = copy.tasks().iter().map(|it| it.id).collect();
        self.dice.pick(&all)
    }

    fn person(&mut self) -> MemberId {
        let nth = self.dice.roll(3);
        self.people[nth]
    }

    fn chat(&mut self, copy: &Copy) -> Option<Command> {
        let places: Vec<_> = copy.conversations().map(|it| it.id).collect();
        let place = self.dice.pick(&places)?;
        Some(match self.dice.roll(12) {
            0..=2 => says(message_id(), place, &self.words()),
            3..=5 => {
                let root = self.message(copy)?;
                let known = copy.message(root)?;
                Command::SendMessage(NewMessage {
                    thread: Some(known.reply.map_or(root, |it| it.thread)),
                    echo: (self.dice.roll(3) == 0).then(message_id),
                    ..NewMessage::text(message_id(), known.conversation, self.words())
                })
            }
            6 => Command::EditMessage {
                message: self.message(copy)?,
                body: self.words(),
            },
            7 => {
                let message = self.message(copy)?;
                self.messages.push(message);
                Command::DeleteMessage { message }
            }
            8 => Command::RestoreMessage {
                message: self.messages.pop()?,
            },
            _ => reacts(
                self.message(copy)?,
                ["👍", "🎉"][self.dice.roll(2)],
                self.dice.roll(3) > 0,
            ),
        })
    }

    fn work(&mut self, copy: &Copy) -> Option<Command> {
        let project = self.projects[self.dice.roll(2)];
        let owner = self.person();
        let day = self.day + i32::try_from(self.dice.roll(8)).unwrap() - 2;
        Some(match self.dice.roll(16) {
            0 | 1 => Command::CreateTask(NewTask {
                description: String::new(),
                ..new_task(project, "Rak", owner)
            }),
            2..=4 => {
                let body = self.words();
                Command::AddComment(NewComment {
                    ..new_comment(self.task(copy)?, &body, &[])
                })
            }
            5 | 6 => sets(self.task(copy)?, TaskField::Owner { value: owner }),
            7..=9 => is_due(
                self.task(copy)?,
                None,
                (self.dice.roll(5) > 0).then_some(day),
            ),
            10 => {
                let task = self.task(copy)?;
                self.tasks.push(task);
                Command::DeleteTask { task }
            }
            11 => Command::RestoreTask {
                task: self.tasks.pop()?,
            },
            12 => {
                let task = self.task(copy)?;
                let from = copy.task(task)?.project;
                let to = self.projects.iter().find(|it| **it != from)?;
                moves(task, from, *to)
            }
            13 => archives(self.projects[1], self.dice.roll(2) == 0),
            _ => {
                let task = self.task(copy)?;
                let is_open = copy.task(task)?.stage == stage(copy.task(task)?.project, 0);
                let kind = if is_open { 3 } else { 0 };
                to_stage(task, stage(copy.task(task)?.project, kind))
            }
        })
    }

    fn talk(&mut self, copy: &Copy) -> Option<Command> {
        let all = copy.records.values().filter_map(|it| match it {
            inupm_protocol::Record::Comment(it) => Some(it.id),
            _ => None,
        });
        let all: Vec<_> = all.collect();
        let comment = self.dice.pick(&all)?;
        Some(match self.dice.roll(6) {
            0 => edits(comment, &self.words()),
            1 => {
                self.comments.push(comment);
                Command::DeleteComment { comment }
            }
            2 => Command::RestoreComment {
                comment: self.comments.pop()?,
            },
            _ => likes(comment, self.dice.roll(3) > 0),
        })
    }

    fn inbox(&mut self, copy: &Copy) -> Option<Command> {
        let all: Vec<InboxItem> = copy.items().copied().collect();
        let first = self.dice.pick(&all)?;
        let mut items = vec![first.id];
        items.extend(self.dice.pick(&all).map(|it| it.id));
        let up_to = copy.cursor;
        Some(match self.dice.roll(12) {
            0..=2 => reads(subject(first.source), up_to),
            3 => marks(&items, self.dice.roll(2) == 0, up_to),
            4 | 5 => {
                self.put_away.extend(&items);
                clears(&items, true, up_to)
            }
            6 => clears(&[self.put_away.pop()?], false, up_to),
            7..=9 => {
                // From two days ago to three days from now.
                let hours = i64::try_from(self.dice.roll(120)).unwrap() - 48;
                puts_off(&items, Some(ahead(hours * 3600 * SECOND)), up_to)
            }
            10 => puts_off(&items, Some(ahead(200)), up_to),
            _ => puts_off(&items, None, up_to),
        })
    }

    fn places(&mut self, copy: &Copy) -> Option<Command> {
        let message = self.message(copy)?;
        let known = copy.message(message)?;
        let (seen, conversation) = (known.position, known.conversation);
        let member = self.people[1 + self.dice.roll(2)];
        Some(match self.dice.roll(12) {
            0..=2 => Command::MarkRead { conversation, seen },
            3..=5 => Command::MarkThreadRead {
                thread: known.reply.map_or(message, |it| it.thread),
                seen,
            },
            6 => Command::MarkUnread {
                conversation,
                from: seen,
            },
            7 => removes(self.dalam, member),
            8 => adds(self.dalam, member),
            9 => Command::SetTeamMember {
                team: self.team,
                member,
                is_in: self.dice.roll(2) == 0,
            },
            10 => Command::SetQuiet {
                until: (self.dice.roll(2) == 0).then(|| ahead(DAY)),
                skipped_until: None,
            },
            _ => Command::AddKeyword {
                word: "invoice".to_owned(),
                place: None,
            },
        })
    }

    fn anything(&mut self, copy: &Copy) -> Command {
        loop {
            let command = match self.dice.roll(12) {
                0..=2 => self.chat(copy),
                3..=5 => self.work(copy),
                6 => self.talk(copy),
                7..=9 => self.inbox(copy),
                _ => self.places(copy),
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
    for round in 0..10 {
        if round % 5 == 4 {
            // It was gone for so long that it starts anew.
            copy = person.copy().await;
        }
        let mut live = person.follow(&copy).await;
        for turn in 0..18 {
            if device.dice.roll(6) == 0 {
                let filter = LISTS[device.dice.roll(4)];
                copy.load_list(&mut live, filter).await;
            }
            if turn == 0
                && let Some(task) = device.task(&copy)
            {
                let load = inupm_protocol::Load::Comments { task, before: None };
                copy.load(&mut live, load).await;
            }
            let command = device.anything(&copy);
            let name = name_of(&command);
            let answer = person.send(&batch(vec![command])).await;
            if answer.outcome == Outcome::Accepted {
                *accepted.entry(name).or_default() += 1;
            }
            // The cable is cut before the last one arrives.
            if turn < 17 && device.dice.roll(3) > 0 {
                copy.follow_to(&mut live, answer.seq).await;
            }
        }
    }
    Ended { copy, accepted }
}

/// Another server on the same database, whose days are shorter.
async fn hurry(world: &World, is_over: &AtomicBool) {
    let mut hours = 0;
    while !is_over.load(Ordering::Relaxed) {
        due_at(&world.pool, ahead(hours * 3600 * SECOND)).await;
        hours += 3;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn everyone_ends_the_same(pool: PgPool, seed: u64) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let dalam = rani.make_channel("dalam", true, &[dewi.id]).await;
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let team = rani.make_team("gudang", &[dewi.id, budi.id]).await;
    world.make_guest(budi).await;
    // The guest sees one of the projects.
    world.link(umum, gudang).await;
    rani.say(umum, "Halo @kanal").await;
    rani.plan(gudang, "Rak").await;
    let day = told_day(&world).await;
    let device = |person, nth| {
        walk(Device {
            person,
            dice: Dice(seed + nth),
            people: [rani.id, dewi.id, budi.id],
            team,
            dalam,
            projects: [gudang, kantor],
            day,
            messages: Vec::new(),
            comments: Vec::new(),
            tasks: Vec::new(),
            put_away: Vec::new(),
        })
    };
    let is_over = AtomicBool::new(false);
    let all = async {
        let ends = tokio::join!(
            device(rani, 0),
            device(rani, 1),
            device(dewi, 2),
            device(dewi, 3),
            device(budi, 4),
            device(budi, 5),
        );
        is_over.store(true, Ordering::Relaxed);
        ends
    };
    let (ends, ()) = tokio::join!(all, hurry(&world, &is_over));
    // What was put off for a moment is back.
    let soon = "SELECT count(*) FROM jobs WHERE next_at < now() + interval '1 minute'";
    world.until(soon, 0).await;
    let last = rani.say_seq(umum).await;
    let ends = [ends.0, ends.1, ends.2, ends.3, ends.4, ends.5];
    let mut done = BTreeMap::<String, usize>::new();
    let mut both = Vec::new();
    for (person, end) in [rani, rani, dewi, dewi, budi, budi].into_iter().zip(ends) {
        let mut copy = end.copy;
        let mut live = person.follow(&copy).await;
        copy.follow_to(&mut live, last).await;
        copy.must_match(person).await;
        // All of it, page by page, on top of what is held already.
        for filter in LISTS {
            whole(&mut copy, &mut live, filter).await;
        }
        copy.must_match(person).await;
        both.push(LISTS.map(|it| copy.rows(it)));
        for (name, count) in end.accepted {
            *done.entry(name).or_default() += count;
        }
    }
    for devices in both.chunks(2) {
        assert_eq!(devices[0], devices[1]);
        assert_ne!(devices[0][0], []);
    }
    for name in [
        "read_inbox",
        "mark_inbox",
        "clear_inbox",
        "put_off",
        "mark_thread_read",
        "react_to_comment",
        "restore_message",
        "move_task",
    ] {
        assert!(done.contains_key(name), "{name}: {done:?}");
    }
    // The days go by, so in the end what was due may all be late.
    let reasons = "SELECT count(DISTINCT CASE class WHEN 'date' THEN class ELSE reason END)
        FROM inbox_items";
    assert_eq!(world.number(reasons).await, 6);
    // Nothing waits without a job, and no try failed.
    let odd = "SELECT count(*) FROM inbox_items i
        WHERE (i.later_until IS NOT NULL) <> EXISTS (
            SELECT 1 FROM jobs j WHERE j.workspace_id = i.workspace_id AND j.kind = 'wake'
                AND j.about = i.id)";
    assert_eq!(world.number(odd).await, 0);
    let tried = "SELECT count(*) FROM jobs WHERE tries > 0";
    assert_eq!(world.number(tried).await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_device_ends_with_the_same_inbox(pool: PgPool) {
    // A new one each time, so that running it again says something new.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let seed = std::env::var("SEED").map_or(seed, |it| it.parse().unwrap());
    println!("seed {seed}");
    Box::pin(everyone_ends_the_same(pool, seed)).await;
}
