//! Teams, messages that wait, and what a member sets up for themselves, against
//! a server that follows sections 56 and 58 to 61 of the contract.

mod drafts;
mod later;
mod reach;
mod sidebar;
mod taking;
mod walk;

use std::fmt::Write;

use inupm_protocol::{Command, RefusalReason};

use super::{
    at,
    client::{Client, chat},
    server::{DEWI, GENERAL, LUNCH, MONEY, RANI, STORE, Server},
};
use crate::{DraftPlace, Moment, SendPlace, Shelf, Workspace, views::Scope};

impl Client {
    /// What one person sees of all this, the same on all of their devices.
    fn own(&self) -> String {
        let data = &self.root;
        let mut out = String::new();
        let mut line = |text: String| writeln!(out, "{text}").expect("room");
        let mut teams = data.teams();
        teams.sort_by_key(|it| it.id);
        for team in teams {
            line(format!("{team:?}"));
        }
        for section in data.sections() {
            line(format!("section {:?} {}", section.id, section.name));
        }
        let sections = data.sections().iter().map(|it| Shelf::Section(it.id));
        let shelves = [Shelf::Starred, Shelf::Channels, Shelf::Chats];
        for shelf in shelves.into_iter().chain(sections) {
            let chats = data.conversations.iter();
            let mut chats: Vec<_> = chats.filter(|it| data.shelf(it) == shelf).collect();
            data.sort_rows(shelf, &mut chats);
            let rows: Vec<_> = chats.iter().map(|it| (it.id, it.mine.section)).collect();
            line(format!("{shelf:?} {:?} {rows:?}", data.row_order(shelf)));
        }
        for scope in [Scope::Mine, Scope::Project(crate::ProjectId(STORE))] {
            for view in data.views(scope) {
                line(format!("{view:?}"));
            }
        }
        for it in &data.scheduled {
            let about = (it.id, it.place, &it.text, it.at, it.problem);
            let files: Vec<_> = it.files.iter().map(|it| (it.id, &it.name)).collect();
            line(format!("{about:?} {files:?}"));
        }
        // What the server did not take is on one device alone.
        let drafts = data.drafts().filter(|it| !data.is_draft_refused(it.place));
        let mut drafts: Vec<_> = drafts.collect();
        drafts.sort_by_key(|it| format!("{:?}", it.place));
        for draft in drafts {
            line(format!("draft {:?} {}", draft.place, draft.text));
        }
        for words in &data.other_words {
            line(format!("{words:?}"));
        }
        out
    }

    fn write(&mut self, place: DraftPlace, text: &str) {
        self.act(|it| it.set_draft(place, text));
    }

    /// Writes, and turns away.
    fn leave(&mut self, place: DraftPlace, text: &str) {
        self.act(|it| {
            it.set_draft(place, text);
            it.leave_draft(place);
        });
    }

    fn words(&self, place: DraftPlace) -> &str {
        self.root.draft(place).map_or("", |it| &*it.text)
    }

    fn others(&self, place: DraftPlace) -> Vec<&str> {
        self.root.other_words(place).map(|it| &*it.text).collect()
    }

    fn reasons(&self) -> Vec<RefusalReason> {
        self.refused.iter().map(|it| it.reason).collect()
    }
}

/// One person with two devices, and another person.
fn company() -> (Server, [Client; 3]) {
    at(0);
    let mut server = Server::with_own();
    let mut all =
        [(RANI, 0), (RANI, 1), (DEWI, 0)].map(|(me, device)| Client::device(me, device, &server));
    for it in &mut all {
        it.settle(&mut server);
    }
    (server, all)
}

fn meet(server: &mut Server, clients: &mut [Client]) {
    for _ in 0..2 {
        for client in &mut *clients {
            client.settle(server);
        }
    }
    for client in clients {
        let fresh = Client::new(client.me, server);
        let (own, wanted) = (client.own(), fresh.own());
        assert!(own == wanted, "member {}\n{own}---\n{wanted}", client.me);
    }
}

const TALK: DraftPlace = DraftPlace::Chat(chat(GENERAL));

fn later(data: &Workspace, minutes: u32) -> Moment {
    data.now().plus_minutes(minutes)
}
