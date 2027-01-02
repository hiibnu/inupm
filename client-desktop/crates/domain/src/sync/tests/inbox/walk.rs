//! Three people on four devices write, read, sort, and turn things off in any
//! order that a die comes up with, while connections and applications end.

use std::collections::BTreeMap;

use inupm_protocol::Epoch;

use super::*;
use crate::{
    ApprovalDraft, ApprovalKind, Attention, DeletedMessage, DeletedTask, Due, InboxItem,
    InboxSource, MemberId, MessagePath, ReactionKind, SetupChange, TaskStatus,
    sync::tests::{client::Request, walk::Dice},
};

#[derive(Default)]
struct Notices {
    messages: Vec<DeletedMessage>,
    tasks: Vec<DeletedTask>,
    moved: Vec<Vec<InboxItem>>,
    cleared: Vec<Vec<crate::InboxId>>,
    approvals: Vec<SetupChange>,
    /// What was said aloud, by what it was about.
    told: BTreeMap<u64, usize>,
}

struct Walk {
    dice: Dice,
    texts: u32,
}

const NAMES: [&str; 8] = [
    "", "", "", "@Rani ", "@Dewi ", "@kanal ", "@gudang ", "stok ",
];

impl Walk {
    fn text(&mut self) -> String {
        self.texts += 1;
        let name = self.dice.pick(&NAMES).expect("one");
        format!("{name}kata {}", self.texts)
    }

    fn message(&mut self, data: &Workspace) -> Option<MessagePath> {
        let chat = self.dice.pick(&[GENERAL, GENERAL, MONEY])?;
        let chat = data.conversation(chat_id(chat))?;
        let texts = chat.messages.iter().filter(|it| it.event.is_none());
        let ids: Vec<_> = texts.map(|it| it.id).collect();
        Some(MessagePath {
            chat: chat.id,
            parent: None,
            id: self.dice.pick(&ids)?,
        })
    }

    fn item(&mut self, data: &Workspace) -> Option<Vec<crate::InboxId>> {
        let list = self.dice.pick(&InboxList::ALL)?;
        let row = self.dice.pick(&data.inbox_list(list))?;
        Some(row.items)
    }

    fn act(&mut self, data: &mut Workspace, notices: &mut Notices) {
        match self.dice.roll(13) {
            0..=2 => self.talk(data, notices),
            3 | 4 => self.work(data, notices),
            5..=7 => self.sort(data, notices),
            8 => self.read(data),
            10..=12 => self.approve(data, notices),
            _ => self.hush(data),
        }
    }

    fn talk(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let path = self.message(data);
        let body = self.text();
        match (self.dice.roll(9), path) {
            (0..=2, _) | (_, None) => {
                let chat = self.dice.pick(&[GENERAL, GENERAL, MONEY]).expect("one");
                if data.can_post(chat_id(chat)) {
                    data.post(chat_id(chat), &body);
                }
            }
            (3 | 4, Some(path)) => _ = data.reply(path.chat, path.id, &body),
            (5, Some(path)) => _ = data.toggle_reaction(path, &ReactionKind::Agree),
            (6, Some(path)) => _ = data.edit_message(path, &body),
            (7, Some(path)) => notices.messages.extend(data.delete_message(path)),
            _ => {
                if let Some(gone) = notices.messages.pop() {
                    data.restore_message(&gone);
                }
            }
        }
    }

    fn approve(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let ids = |some: Vec<&crate::Approval>| some.iter().map(|it| it.id).collect::<Vec<_>>();
        let mine = self.dice.pick(&ids(data.my_approvals()));
        let asked = self.dice.pick(&ids(data.approvals_for_me()));
        match (self.dice.roll(7), mine, asked) {
            (0 | 1, ..) => {
                let others = [RANI, DEWI, BUDI].map(MemberId).into_iter();
                let mut approvers: Vec<_> = others.filter(|it| *it != data.me()).collect();
                if self.dice.roll(2) == 0 {
                    approvers.reverse();
                }
                let tasks: Vec<_> = data.tasks().map(|it| it.id).collect();
                let root = self.message(data).filter(|_| self.dice.roll(2) == 0);
                let draft = ApprovalDraft {
                    kind: ApprovalKind::Document,
                    title: self.text(),
                    note: String::new(),
                    files: Vec::new(),
                    approvers,
                    is_in_order: self.dice.roll(3) > 0,
                    task: self.dice.pick(&tasks).filter(|_| self.dice.roll(3) == 0),
                    chat: Some(root.map_or((chat_id(GENERAL), None), |it| (it.chat, Some(it.id)))),
                };
                let (_, change) = data.ask_approval(draft).expect("complete");
                notices.approvals.extend(change);
            }
            (2..=4, _, Some(id)) => {
                let is_yes = self.dice.roll(4) > 0;
                let change = data.answer_approval(id, is_yes, "begitu");
                notices.approvals.extend(change);
            }
            (5, Some(id), _) => notices.approvals.extend(data.withdraw_approval(id)),
            _ => {
                if let Some(change) = notices.approvals.pop() {
                    data.undo_setup(change);
                }
            }
        }
    }

