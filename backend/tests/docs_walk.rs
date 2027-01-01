//! That every application ends with the documents that the server has, whatever
//! people write, say, share, and take away at the same time, while connections
//! end and people come and go.
#![cfg(debug_assertions)]

mod common;

use std::collections::BTreeMap;

use common::{docs::*, inbox::*, *};
use inupm_domain::page::parts;
use inupm_protocol::{
    Command, ConversationId, Doc, DocCommentId, DocHome, DocId, MemberId, NewMessage, Outcome,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

const WORDS: [&str; 8] = [
    "satu",
    "dua",
    "# tiga",
    "- [ ] empat",
    "lima enam",
    "@Budi",
    "",
    "```",
];

/// One application of a person.
struct Device<'a> {
    person: &'a Person,
    dice: Dice,
    people: [MemberId; 2],
    umum: ConversationId,
    /// Whoever leaves the first does not see the second or the project.
    dalam: ConversationId,
    jalan: ConversationId,
    homes: Vec<DocHome>,
    docs: Vec<DocId>,
    comments: Vec<DocCommentId>,
}

impl Device<'_> {
    fn words(&mut self) -> String {
        let calls = ["@Rani", "@Dewi", "@Budi", "@kanal", "", ""];
        format!("Halo {}", calls[self.dice.roll(6)])
    }

    /// The text with one line more, less, elsewhere, or with other words.
    fn changed(&mut self, body: &str) -> String {
        let mut lines: Vec<_> = body.lines().map(str::to_owned).collect();
        for _ in 0..=self.dice.roll(2) {
            let word = WORDS[self.dice.roll(WORDS.len())].to_owned();
            let at = self.dice.roll(lines.len() + 1);
            if at == lines.len() {
                lines.push(word);
                continue;
            }
            match self.dice.roll(6) {
                0 | 1 => lines.insert(at, word),
                2 => lines[at] += " lagi",
                3 => lines[at] = word,
                4 => {
                    let line = lines.remove(at);
                    let to = self.dice.roll(lines.len() + 1);
                    lines.insert(to, line);
                }
                _ => drop(lines.remove(at)),
            }
        }
        lines.join("\n")
    }

    fn doc<'a>(&mut self, copy: &'a Copy) -> Option<&'a Doc> {
        let all: Vec<_> = copy.docs().collect();
        self.dice.pick(&all)
    }

    fn write(&mut self, copy: &Copy) -> Option<Command> {
        let doc = self.doc(copy)?;
        let from = text_of(&doc.now);
        let mut to = from.clone();
        to.body = self.changed(&from.body);
        if self.dice.roll(5) == 0 {
            to.title = format!("Judul {}", self.dice.roll(4));
        }
        Some(if self.dice.roll(8) == 0 {
            let number = 1 + u32::try_from(self.dice.roll(6)).unwrap();
            brings_back(doc.id, &from, &to, number)
        } else {
            writes(doc.id, &from, &to)
        })
    }

    fn manage(&mut self, copy: &Copy) -> Option<Command> {
        Some(match self.dice.roll(6) {
            0..=2 => {
                let home = self.dice.pick(&self.homes)?;
                creates_doc(doc_id(), home, "", "satu\ndua\nlima enam")
            }
            3 => {
                let doc = self.doc(copy)?.id;
                self.docs.push(doc);
                deletes_doc(doc)
            }
            4 => drops_if_blank(self.doc(copy)?.id),
            _ => Command::RestoreDoc {
                doc: self.docs.pop()?,
            },
        })
    }

    fn talk(&mut self, copy: &Copy) -> Option<Command> {
        let all: Vec<_> = copy.remarks().map(|it| it.id).collect();
        let roll = self.dice.roll(12);
        if roll < 5 {
            let doc = self.doc(copy)?;
            let lines = parts(&doc.now.body);
            let line = (!lines.is_empty()).then(|| self.dice.roll(lines.len()));
            let line = line.map(|it| passage(u32::try_from(it).unwrap(), &lines[it].text));
            let words = self.words();
            return Some(remarks(doc_comment_id(), doc.id, line, &words));
        }
        let comment = self.dice.pick(&all)?;
        Some(match roll {
            5..=7 => responds(comment, &self.words()),
            8 => resolves(comment, self.dice.roll(2) == 0),
            9 | 10 => {
                self.comments.push(comment);
                Command::DeleteDocComment { comment }
            }
            _ => Command::RestoreDocComment {
                comment: self.comments.pop()?,
            },
        })
    }

    fn chat(&mut self, copy: &Copy) -> Option<Command> {
        let messages: Vec<_> = copy.messages().iter().map(|it| it.id).collect();
        Some(match self.dice.roll(6) {
            0..=2 => {
                let doc = self.doc(copy)?.id;
                Command::SendMessage(shows(self.umum, doc))
            }
            3 => {
                let from = self.dice.pick(&messages)?;
                let new = NewMessage {
                    body: "Lihat".to_owned(),
                    ..passes_on(self.umum, from)
                };
                Command::SendMessage(new)
            }
            _ => {
                let place = if self.dice.roll(2) == 0 {
                    self.dalam
                } else {
                    self.jalan
                };
                let member = self.dice.pick(&self.people)?;
                if self.dice.roll(3) == 0 {
                    removes(place, member)
                } else {
                    adds(place, member)
                }
            }
        })
    }

    fn inbox(&mut self, copy: &Copy) -> Option<Command> {
        let all: Vec<_> = copy.items().map(|it| (it.id, it.source)).collect();
        let (id, source) = self.dice.pick(&all)?;
        let up_to = copy.cursor;
        Some(match self.dice.roll(4) {
            0 | 1 => reads(subject(source), up_to),
            2 => clears(&[id], true, up_to),
            _ => puts_off(&[id], Some(own::ahead(own::DAY)), up_to),
        })
    }

    fn anything(&mut self, copy: &Copy) -> Command {
        loop {
            let command = match self.dice.roll(12) {
                0..=4 => self.write(copy),
                5 => self.manage(copy),
                6..=8 => self.talk(copy),
                9 | 10 => self.chat(copy),
                _ => self.inbox(copy),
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
    for _ in 0..5 {
        let mut live = person.follow(&copy).await;
        for turn in 0..16 {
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
            // Often it goes on from a text that is an older one by now, and the
            // cable is cut before the last delivery arrives.
            if turn < 15 && device.dice.roll(3) == 0 {
                copy.follow_to(&mut live, answer.seq).await;
            }
        }
    }
    Ended { copy, accepted }
}

async fn everyone_ends_the_same(pool: PgPool, seed: u64) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let people = [dewi.id, budi.id];
    let dalam = rani.make_channel("dalam", true, &people).await;
    let jalan = rani.make_channel("jalan", true, &people).await;
    let kantor = rani.make_project("Kantor", "KT").await;
    world.link(jalan, kantor).await;
    world.make_guest(budi).await;
    let homes = vec![in_channel(umum), in_channel(dalam), in_project(kantor)];
    for home in &homes {
        for title in ["Satu", "Dua"] {
            rani.begin_doc(*home, title, "satu\ndua\n# tiga").await;
        }
    }
    // Asleep from the beginning to the end.
    let mut asleep = Vec::new();
    for person in [rani, dewi, budi] {
        asleep.push((person, person.inbox().await.0));
    }
    let device = |person, nth| {
        walk(Device {
            person,
            dice: Dice(seed + nth),
            people,
            umum,
            dalam,
            jalan,
            homes: homes.clone(),
            docs: Vec::new(),
            comments: Vec::new(),
        })
    };
    let ends = tokio::join!(
        device(rani, 0),
        device(dewi, 1),
        device(budi, 2),
        device(dewi, 3),
    );
    let last = rani.say_seq(umum).await;
    let mut done = BTreeMap::<String, usize>::new();
    let ends = [
        (rani, ends.0),
        (dewi, ends.1),
        (budi, ends.2),
        (dewi, ends.3),
    ];
    let mut copies = asleep;
    for (person, end) in ends {
        copies.push((person, end.copy));
        for (name, count) in end.accepted {
            *done.entry(name).or_default() += count;
        }
    }
    for (person, copy) in &mut copies {
        let mut live = person.follow(copy).await;
        copy.follow_to(&mut live, last).await;
        copy.must_match(person).await;
        for remark in copy.remarks() {
            assert!(copy.doc(remark.doc).is_some(), "none without its document");
        }
        for doc in copy.docs() {
            // What a place says is there, and a line has only living comments.
            let lines = parts(&doc.now.body).len();
            for place in &doc.places {
                assert!(usize::try_from(place.part).unwrap() < lines);
                assert_eq!(copy.remark(place.comment).unwrap().doc, doc.id);
            }
        }
    }
    let docs: Vec<_> = copies[0].1.docs().cloned().collect();
    assert_ne!(docs, []);
    for doc in docs.iter().take(5) {
        assert_eq!(rani.versions(doc.id, None).await.0[0], doc.now);
    }
    for name in [
        "write_doc",
        "create_doc",
        "comment_doc",
        "answer_doc_comment",
        "send_message",
        "read_inbox",
    ] {
        assert!(done.contains_key(name), "{name}: {done:?}");
    }
    world.counts_every_byte().await;
    let odd = "SELECT count(*) FROM doc_versions v JOIN docs d USING (workspace_id)
        WHERE d.id = v.doc_id AND v.number >= d.number";
    assert_eq!(world.number(odd).await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_application_ends_with_the_same_documents(pool: PgPool) {
    // A new one each time, so that running it again says something new.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let seed = std::env::var("SEED").map_or(seed, |it| it.parse().unwrap());
    println!("seed {seed}");
    Box::pin(everyone_ends_the_same(pool, seed)).await;
}
