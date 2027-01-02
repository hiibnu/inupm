//! Three people write in the same few documents, lose the connection, and lose
//! their applications, in any order that a die comes up with.

use super::{
    super::{
        client::Request,
        walk::{Dice, keep_little},
    },
    *,
};
use crate::{DocCommentId, DocVersionId, TaskId};
use wire::Epoch;

const HOMES: [DocHome; 4] = [
    HOME,
    DocHome::Channel(chat(MONEY)),
    DocHome::Project(ProjectId(STORE)),
    DocHome::Project(ProjectId(OWN)),
];

/// What a person can still take back.
enum Notice {
    Doc(DocId),
    Comment(DocId, DocCommentId),
    Restored(DocId, DocVersionId),
    Task(DocId, TaskId),
}

struct Walk {
    dice: Dice,
    words: u32,
}

impl Walk {
    fn word(&mut self) -> String {
        self.words += 1;
        format!("kata{}", self.words)
    }

    /// Changes a few words or lines, as somebody who types.
    fn edit(&mut self, body: &str) -> String {
        let mut lines: Vec<_> = body.lines().map(str::to_owned).collect();
        let ix = self.dice.roll(lines.len() + 1);
        match self.dice.roll(6) {
            0 if ix < lines.len() => _ = lines.remove(ix),
            1 if lines.len() > 1 => {
                let line = lines.remove(ix.min(lines.len() - 1));
                let to = self.dice.roll(lines.len() + 1);
                lines.insert(to, line);
            }
            2 | 3 if ix < lines.len() => {
                let mut words: Vec<_> = lines[ix].split(' ').map(str::to_owned).collect();
                let at = self.dice.roll(words.len());
                words[at] = self.word();
                lines[ix] = words.join(" ");
            }
            4 if ix < lines.len() => {
                let word = self.word();
                lines[ix] = format!("{} {word}", lines[ix]);
            }
            _ => lines.insert(ix, self.word()),
        }
        lines.join("\n")
    }

    fn act(&mut self, data: &mut Workspace, notices: &mut Vec<Notice>) {
        let ids: Vec<_> = data.all_docs().iter().map(|it| it.id).collect();
        let picked = self.dice.pick(&ids);
        let Some(id) = picked.filter(|_| ids.len() > 1 || self.dice.roll(3) > 0) else {
            let home = self.dice.pick(&HOMES).expect("one");
            let title = if self.dice.roll(3) == 0 {
                String::new()
            } else {
                self.word()
            };
            data.create_doc(home, &title, "");
            return;
        };
        let doc = data.doc(id).expect("it was picked").clone();
        let comments: Vec<_> = doc.comments().map(|it| it.id).collect();
        let comment = self.dice.pick(&comments);
        match (self.dice.roll(24), comment) {
            (0..=8, _) => {
                let mut body = doc.body().to_string();
                for _ in 0..=self.dice.roll(3) {
                    body = self.edit(&body);
                }
                data.write_doc(id, doc.title(), &body);
            }
            (9, _) => _ = data.write_doc(id, &self.word(), doc.body()),
            (10 | 11, _) => {
                let count = page::parts(doc.body()).len();
                let part = (count > 0).then(|| self.dice.roll(count));
                data.comment_doc(id, part, &self.word());
            }
            (12 | 13, Some(it)) => _ = data.answer_doc_comment(id, it, &self.word()),
            (14, Some(it)) => {
                let is_resolved = self.dice.roll(2) == 0;
                data.resolve_doc_comment(id, it, is_resolved);
            }
            (15, Some(it)) => {
                if data.delete_doc_comment(id, it) {
                    notices.push(Notice::Comment(id, it));
                }
            }
            (16, _) => {
                if data.delete_doc(id) {
                    notices.push(Notice::Doc(id));
                }
            }
            (17, _) => {
                let old: Vec<_> = doc.versions().map(|it| it.id).collect();
                let version = self.dice.pick(&old).expect("one");
                let made = data.restore_version(id, version);
                notices.extend(made.map(|it| Notice::Restored(id, it)));
            }
            // A link that comes into sight again shows only once its message changes.
            (18, _) if doc.home != DocHome::Channel(chat(MONEY)) => {
                let to = crate::Destination::Conversation(chat(GENERAL));
                data.share_doc(id, to, "");
            }
            (19 | 20, _) => {
                let count = page::parts(doc.body()).len();
                if let Some(task) = data.create_task(&draft("Dari baris", STORE))
                    && data.note_task_in_doc(id, self.dice.roll(count), task)
                {
                    notices.push(Notice::Task(id, task));
                }
            }
            _ => {
                if !notices.is_empty() {
                    let ix = self.dice.roll(notices.len());
                    undo(data, &notices.swap_remove(ix));
                }
            }
        }
    }
}

