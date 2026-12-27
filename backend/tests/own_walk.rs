//! That both devices of everyone end with what the server has, whatever they set
//! up, plan, draft, and send at the same time, while the server does things by
//! itself, connections end, and copies are loaded anew.
#![cfg(debug_assertions)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{own::*, work::*, *};
use inupm_protocol::{
    Attention, Command, CommentId, ConversationId, DraftPlace, Kept, KeptSection, Load, MemberId,
    MessageId, NewMessage, Outcome, ProjectId, Record, RowOrder, SectionId, Seq, Shelf, TeamId,
    ViewId, ViewPlace,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// What this device deleted, so that it can bring it back.
#[derive(Default)]
struct Gone {
    sections: Vec<SectionId>,
    views: Vec<ViewId>,
    teams: Vec<TeamId>,
    planned: Vec<MessageId>,
    messages: Vec<MessageId>,
    comments: Vec<CommentId>,
}

/// One of the devices of a person.
struct Device<'a> {
    person: &'a Person,
    dice: Dice,
    people: [MemberId; 3],
    /// What nobody else may ever hear.
    secret: String,
    gudang: ProjectId,
    dalam: ConversationId,
    gone: Gone,
}

impl Device<'_> {
    fn word(&mut self) -> String {
        format!("{} {}", self.secret, self.dice.roll(6))
    }

    fn of<T: std::marker::Copy>(
        &mut self,
        copy: &Copy,
        which: impl Fn(&Record) -> Option<T>,
    ) -> Option<T> {
        let all: Vec<_> = copy.records.values().filter_map(which).collect();
        self.dice.pick(&all)
    }

    fn section(&mut self, copy: &Copy) -> Option<SectionId> {
        self.of(copy, |it| match it {
            Record::Section(it) => Some(it.id),
            _ => None,
        })
    }

    fn place(&mut self, copy: &Copy) -> Option<ConversationId> {
        let all: Vec<_> = copy.conversations().map(|it| it.id).collect();
        self.dice.pick(&all)
    }

    fn sidebar(&mut self, copy: &Copy) -> Option<Command> {
        let conversation = self.place(copy)?;
        let section = self.section(copy);
        Some(match self.dice.roll(16) {
            0 | 1 => stars(conversation, self.dice.roll(3) > 0),
            2..=4 => puts(conversation, section.filter(|_| self.dice.roll(4) > 0)),
            5 | 6 => creates_section(section_id(), &self.word()),
            7 => Command::RenameSection {
                section: section?,
                name: self.word(),
            },
            8 => Command::PlaceSection {
                section: section?,
                after: self.section(copy).filter(|it| Some(*it) != section),
            },
            9 => {
                self.gone.sections.extend(section);
                Command::DeleteSection { section: section? }
            }
            10 => Command::RestoreSection {
                section: self.gone.sections.pop()?,
            },
            11 | 12 => {
                let all: Vec<_> = copy.conversations().map(|it| it.id).collect();
                let some = all.into_iter().filter(|_| self.dice.roll(2) == 0);
                Command::OrderRows {
                    rows: some.collect(),
                }
            }
            13 => {
                let order = [RowOrder::Recent, RowOrder::Name, RowOrder::Manual];
                Command::SortShelf {
                    shelf: section.map_or(Shelf::Chats, |id| Shelf::Section { id }),
                    order: order[self.dice.roll(3)],
                }
            }
            14 => {
                let to = [Attention::All, Attention::Mentions, Attention::Nothing];
                Command::SetAttention {
                    conversation,
                    to: to[self.dice.roll(3)],
                    muted_until: (self.dice.roll(2) == 0).then(|| ahead(DAY)),
                }
            }
            _ => {
                let id = section_id();
                Command::TakeOver(Kept {
                    sections: vec![KeptSection {
                        id,
                        name: self.word(),
                    }],
                    choices: vec![inupm_protocol::ChatChoice {
                        conversation,
                        is_starred: false,
                        section: Some(id),
                        attention: Attention::Mentions,
                        muted_until: None,
                    }],
                    views: vec![new_view(ViewPlace::Mine, &self.word())],
                    settings: inupm_protocol::Settings {
                        keywords: vec![self.word()],
                        rows: vec![conversation],
                        ..Default::default()
                    },
                })
            }
        })
    }

    fn views(&mut self, copy: &Copy) -> Option<Command> {
        let view = self.of(copy, |it| match it {
            Record::SavedView(it) => Some(it.id),
            _ => None,
        });
        Some(match self.dice.roll(8) {
            0..=2 => {
                let places = [
                    ViewPlace::Mine,
                    ViewPlace::Project { id: self.gudang },
                    ViewPlace::Channel {
                        id: self.place(copy)?,
                    },
                ];
                Command::SaveView(new_view(places[self.dice.roll(3)], &self.word()))
            }
            3 => Command::RenameView {
                view: view?,
                name: self.word(),
            },
            4 | 5 => Command::ChangeView {
                view: view?,
                setup: self.word(),
            },
            6 => {
                self.gone.views.extend(view);
                Command::DeleteView { view: view? }
            }
            _ => Command::RestoreView {
                view: self.gone.views.pop()?,
            },
        })
    }

    fn drafts(&mut self, copy: &Copy) -> Option<Command> {
        let roots = copy.messages().into_iter().filter(|it| it.reply.is_none());
        let roots: Vec<_> = roots.map(|it| it.id).collect();
        let tasks: Vec<_> = copy.tasks().iter().map(|it| it.id).collect();
        let place = match self.dice.roll(3) {
            0 => in_chat(self.place(copy)?),
            1 => DraftPlace::Thread {
                id: self.dice.pick(&roots)?,
            },
            _ => DraftPlace::Task {
                id: self.dice.pick(&tasks)?,
            },
        };
        let known = self.of(copy, |it| match it {
            Record::Draft(it) => Some(it.place),
            _ => None,
        });
        let place = known.filter(|_| self.dice.roll(3) > 0).unwrap_or(place);
        let draft = copy.draft(place);
        let mut versions: Vec<_> = draft.iter().map(|it| it.version).collect();
        versions.extend(draft.iter().flat_map(|it| &it.others).map(|it| it.version));
        let version = self.dice.pick(&versions);
        Some(match self.dice.roll(8) {
            0 => drafts(place, "", version),
            1 => Command::DropWords {
                place,
                version: version?,
            },
            2 | 3 => drafts(place, &self.word(), None),
            _ => drafts(place, &self.word(), version),
        })
    }

    fn later(&mut self, copy: &Copy) -> Option<Command> {
        let planned = self.of(copy, |it| match it {
            Record::Scheduled(it) => Some(it.message),
            _ => None,
        });
        // Some go out while the others still walk.
        let soon = [50, 200, 600, DAY];
        let at = ahead(soon[self.dice.roll(4)]);
        Some(match self.dice.roll(12) {
            0..=5 => {
                let conversation = self.place(copy)?;
                let messages = copy.messages().into_iter();
                let roots =
                    messages.filter(|it| it.reply.is_none() && it.conversation == conversation);
                let roots: Vec<_> = roots.map(|it| it.id).collect();
                let tasks: Vec<_> = copy.tasks().iter().map(|it| it.id).collect();
                let thread = self.dice.pick(&roots).filter(|_| self.dice.roll(3) == 0);
                let new = NewMessage {
                    thread,
                    echo: thread.map(|_| message_id()),
                    shares: self.dice.pick(&tasks).filter(|_| self.dice.roll(4) == 0),
                    ..NewMessage::text(message_id(), conversation, "Nanti @tim-1 @dewi")
                };
                schedules(new, at)
            }
            6 => Command::EditScheduled {
                message: planned?,
                body: format!("Lain {}", self.dice.roll(9)),
            },
            7 => Command::MoveScheduled {
                message: planned?,
                at,
            },
            8 | 9 => sends_now(planned?),
            10 => {
                self.gone.planned.extend(planned);
                Command::DeleteScheduled { message: planned? }
            }
            _ => Command::RestoreScheduled {
                message: self.gone.planned.pop()?,
            },
        })
    }

    /// What everyone hears of, and what decides who sees something.
    fn together(&mut self, copy: &Copy) -> Option<Command> {
        let team = self.of(copy, |it| match it {
            Record::Team(it) => Some(it.id),
            _ => None,
        });
        let me = self.person.id;
        let own = self.of(copy, |it| match it {
            Record::Message(it) if it.author == me => Some(it.id),
            _ => None,
        });
        let comment = self.of(copy, |it| match it {
            Record::Comment(it) => Some(it.id),
            _ => None,
        });
        let tasks: Vec<_> = copy.tasks().iter().map(|it| it.id).collect();
        let member = self.people[self.dice.roll(3)];
        let name = format!("tim-{}", self.dice.roll(4));
        Some(match self.dice.roll(22) {
            0 | 1 => Command::CreateTeam(new_team(&name, &[member])),
            2 => Command::RenameTeam {
                team: team?,
                name,
                only_if: None,
            },
            3 | 4 => Command::SetTeamMember {
                team: team?,
                member,
                is_in: self.dice.roll(2) == 0,
            },
            5 => {
                self.gone.teams.extend(team);
                Command::DeleteTeam { team: team? }
            }
            6 => Command::RestoreTeam {
                team: self.gone.teams.pop()?,
            },
            7 | 8 => says(message_id(), self.place(copy)?, "Halo @tim-1"),
            9 => {
                self.gone.messages.extend(own);
                Command::DeleteMessage { message: own? }
            }
            10 => Command::RestoreMessage {
                message: self.gone.messages.pop()?,
            },
            11 | 12 => links(
                own?,
                self.dice.pick(&tasks).filter(|_| self.dice.roll(3) > 0),
            ),
            13 | 14 => Command::AddComment(new_comment(self.dice.pick(&tasks)?, "Kata", &[])),
            15 => {
                self.gone.comments.extend(comment);
                Command::DeleteComment { comment: comment? }
            }
            16 => Command::RestoreComment {
                comment: self.gone.comments.pop()?,
            },
            17 | 18 => likes(comment?, self.dice.roll(2) == 0),
            19 => Command::CreateTask(new_task(self.gudang, "Rak", me)),
            // The place that some see and some do not.
            20 => adds(self.dalam, self.people[1 + self.dice.roll(2)]),
            _ => removes(self.dalam, self.people[1 + self.dice.roll(2)]),
        })
    }

    fn anything(&mut self, copy: &Copy) -> Command {
        loop {
            let command = match self.dice.roll(12) {
                0..=2 => self.sidebar(copy),
                3 | 4 => self.views(copy),
                5 | 6 => self.drafts(copy),
                7 | 8 => self.later(copy),
                _ => self.together(copy),
            };
            if let Some(command) = command {
                return command;
            }
        }
    }
}

