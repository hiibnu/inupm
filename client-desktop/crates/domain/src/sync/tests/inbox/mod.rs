//! The inbox, being left alone, and what is said aloud, against a server that
//! follows sections 49 to 55 of the contract.

mod approvals;
mod notices;
mod quiet;
mod races;
mod reading;
mod table;
mod walk;

use std::fmt::Write;

use super::{
    asked, at,
    client::{Client, chat},
    draft, path,
    server::{BUDI, DEWI, GENERAL, MONEY, RANI, STORE, Server},
};
use crate::{InboxList, OnScreen, Workspace};

impl Client {
    /// Asks for everything that the inbox has.
    fn open_inbox(&mut self, server: &mut Server) {
        self.act(|it| it.look_at(InboxList::ALL.map(OnScreen::Inbox).to_vec()));
        self.settle(server);
        for list in InboxList::ALL {
            while self.act(|it| it.load_more_inbox(list)) {
                self.settle(server);
            }
        }
    }

    /// Everything about it that is the same on all devices of one person.
    fn mail(&self) -> String {
        let data = &self.root;
        let mut out = String::new();
        let mut line = |text: String| writeln!(out, "{text}").expect("room");
        for list in InboxList::ALL {
            let part = data.inbox_part(list);
            line(format!("{list:?} {} {}", part.rows, part.unread));
            for row in data.inbox_list(list) {
                let lead = format!("{:?} {:?}", row.lead, row.lead.shown_at());
                line(format!("  {} {lead} {:?}", row.is_unread, row.items));
            }
        }
        let mut chats: Vec<_> = data.conversations.iter().collect();
        chats.sort_by_key(|it| it.id);
        for it in chats {
            let about = (
                it.attention(),
                it.muted_until(),
                data.unread_mentions(it.id),
            );
            line(format!("{:?} {about:?}", it.id));
        }
        for it in &data.members {
            line(format!("{:?} {}", it.id, data.is_quiet(it.id)));
        }
        for it in asked::picture(data) {
            line(it);
        }
        let quiet = (data.quiet_until(data.me), data.quiet_hours());
        line(format!("{:?} {quiet:?}", data.keywords()));
        out
    }

    fn heard(&self) -> Vec<(crate::InboxReason, u64)> {
        let mut items: Vec<_> = self.root.inbox().collect();
        items.sort_by_key(|it| it.id);
        items.iter().map(|it| (it.reason, it.from.0)).collect()
    }

    fn unread(&self) -> usize {
        self.root.inbox_part(InboxList::All).unread
    }

    /// What it says aloud, as the application does it after every step.
    fn told(&mut self) -> (crate::Manner, Vec<crate::Arrival>) {
        self.save_copy();
        self.replica.tell(&mut self.root);
        self.check();
        (self.root.take_manner(), self.root.take_arrivals())
    }
}

/// Rani with two devices, Dewi, and Budi.
fn company() -> (Server, [Client; 4]) {
    at(0);
    let mut server = Server::with_inbox();
    let people = [(RANI, 0), (RANI, 1), (DEWI, 0), (BUDI, 0)];
    let mut all = people.map(|(me, device)| Client::device(me, device, &server));
    for it in &mut all {
        it.settle(&mut server);
    }
    meet(&mut server, &mut all);
    (server, all)
}

fn meet(server: &mut Server, clients: &mut [Client]) {
    for _ in 0..2 {
        for client in &mut *clients {
            client.settle(server);
        }
    }
    for client in clients {
        client.open_inbox(server);
        let mut fresh = Client::new(client.me, server);
        fresh.open_inbox(server);
        let (own, wanted) = (client.mail(), fresh.mail());
        assert!(own == wanted, "member {}\n{own}---\n{wanted}", client.me);
    }
}

fn no_quiet(data: &Workspace) -> bool {
    data.quiet_until(data.me).is_none()
}