    fn work(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let ids: Vec<_> = data.tasks().map(|it| it.id).collect();
        let who = self.dice.pick(&[RANI, RANI, DEWI, BUDI]).expect("one");
        let known = self.dice.pick(&ids);
        match (self.dice.roll(9), known) {
            (0, _) | (_, None) => {
                let mut new = draft(&self.text(), STORE);
                new.owner = MemberId(who);
                data.create_task(&new);
            }
            (1, Some(id)) => _ = data.set_task_owner(id, MemberId(who)),
            (2 | 3, Some(id)) => {
                let day = data.now().day() + u32::try_from(self.dice.roll(4)).expect("small");
                data.set_task_due(id, Some(Due::on(day - 1)));
            }
            (4, Some(id)) => {
                let to = self.dice.pick(&[TaskStatus::Done, TaskStatus::InProgress]);
                data.set_task_status(id, to.expect("one"));
            }
            (5, Some(id)) => notices.tasks.extend(data.delete_task(id)),
            (6, _) => {
                if let Some(gone) = notices.tasks.pop() {
                    data.restore_task(&gone);
                }
            }
            (_, Some(id)) => _ = data.comment(id, &self.text()),
        }
    }

    fn sort(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let Some(items) = self.item(data) else {
            return;
        };
        match self.dice.roll(7) {
            0 | 1 => _ = data.set_inbox_read(items[0], self.dice.roll(3) > 0),
            2 => {
                data.set_inbox_cleared(&items, true);
                notices.cleared.push(items);
            }
            3 => {
                if let Some(items) = notices.cleared.pop() {
                    data.set_inbox_cleared(&items, false);
                }
            }
            4 => {
                let minutes = u32::try_from(self.dice.roll(200) + 1).expect("small");
                let until = data.now().plus_minutes(minutes);
                notices.moved.push(data.snooze(&items, until));
            }
            5 => notices.moved.push(data.wake_up(&items)),
            _ => {
                if let Some(before) = notices.moved.pop() {
                    data.restore_news(&before);
                }
            }
        }
    }

    fn read(&mut self, data: &mut Workspace) {
        let path = self.message(data);
        let ids: Vec<_> = data.tasks().map(|it| it.id).collect();
        match (self.dice.roll(3), path, self.dice.pick(&ids)) {
            (0, Some(path), _) => data.mark_read(path.chat),
            (1, Some(path), _) => _ = data.read_thread(path.chat, path.id),
            (_, _, Some(id)) => _ = data.read_task(id),
            _ => {}
        }
    }

    fn hush(&mut self, data: &mut Workspace) {
        let chat = chat_id(self.dice.pick(&[GENERAL, MONEY]).expect("one"));
        let minutes = u32::try_from(self.dice.roll(90) + 1).expect("small");
        let until = data.now().plus_minutes(minutes);
        let word = self.dice.pick(&["stok", "Stok", "kata", "beli"]);
        let word = word.expect("one");
        match self.dice.roll(7) {
            0 => {
                let level = self.dice.pick(&Attention::ALL).expect("one");
                data.set_attention(chat, level);
            }
            1 => _ = data.mute_until(chat, until),
            2 => _ = data.add_keyword(word),
            3 => _ = data.remove_keyword(word),
            4 => data.set_quiet(until),
            5 => _ = data.end_quiet(),
            _ => {
                let hours = crate::QuietHours::after_work();
                data.set_quiet_hours(hours.filter(|_| self.dice.roll(2) == 0));
            }
        }
    }
}

