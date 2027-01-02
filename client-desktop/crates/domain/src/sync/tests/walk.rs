//! Three people work, lose the connection, and lose their applications, in any
//! order that a die comes up with.

use inupm_protocol as wire;
use wire::{Command, Epoch, RecordKey};

use super::{
    assert_converged, at,
    client::{Client, Request, chat},
    draft,
    server::{BUDI, DEWI, GENERAL, OWN, RANI, STORE, Server},
};
use crate::{
    ChatChange, Dates, DeletedMessage, DeletedTask, Due, Group, MemberId, MessagePath, Moment,
    Placement, Priority, StageId, TaskId, TaskStatus, Workspace, WorkspaceDraft,
};

pub struct Dice(pub u64);

impl Dice {
    /// `SplitMix64`.
    pub(super) fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut it = self.0;
        it = (it ^ (it >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        it = (it ^ (it >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((it ^ (it >> 31)) % sides.max(1) as u64).expect("a small number")
    }

    pub(super) fn pick<T: Clone>(&mut self, from: &[T]) -> Option<T> {
        let ix = self.roll(from.len());
        from.get(ix).cloned()
    }
}

/// What a person can still take back.
#[derive(Default)]
struct Notices {
    messages: Vec<DeletedMessage>,
    tasks: Vec<DeletedTask>,
    chats: Vec<ChatChange>,
}

struct Walk {
    dice: Dice,
    texts: u32,
}

impl Walk {
    /// Never the same twice.
    fn text(&mut self) -> String {
        self.texts += 1;
        format!("kata {}", self.texts)
    }

    fn act(&mut self, data: &mut Workspace, notices: &mut Notices) {
        match self.dice.roll(17) {
            0..=3 => {
                let chats: Vec<_> = data.joined_conversations().map(|it| it.id).collect();
                if let Some(chat) = self.dice.pick(&chats) {
                    data.post(chat, &self.text());
                }
            }
            4 => {
                if let Some(path) = self.message(data) {
                    data.edit_message(path, &self.text());
                }
            }
            5 => {
                if let Some(path) = self.message(data) {
                    notices.messages.extend(data.delete_message(path));
                }
            }
            6 => {
                if let Some(deleted) = notices.messages.pop() {
                    data.restore_message(&deleted);
                }
            }
            7 => {
                let project = self.dice.pick(&[STORE, STORE, OWN]).expect("one");
                let title = self.text();
                data.create_task(&draft(&title, project));
            }
            8 | 9 => self.change(data),
            10 => {
                let (Some(task), Some(other)) = (self.task(data), self.task(data)) else {
                    return;
                };
                let status = data
                    .task(task)
                    .map_or(TaskStatus::NotStarted, |it| it.status);
                let to = self.dice.pick(&[
                    Placement::Before(other),
                    Placement::After(other),
                    Placement::Last,
                ]);
                data.move_task(task, Group::Status(status), to.expect("one"));
            }
            11 => {
                if let Some(task) = self.task(data) {
                    notices.tasks.extend(data.delete_task(task));
                }
            }
            12 => {
                if let Some(deleted) = notices.tasks.pop() {
                    data.restore_task(&deleted);
                }
            }
            13 => {
                let ids: Vec<_> = data.conversations.iter().map(|it| it.id).collect();
                if let Some(chat) = self.dice.pick(&ids) {
                    data.mark_read(chat);
                }
            }
            14 | 15 => self.people(data, notices),
            _ => {
                if let Some(change) = notices.chats.pop() {
                    data.undo_chat_change(&change);
                }
            }
        }
    }

    fn message(&mut self, data: &Workspace) -> Option<MessagePath> {
        let chat = self.dice.pick(&data.conversations)?;
        let own = chat.messages.iter().filter(|it| it.author == data.me);
        let own: Vec<_> = own.map(|it| it.id).collect();
        Some(MessagePath {
            chat: chat.id,
            parent: None,
            id: self.dice.pick(&own)?,
        })
    }

    fn task(&mut self, data: &Workspace) -> Option<TaskId> {
        let there = data.task_order.iter().copied();
        let there: Vec<_> = there.filter(|id| data.task(*id).is_some()).collect();
        self.dice.pick(&there)
    }

    fn change(&mut self, data: &mut Workspace) {
        let Some(id) = self.task(data) else {
            return;
        };
        match self.dice.roll(6) {
            0 => _ = data.rename_task(id, &self.text()),
            1 => _ = data.describe_task(id, &self.text()),
            2 => {
                let all = [Priority::Normal, Priority::High, Priority::Urgent];
                let to = self.dice.pick(&all).expect("one");
                data.set_task_priority(id, to);
            }
            3 => {
                let to = self.dice.pick(&[RANI, DEWI, BUDI]).expect("one");
                data.set_task_owner(id, MemberId(to));
            }
            4 => {
                let project = data.task(id).map_or(STORE, |task| task.project.0);
                let kind = self.dice.roll(5) as u64;
                data.set_task_stage(id, StageId(project * 10 + kind));
            }
            _ => {
                let day = u32::try_from(self.dice.roll(9)).expect("small") + 190;
                let start = (day % 2 == 0).then_some(Moment::new(day, 0, 0));
                let due = match day % 3 {
                    0 => None,
                    1 => Some(Due::on(day)),
                    _ => Some(Due::at(Moment::new(day + 1, 16, 45))),
                };
                data.set_task_dates(id, Dates { start, due });
            }
        }
    }

    fn people(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let ids: Vec<_> = data.conversations.iter().map(|it| it.id).collect();
        let Some(chat) = self.dice.pick(&ids) else {
            return;
        };
        let other = MemberId(self.dice.pick(&[RANI, DEWI, BUDI]).expect("one"));
        let change = match self.dice.roll(4) {
            0 => data.join_channel(chat),
            1 => data.leave_chat(chat),
            2 => data.add_people(chat, &[other]),
            _ => data.remove_person(chat, other),
        };
        notices.chats.extend(change);
    }
}

/// Text that is on the disk of a client has to end up somewhere.
#[derive(Default)]
struct Promises {
    messages: Vec<(usize, wire::MessageId, String)>,
    tasks: Vec<(usize, wire::TaskId, String)>,
}

impl Promises {
    fn note(&mut self, who: usize, client: &Client) {
        let entries = client.replica.queue.iter();
        for command in entries.flat_map(|it| &it.batch.commands) {
            match command {
                Command::SendMessage(message) => {
                    self.messages.push((who, message.id, message.body.clone()));
                }
                Command::CreateTask(task) => {
                    self.tasks.push((who, task.id, task.title.clone()));
                }
                _ => {}
            }
        }
    }

    fn check(&self, server: &Server, clients: &[Client]) {
        let is_unsent = |who: usize, text: &str| {
            let mut unsent = clients[who].replica.unsent().iter();
            unsent.any(|it| it.text == text)
        };
        for (who, id, body) in &self.messages {
            let is_there = server.knows(RecordKey::Message { id: *id });
            let unsent = is_unsent(*who, body);
            assert!(
                is_there != unsent,
                "{body} is {}",
                if unsent { "doubled" } else { "lost" }
            );
        }
        for (who, id, title) in &self.tasks {
            let is_there = server.knows(RecordKey::Task { id: *id });
            let unsent = is_unsent(*who, title);
            assert!(
                is_there != unsent,
                "{title} is {}",
                if unsent { "doubled" } else { "lost" }
            );
        }
    }
}

/// Everything is copied again and again, so the sample gives way to a small
/// workspace of this computer.
pub(super) fn keep_little(client: &mut Client) {
    client.root.parked.clear();
    let draft = WorkspaceDraft {
        name: "Rumah".into(),
        channel: "umum".into(),
        project: "Dapur".into(),
        emails: String::new(),
    };
    let shared = client.root.id;
    client.root.create_workspace(&draft).expect("complete");
    assert!(client.root.switch_workspace(shared));
    client.save();
}

/// To the other one of the two.
fn switch(client: &mut Client) {
    let here = client.root.id;
    let mut others = client.root.workspaces().into_iter().map(|it| it.id);
    let other = others.find(|id| *id != here).expect("two");
    assert!(client.root.switch_workspace(other));
}

/// Returns how much was refused on the way.
fn walk(seed: u64, steps: u32, has_backups: bool) -> usize {
    at(0);
    let mut server = Server::new();
    let mut clients: Vec<_> = [RANI, DEWI, BUDI]
        .into_iter()
        .map(|me| Client::new(me, &server))
        .collect();
    let mut notices: Vec<_> = clients.iter().map(|_| Notices::default()).collect();
    let mut walk = Walk {
        dice: Dice(seed),
        texts: 0,
    };
    let mut promises = Promises::default();
    let mut backup = server.clone();
    clients.iter_mut().for_each(keep_little);
    for step in 0..steps {
        at(i64::from(step / 4));
        let who = walk.dice.roll(clients.len());
        let client = &mut clients[who];
        match walk.dice.roll(27) {
            0..=5 if client.root.is_on_server() => {
                walk.act(&mut client.root, &mut notices[who]);
                // Sometimes something else comes first.
                if walk.dice.roll(3) > 0 {
                    client.notice();
                }
            }
            6 | 7 => {
                client.notice();
                client.save_copy();
                promises.note(who, client);
            }
            // The application writes the workspace only after a copy that knows
            // all of it, or a later start could make the same ID again.
            8 => {
                client.notice();
                client.save();
                promises.note(who, client);
            }
            9 | 10 => _ = client.send(),
            11 | 12 => client.reach(&mut server),
            13 | 14 => client.hear(),
            15 | 16 => client.stream(&server),
            17 | 18 => _ = client.receive(),
            19 if walk.dice.roll(3) == 0 => client.cut(),
            20 if client.wire.is_none() => client.connect(&server),
            21 if walk.dice.roll(3) == 0 => {
                client.restart();
                // They were on the screen.
                notices[who] = Notices::default();
            }
            // The answer got lost.
            22 if matches!(client.request, Some(Request::Answered(_))) => client.request = None,
            23 if walk.dice.roll(12) == 0 => {
                let is_archived = walk.dice.roll(2) == 0;
                server.archive_project(OWN, is_archived);
            }
            23 if has_backups && walk.dice.roll(8) == 0 => {
                if walk.dice.roll(2) == 0 {
                    backup = server.clone();
                } else {
                    server = backup.clone();
                    let number = u8::try_from(step % 250).expect("small");
                    server.epoch = Epoch::from_bytes([number + 2; 16]);
                    clients.iter_mut().for_each(Client::cut);
                }
            }
            // Not every computer knows the time.
            24 if walk.dice.roll(3) == 0 => {
                let days = i64::try_from(walk.dice.roll(80)).expect("small") - 40;
                at(days * 1440);
                client.act(|it| it.post(chat(GENERAL), &walk.text()));
            }
            25 if walk.dice.roll(2) == 0 => switch(client),
            26 if walk.dice.roll(6) == 0 => {
                client.cut();
                client.load(&server);
            }
            _ => {}
        }
    }
    for client in &mut clients {
        if !client.root.is_on_server() {
            assert!(client.root.switch_workspace(client.replica.workspace()));
        }
        client.notice();
        client.save();
        client.cut();
    }
    for _ in 0..2 {
        for client in &mut clients {
            client.settle(&mut server);
        }
    }
    let all: Vec<_> = clients.iter().collect();
    assert_converged(&server, &all);
    if !has_backups {
        promises.check(&server, &clients);
    }
    clients.iter().map(|client| client.refused.len()).sum()
}

/// Says which walk it was, because a seed is all it takes to see it again.
fn walks(seeds: std::ops::Range<u64>, steps: u32, has_backups: bool) {
    let (mut refused, count) = (0, seeds.clone().count());
    for seed in seeds {
        let walked = std::panic::catch_unwind(|| walk(seed, steps, has_backups));
        refused += walked.unwrap_or_else(|_| panic!("the walk with seed {seed} went wrong"));
    }
    // Or the walks avoid what is hard.
    assert!(refused > count / 4, "only {refused} refusals");
}

#[test]
fn any_order_of_events_ends_the_same_for_everyone() {
    walks(0..20, 400, false);
}

#[test]
fn also_if_the_server_goes_back_to_a_backup() {
    walks(1000..1010, 500, true);
}
