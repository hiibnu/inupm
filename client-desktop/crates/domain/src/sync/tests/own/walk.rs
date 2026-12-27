//! Two devices of one person, and another person, do whatever a die says, lose
//! the connection, and lose their applications.

use std::collections::BTreeMap;

use inupm_protocol::{Epoch, RecordKey};

use super::*;
use crate::{
    DeletedSection, MemberId, RowOrder, RowSpot, Scheduled, SetupChange, Team,
    sync::tests::{client::Request, walk::Dice},
    views::{Layout, Sort, ViewSetup},
};

/// What a person can still take back.
#[derive(Default)]
struct Notices {
    teams: Vec<Team>,
    sections: Vec<DeletedSection>,
    views: Vec<SetupChange>,
    scheduled: Vec<Scheduled>,
}

/// What must be somewhere at the end.
#[derive(Default)]
struct Promises {
    /// Words of drafts that nobody replaced, sent, or removed, with who wrote
    /// them. False before they are on a disk.
    words: BTreeMap<String, (usize, bool)>,
    /// Messages that waited on a disk.
    planned: BTreeMap<inupm_protocol::MessageId, usize>,
}

struct Walk {
    dice: Dice,
    texts: u32,
    promises: Promises,
}

impl Walk {
    fn text(&mut self) -> String {
        self.texts += 1;
        format!("kata {}", self.texts)
    }

    fn chat(&mut self, data: &Workspace) -> crate::ConversationId {
        let all: Vec<_> = data.conversations.iter().map(|it| it.id).collect();
        self.dice.pick(&all).expect("one")
    }

    /// A message that somebody said, to answer below it.
    fn root(&mut self, data: &Workspace) -> Option<crate::MessagePath> {
        let messages = data.conversations.iter().flat_map(|chat| {
            let said = chat.messages.iter().filter(|it| it.event.is_none());
            said.map(|it| crate::MessagePath::in_chat(chat.id, it.id))
        });
        let messages: Vec<_> = messages.collect();
        self.dice.pick(&messages)
    }

    /// Someone loses their place, or gets it back.
    fn people(&mut self, data: &mut Workspace) {
        let dewi = MemberId(DEWI);
        if self.dice.roll(2) == 0 {
            data.remove_person(chat(MONEY), dewi);
        } else {
            data.add_people(chat(MONEY), &[dewi]);
        }
    }

    fn act(&mut self, who: usize, client: &mut Client, notices: &mut Notices) {
        let data = &mut client.root;
        match self.dice.roll(12) {
            0..=3 => self.write(who, data),
            4 | 5 => self.plan(who, data, notices),
            6 => self.team(data, notices),
            7 | 8 => self.section(data, notices),
            9 => self.row(data),
            10 => self.view(data, notices),
            _ if who < 2 && self.dice.roll(3) == 0 => self.people(data),
            _ => {
                let chat = self.chat(data);
                data.set_starred(chat, self.dice.roll(2) == 0);
            }
        }
    }

    fn write(&mut self, who: usize, data: &mut Workspace) {
        let chats = [GENERAL, MONEY].map(|id| DraftPlace::Chat(chat(id)));
        let mut places = chats.to_vec();
        places.extend(data.tasks().map(|it| DraftPlace::Task(it.id)).take(1));
        places.extend(self.root(data).map(|it| DraftPlace::Thread(it.chat, it.id)));
        let place = self.dice.pick(&places).expect("one");
        let shown = data.draft(place).map(|it| it.text.to_string());
        let mut forget = |text: Option<&str>| {
            if let Some(text) = text {
                self.promises.words.remove(text);
            }
        };
        match self.dice.roll(8) {
            0 => {
                forget(shown.as_deref());
                data.discard_draft(place);
            }
            1 => {
                let DraftPlace::Chat(chat) = place else {
                    return;
                };
                if let Some(text) = shown.filter(|_| data.can_post(chat)) {
                    forget(Some(&text));
                    data.take_draft(place);
                    data.post(chat, &text);
                }
            }
            2 => {
                let other = data.other_words(place).next().cloned();
                if let Some(other) = other {
                    forget(Some(&other.text));
                    data.drop_other_words(place, other.version);
                }
            }
            3 => data.leave_drafts(),
            _ => {
                forget(shown.as_deref());
                let text = self.text();
                data.set_draft(place, &text);
                self.promises.words.insert(text, (who, false));
                if self.dice.roll(2) == 0 {
                    data.leave_draft(place);
                }
            }
        }
    }