fn undo(data: &mut Workspace, notice: &Notice) {
    _ = match *notice {
        Notice::Doc(id) => data.return_doc(id),
        Notice::Comment(id, comment) => data.return_doc_comment(id, comment),
        Notice::Restored(id, version) => data.undo_restore(id, version),
        Notice::Task(id, task) => data.forget_task_in_doc(id, task),
    };
}

fn walk(seed: u64, steps: usize, has_backups: bool) {
    at(0);
    let mut server = Server::with_docs();
    let people = [(RANI, 0), (DEWI, 0), (BUDI, 0), (RANI, 1)];
    let mut all = people.map(|(me, device)| Client::device(me, device, &server));
    let mut notices: Vec<Vec<Notice>> = people.iter().map(|_| Vec::new()).collect();
    let mut walk = Walk {
        dice: Dice(seed),
        words: 0,
    };
    let mut minute = 0;
    let mut backup = server.clone();
    all.iter_mut().for_each(keep_little);
    for step in 0..steps {
        minute += i64::try_from(walk.dice.roll(8)).expect("small");
        at(minute);
        let who = walk.dice.roll(all.len());
        let client = &mut all[who];
        match walk.dice.roll(36) {
            0..=11 => client.act(|it| walk.act(it, &mut notices[who])),
            // Two things in one step.
            12 => client.act(|it| {
                walk.act(it, &mut notices[who]);
                walk.act(it, &mut notices[who]);
            }),
            13 => client.save(),
            14 => client.save_copy(),
            15 => {
                client.save();
                client.restart();
                notices[who].clear();
            }
            16 => client.cut(),
            17 | 18 if client.wire.is_none() => client.reconnect(&mut server),
            19 | 20 => {
                client.save();
                client.send();
            }
            21 | 22 => client.reach(&mut server),
            23 | 24 => client.hear(),
            25 | 26 => client.stream(&server),
            27 | 28 => _ = client.receive(),
            29 => {
                let ids: Vec<_> = client.root.all_docs().iter().map(|it| it.id).collect();
                let id = walk.dice.pick(&ids);
                client.act(|it| it.look_at(id.map(OnScreen::DocHistory).into_iter().collect()));
            }
            30 => _ = client.ask(&server),
            // Something else comes before the change is noticed.
            31 | 32 => walk.act(&mut client.root, &mut notices[who]),
            33 if client.me == RANI => client.act(|it| {
                let (money, dewi) = (chat(MONEY), MemberId(DEWI));
                if it.remove_person(money, dewi).is_none() {
                    it.add_people(money, &[dewi]);
                }
            }),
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
fn documents_end_up_the_same_for_everybody() {
    for seed in 0..15 {
        walk(seed, 300, false);
    }
}

#[test]
fn documents_end_up_the_same_after_a_backup() {
    for seed in 100..110 {
        walk(seed, 300, true);
    }
}

#[test]
#[ignore = "takes long"]
fn documents_end_up_the_same_after_many_walks() {
    for seed in 1_000..2_000 {
        walk(seed, 400, seed % 2 == 0);
    }
}