struct Ended {
    copy: Copy,
    heard: String,
    accepted: BTreeMap<String, usize>,
}

fn name_of(command: &Command) -> String {
    let command = serde_json::to_value(command).unwrap();
    command["command"].as_str().unwrap().to_owned()
}

async fn walk(world: &World, person: &Person, seed: u64) -> Ended {
    let people = [world.rani.id, world.dewi.id, world.budi.id];
    let mut device = Device {
        person,
        dice: Dice(seed),
        people,
        secret: format!("rahasia-{}", person.id.get()),
        gudang: world.rani.project("Gudang").await,
        dalam: world.rani.channel("dalam").await,
        gone: Gone::default(),
    };
    let mut copy = person.copy().await;
    let mut heard = String::new();
    let mut accepted = BTreeMap::new();
    for round in 0..12 {
        if round % 5 == 4 {
            // It was gone for so long that it starts anew.
            copy = person.copy().await;
        }
        let mut live = person.follow(&copy).await;
        let tasks: Vec<_> = copy.tasks().iter().map(|it| it.id).collect();
        if let Some(task) = device.dice.pick(&tasks) {
            let load = Load::Comments { task, before: None };
            copy.load(&mut live, load).await;
        }
        for turn in 0..18 {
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
        heard.push_str(&live.heard);
    }
    Ended {
        copy,
        heard,
        accepted,
    }
}

async fn everyone_ends_the_same(pool: PgPool, seed: u64) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    rani.make_channel("dalam", true, &[dewi.id]).await;
    let umum = rani.channel("umum").await;
    world.make_guest(budi).await;
    let gudang = rani.project("Gudang").await;
    world.link(umum, gudang).await;
    rani.say(umum, "Halo").await;
    rani.plan(gudang, "Rak").await;
    // Everyone at two devices.
    let ends = tokio::join!(
        walk(&world, rani, seed),
        walk(&world, rani, seed + 1),
        walk(&world, dewi, seed + 2),
        walk(&world, dewi, seed + 3),
        walk(&world, budi, seed + 4),
        walk(&world, budi, seed + 5),
    );
    world
        .until(
            "SELECT count(*) FROM jobs WHERE kind = 'send' AND next_at < now() + interval '1 hour'",
            0,
        )
        .await;
    let last = rani.snapshot().await.seq;
    assert!(last > Seq(300), "enough happened: {last:?}");
    let ends = [ends.0, ends.1, ends.2, ends.3, ends.4, ends.5];
    let mut done = BTreeMap::<String, usize>::new();
    let mut both = Vec::new();
    for (person, end) in [rani, rani, dewi, dewi, budi, budi].into_iter().zip(ends) {
        let mut copy = end.copy;
        let mut live = person.follow(&copy).await;
        copy.follow_to(&mut live, last).await;
        copy.must_match(person).await;
        for (name, count) in end.accepted {
            *done.entry(name).or_default() += count;
        }
        let heard = end.heard + &live.heard;
        assert!(heard.contains(&format!("rahasia-{}", person.id.get())));
        for other in [rani, dewi, budi].iter().filter(|it| it.id != person.id) {
            let secret = format!("rahasia-{}", other.id.get());
            assert!(!heard.contains(&secret), "{:?} heard {secret}", person.id);
        }
        let own = copy.records.into_values().filter(|it| {
            matches!(
                it,
                Record::Section(_)
                    | Record::SavedView(_)
                    | Record::Draft(_)
                    | Record::Scheduled(_)
                    | Record::ChatChoice(_)
                    | Record::Settings(_)
            )
        });
        both.push(own.collect::<Vec<_>>());
    }
    for devices in both.chunks(2) {
        assert_eq!(devices[0], devices[1]);
        assert_ne!(devices[0], []);
    }
    assert!(done.len() >= 30, "{} kinds: {done:?}", done.len());
    world.counts_every_byte().await;
    // Nothing waits without a job.
    let odd = "SELECT count(*) FROM scheduled_messages m
        WHERE (m.deleted_at IS NULL AND m.problem IS NULL) <> EXISTS (
            SELECT 1 FROM jobs j WHERE j.workspace_id = m.workspace_id AND j.kind = 'send'
                AND j.about = m.id)";
    assert_eq!(world.number(odd).await, 0);
    let kinds: BTreeSet<_> = done.keys().map(String::as_str).collect();
    for kind in [
        "schedule",
        "send_scheduled",
        "set_draft",
        "save_view",
        "take_over",
    ] {
        assert!(kinds.contains(kind), "{kind}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_devices_of_everyone_end_the_same(pool: PgPool) {
    // A new one each time, so that running it again says something new.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    println!("seed {seed}");
    Box::pin(everyone_ends_the_same(pool, seed)).await;
}