    fn plan(&mut self, who: usize, data: &mut Workspace, notices: &mut Notices) {
        let ids: Vec<_> = data.scheduled.iter().map(|it| it.id).collect();
        let known = self.dice.pick(&ids);
        let minutes = u32::try_from(self.dice.roll(9) + 1).expect("small");
        let at = later(data, minutes);
        match (self.dice.roll(8), known) {
            (0..=2, _) | (_, None) => {
                let root = self.root(data).filter(|_| self.dice.roll(2) == 0);
                let place = match root {
                    Some(root) => SendPlace::thread(root.chat, root.id),
                    None => SendPlace::chat(self.chat(data)),
                };
                let text = self.text();
                data.schedule(place, &text, at);
            }
            (7, Some(id)) => {
                let text = data.scheduled(id).map(|it| it.text.to_string());
                if data.unschedule(id) {
                    let text = text.expect("it was there");
                    self.promises.words.insert(text, (who, false));
                }
            }
            (3, Some(id)) => _ = data.edit_scheduled(id, &self.text()),
            (4, Some(id)) => _ = data.move_scheduled(id, at),
            (5, Some(id)) => {
                notices.scheduled.extend(data.cancel_scheduled(id));
                if self.dice.roll(2) == 0
                    && let Some(gone) = notices.scheduled.pop()
                {
                    data.restore_scheduled(gone);
                }
            }
            (_, Some(id)) => _ = data.send_scheduled(id),
        }
    }

    fn team(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let ids: Vec<_> = data.teams().iter().map(|it| it.id).collect();
        let known = self.dice.pick(&ids);
        let name = self.dice.pick(&["gudang", "kirim", "kasir"]).expect("one");
        let people = [RANI, DEWI, 3].map(MemberId);
        let count = self.dice.roll(3) + 1;
        match (self.dice.roll(5), known) {
            // The die may choose a name that is taken.
            (0, _) | (_, None) => _ = data.create_team(name, &people[..count]),
            (1 | 2, Some(id)) => {
                if let Ok(before) = data.change_team(id, name, &people[..count]) {
                    notices.teams.extend(before);
                }
            }
            (3, Some(id)) => notices.teams.extend(data.delete_team(id)),
            (_, Some(_)) => {
                if let Some(before) = notices.teams.pop() {
                    data.restore_team(&before);
                }
            }
        }
    }

    fn section(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let ids: Vec<_> = data.sections().iter().map(|it| it.id).collect();
        let known = self.dice.pick(&ids);
        let name = self.dice.pick(&["Klien", "Tim", "Vendor", "klien"]);
        let name = name.expect("one");
        match (self.dice.roll(9), known) {
            (0 | 1, _) | (_, None) => _ = data.create_section(name),
            (2..=4, Some(id)) => {
                let chat = self.chat(data);
                data.move_to_section(chat, Some(id));
            }
            (5, Some(id)) => _ = data.rename_section(id, name),
            (6, Some(id)) => {
                let before = self.dice.pick(&ids);
                data.place_section(id, before);
            }
            (7, Some(id)) => notices.sections.extend(data.delete_section(id)),
            (_, Some(id)) => {
                data.set_row_order(Shelf::Section(id), RowOrder::Name);
                if let Some(gone) = notices.sections.pop() {
                    data.restore_section(gone);
                }
            }
        }
    }

    fn row(&mut self, data: &mut Workspace) {
        let (one, other) = (self.chat(data), self.chat(data));
        let place = data.conversation(other).map(|it| data.shelf(it));
        let spot = self
            .dice
            .pick(&[RowSpot::Before(other), RowSpot::After(other)]);
        data.place_row(one, place.expect("in sight"), spot.expect("one"));
    }

    fn view(&mut self, data: &mut Workspace, notices: &mut Notices) {
        let ids: Vec<_> = data.views(Scope::Mine).map(|it| it.id).collect();
        let known = self.dice.pick(&ids);
        let name = self.dice.pick(&["Pagi", "Sore"]).expect("one");
        let setup = ViewSetup {
            layout: self.dice.pick(&[Layout::List, Layout::Board]).expect("one"),
            sort: self.dice.pick(&[Sort::Due, Sort::Manual]).expect("one"),
            ..ViewSetup::first(Scope::Mine)
        };
        match (self.dice.roll(5), known) {
            (0, _) | (_, None) => _ = data.save_view(Scope::Mine, name, &setup),
            (1, Some(id)) => {
                if let Ok(change) = data.rename_view(id, name) {
                    notices.views.extend(change);
                }
            }
            (2, Some(id)) => notices.views.extend(data.update_view(id, &setup)),
            (3, Some(id)) => notices.views.extend(data.delete_view(id)),
            _ => {
                if let Some(change) = notices.views.pop() {
                    data.undo_setup(change);
                }
            }
        }
    }
}