use super::chat as chat_id;

impl Notices {
    fn tell(&mut self, client: &mut Client) {
        for news in client.told().1 {
            if news.reason.is_some() {
                let about = match news.source {
                    InboxSource::Message { message, .. } => message.0,
                    InboxSource::Task(id) => id.0,
                    InboxSource::Comment(_, id) => id.0,
                    InboxSource::Approval(id) => id.0,
                    other => panic!("no server has {other:?}"),
                };
                *self.told.entry(about).or_default() += 1;
            }
        }
    }
}

fn walk(seed: u64, steps: u32) -> usize {
    let (mut server, mut clients) = company();
    server.rows_in_page = 4;
    let team = [RANI, BUDI].map(MemberId);
    clients[2]
        .act(|it| it.create_team("gudang", &team))
        .expect("free");
    clients[0].plan("Hitung stok");
    meet(&mut server, &mut clients);
    clients.iter_mut().for_each(super::super::walk::keep_little);
    let mut notices: Vec<_> = clients.iter().map(|_| Notices::default()).collect();
    let mut walk = Walk {
        dice: Dice(seed),
        texts: 0,
    };
    let mut minute = 0;
    for step in 0..steps {
        let who = walk.dice.roll(clients.len());
        let client = &mut clients[who];
        match walk.dice.roll(30) {
            0..=8 => {
                walk.act(&mut client.root, &mut notices[who]);
                client.notice();
            }
            9 => client.save_copy(),
            10 => client.save(),
            11..=13 => _ = client.send(),
            14 | 15 => client.reach(&mut server),
            16 | 17 => client.hear(),
            18 | 19 => client.stream(&server),
            20 | 21 => _ = client.receive(),
            22 => _ = client.ask(&server),
            23 if walk.dice.roll(3) == 0 => client.cut(),
            24 if client.wire.is_none() => client.reconnect(&mut server),
            25 if walk.dice.roll(3) == 0 => {
                client.restart();
                let told = std::mem::take(&mut notices[who].told);
                notices[who] = Notices {
                    told,
                    ..Notices::default()
                };
            }
            26 => {
                // Mostly minutes, and sometimes a night.
                minute += if walk.dice.roll(8) == 0 { 600 } else { 7 };
                at(minute);
                server.tick();
                for client in &mut clients {
                    client.act(Workspace::follow_clock);
                }
            }
            27 => notices[who].tell(client),
            28 => {
                let list = walk.dice.pick(&InboxList::ALL).expect("one");
                client.act(|it| it.look_at(vec![OnScreen::Inbox(list)]));
                client.act(|it| it.load_more_inbox(list));
            }
            29 if walk.dice.roll(12) == 0 => {
                let number = u8::try_from(step % 250).expect("small");
                server.epoch = Epoch::from_bytes([number + 4; 16]);
                clients.iter_mut().for_each(Client::cut);
            }
            29 if matches!(client.request, Some(Request::Answered(_))) => client.request = None,
            _ => {}
        }
    }
    for client in &mut clients {
        client.save();
        client.cut();
        client.reconnect(&mut server);
    }
    meet(&mut server, &mut clients);
    for (client, notices) in clients.iter_mut().zip(&mut notices) {
        notices.tell(client);
        assert!(client.told().1.is_empty(), "nothing is left to tell");
        for (about, count) in &notices.told {
            let raised = server.raises(client.me, *about);
            assert!(*count <= raised, "{about} was told {count} of {raised}");
        }
    }
    notices
        .iter()
        .map(|it| it.told.values().sum::<usize>())
        .sum()
}

#[test]
fn any_order_of_events_ends_like_a_fresh_start() {
    // `INUPM_WALKS=1000` looks at 300 others.
    let first = std::env::var("INUPM_WALKS").ok();
    let count = if first.is_some() { 300 } else { 5 };
    let first: u64 = first.map_or(0, |it| it.parse().expect("a number"));
    let mut told = 0;
    for seed in first..first + count {
        let walked = std::panic::catch_unwind(|| walk(seed, 400));
        told += walked.unwrap_or_else(|_| panic!("the walk with seed {seed} went wrong"));
    }
    // Or the walks avoid what is hard.
    assert!(told > 20, "only {told} notices");
}