impl Promises {
    fn note_saved(&mut self, who: usize, client: &Client) {
        for (by, is_saved) in self.words.values_mut() {
            *is_saved |= *by == who;
        }
        let commands = client.replica.queue.iter();
        for command in commands.flat_map(|it| &it.batch.commands) {
            if let Command::Schedule(new) = command {
                self.planned.insert(new.message.id, who);
            }
        }
    }

    /// Whatever was written since the last file is gone with the application.
    fn note_killed(&mut self, who: usize) {
        self.words
            .retain(|_, (by, is_saved)| *by != who || *is_saved);
    }

    fn check(&self, server: &Server, clients: &[Client]) {
        for (text, (who, _)) in &self.words {
            let kept = server.drafts(clients[*who].me);
            let mut kept = kept.iter().flat_map(|it| {
                let others = it.others.iter().map(|it| &it.text);
                others.chain([&it.text])
            });
            let mut here = clients[*who].root.drafts.iter();
            let mut unsent = clients[*who].replica.unsent().iter();
            let is_there = kept.any(|it| it == text)
                || here.any(|it| *it.text == **text)
                || unsent.any(|it| it.text == *text);
            assert!(is_there, "{text} is lost");
        }
        for (id, who) in &self.planned {
            let is_there = server.knows(RecordKey::Scheduled { message: *id })
                || server.knows(RecordKey::Message { id: *id });
            let is_told = !clients[*who].refused.is_empty();
            assert!(is_there || is_told, "a planned message is lost");
        }
    }
}

fn walk(seed: u64, steps: u32) -> usize {
    let (mut server, mut clients) = company();
    clients[0].plan("Hitung stok");
    meet(&mut server, &mut clients);
    clients.iter_mut().for_each(super::super::walk::keep_little);
    let mut notices: Vec<_> = clients.iter().map(|_| Notices::default()).collect();
    let mut walk = Walk {
        dice: Dice(seed),
        texts: 0,
        promises: Promises::default(),
    };
    for step in 0..steps {
        at(i64::from(step / 8));
        let who = walk.dice.roll(clients.len());
        let client = &mut clients[who];
        match walk.dice.roll(26) {
            0..=7 => {
                walk.act(who, client, &mut notices[who]);
                if walk.dice.roll(3) > 0 {
                    client.notice();
                }
            }
            8 => {
                client.notice();
                client.save_copy();
            }
            9 | 10 => {
                client.notice();
                client.save();
                walk.promises.note_saved(who, client);
            }
            11 | 12 => _ = client.send(),
            13 | 14 => client.reach(&mut server),
            15 | 16 => client.hear(),
            17 | 18 => client.stream(&server),
            19 | 20 => _ = client.receive(),
            21 if walk.dice.roll(3) == 0 => client.cut(),
            22 if client.wire.is_none() => client.reconnect(&mut server),
            23 if walk.dice.roll(3) == 0 => {
                client.restart();
                walk.promises.note_killed(who);
                notices[who] = Notices::default();
            }
            24 => server.work_off(),
            25 if walk.dice.roll(12) == 0 => {
                // It was moved to another computer, and kept everything.
                let number = u8::try_from(step % 250).expect("small");
                server.epoch = Epoch::from_bytes([number + 2; 16]);
                clients.iter_mut().for_each(Client::cut);
            }
            25 if matches!(client.request, Some(Request::Answered(_))) => client.request = None,
            _ => {}
        }
    }
    for client in &mut clients {
        client.act(Workspace::leave_drafts);
        client.save();
        client.cut();
        client.reconnect(&mut server);
    }
    meet(&mut server, &mut clients);
    walk.promises.check(&server, &clients);
    clients.iter().map(|it| it.refused.len()).sum()
}

#[test]
fn any_order_of_events_ends_the_same_on_all_devices() {
    // `INUPM_WALKS=1000` looks at 300 others.
    let first = std::env::var("INUPM_WALKS").ok();
    let count = if first.is_some() { 300 } else { 12 };
    let first: u64 = first.map_or(0, |it| it.parse().expect("a number"));
    let mut refused = 0;
    for seed in first..first + count {
        let walked = std::panic::catch_unwind(|| walk(seed, 400));
        refused += walked.unwrap_or_else(|_| panic!("the walk with seed {seed} went wrong"));
    }
    // Or the walks avoid what is hard.
    assert!(refused > 5, "only {refused} refusals");
}
