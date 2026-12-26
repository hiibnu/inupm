//! An application without a window that looks at conversations. The wire carries
//! deliveries and pages in the order the server sent them.

use std::{collections::VecDeque, path::Path, time::UNIX_EPOCH};

use inupm_protocol as wire;
use wire::{Answer, Batch, Delivery, Load, MemberId, Outcome, Page};

use super::server::Server;
use crate::{
    Conversation, ConversationId, Message, MessageId, MessagePath, OnScreen, SavedFile, Workspace,
    mock,
    sync::{Mismatch, Refused, Replica, Step, tests::server::COMPANY},
};

#[derive(Clone, Debug)]
enum Frame {
    News(Delivery),
    Page(Page),
}

#[derive(Clone, Debug)]
enum Request {
    Sent(Batch),
    Answered(Answer),
}

#[derive(Clone, Debug, Default)]
struct Line {
    /// Asked for, and not read by the server yet.
    up: VecDeque<(u32, Load)>,
    down: VecDeque<Frame>,
}

#[derive(Clone)]
pub struct Device {
    pub me: MemberId,
    pub root: Workspace,
    pub replica: Replica,
    line: Option<Line>,
    request: Option<Request>,
    disk: (Option<Vec<u8>>, Option<Vec<u8>>),
    pub refused: Vec<Refused>,
    pub missed: Vec<MessagePath>,
    pub moved: Vec<(ConversationId, ConversationId)>,
    /// How often it asked for something.
    pub loads: usize,
    seed: u128,
}

fn files() -> &'static Path {
    Path::new("")
}

pub fn member(id: u64) -> MemberId {
    MemberId::new(id).expect("small")
}

impl Device {
    /// `seed` keeps the devices of one person apart.
    pub fn new(me: u64, seed: u128, server: &Server) -> Self {
        let company = wire::WorkspaceId::new(COMPANY).expect("an ID");
        let me = member(me);
        let mut device = Self {
            me,
            root: mock::workspace(),
            replica: Replica::new("http://127.0.0.1".into(), company, me),
            line: None,
            request: None,
            disk: (None, None),
            refused: Vec::new(),
            missed: Vec::new(),
            moved: Vec::new(),
            loads: 0,
            seed: seed << 64,
        };
        device.reload(server);
        device.show();
        // Much to copy after every step, and it has no part in this.
        device.root.parked.clear();
        device
    }

    /// The same person without anything that was here. What it did not send yet
    /// is lost.
    pub fn anew(&self, server: &Server) -> Self {
        let mut new = Self::new(self.me.get(), (self.seed >> 64) + 1000, server);
        (new.refused, new.missed) = (self.refused.clone(), self.missed.clone());
        (new.moved, new.loads) = (self.moved.clone(), self.loads);
        new
    }

    fn show(&mut self) {
        self.seed += 1;
        let bits = self
            .seed
            .wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835);
        assert!(self.root.open_shared(&self.replica));
        assert!(self.replica.attach(&mut self.root, bits.to_be_bytes()));
    }

    fn done(&mut self, step: Step) {
        self.refused.extend(step.refused);
        self.missed.extend(step.missed);
        self.moved.extend(step.moved);
        self.check();
    }

    /// Nothing on the screen is news to the copy, and the other way round.
    pub fn check(&self) {
        if self.replica.needs_snapshot() || !self.replica.is_attached(&self.root) {
            return;
        }
        let (mut root, mut replica) = (self.root.clone(), self.replica.clone());
        let queue = replica.queue.clone();
        let step = replica.notice(&mut root);
        assert_eq!(replica.queue, queue, "a step left something to find");
        assert!(!step.is_changed, "a step left something to show");
        for chat in &root.conversations {
            assert_eq!(chat.window.is_some(), root.is_on_server());
        }
    }

    pub fn act<T>(&mut self, act: impl FnOnce(&mut Workspace) -> T) -> T {
        let done = act(&mut self.root);
        let step = self.replica.notice(&mut self.root);
        self.done(step);
        done
    }

    pub fn look(&mut self, looks: Vec<OnScreen>) {
        self.act(|it| it.look_at(looks));
    }

    // The disk

    pub fn save_copy(&mut self) {
        let revision = self.replica.revision();
        self.disk.0 = Some(self.replica.to_bytes().expect("a file"));
        self.replica.saved(revision);
    }

    pub fn save_workspace(&mut self) {
        self.disk.1 = Some(self.root.snapshot(files()).to_bytes(UNIX_EPOCH, &[]));
    }

    pub fn save(&mut self) {
        self.save_copy();
        self.save_workspace();
    }

    pub fn saved_files(&self) -> Vec<u8> {
        let (copy, workspace) = &self.disk;
        let files = [copy, workspace].into_iter().flatten().flatten();
        files.copied().collect()
    }

    /// Ends the application without a word and starts it again.
    pub fn restart(&mut self) {
        self.line = None;
        self.request = None;
        if let Some(bytes) = &self.disk.1 {
            let file = SavedFile::read(bytes, files()).expect("a good file");
            self.root = file.resume(UNIX_EPOCH).0;
        } else {
            self.root = mock::workspace();
        }
        self.replica = if let Some(bytes) = &self.disk.0 {
            Replica::read(bytes).expect("a good file")
        } else {
            let company = self.replica.workspace;
            Replica::new("http://127.0.0.1".into(), company, self.me)
        };
        if self.replica.has_content() {
            self.show();
        }
        self.check();
    }

    // The network

    pub fn reload(&mut self, server: &Server) {
        let step = self
            .replica
            .load(&mut self.root, server.snapshot(self.me))
            .expect("a sound snapshot");
        self.done(step);
    }

    pub fn is_connected(&self) -> bool {
        self.line.is_some()
    }

    pub fn connect(&mut self, server: &Server) {
        if self.replica.needs_snapshot() {
            self.reload(server);
            if !self.replica.is_attached(&self.root) {
                self.show();
            }
        }
        let Some(wire::ClientFrame::Start { epoch, cursor, .. }) = self.replica.start() else {
            panic!("a copy with a snapshot can start");
        };
        let hello = server.hello(self.me, epoch, cursor);
        if self.replica.greet(&hello).is_err() {
            self.reload(server);
        }
        self.line = Some(Line::default());
    }

    pub fn cut(&mut self) {
        self.line = None;
        self.request = None;
        let step = self.replica.disconnected(&mut self.root);
        self.done(step);
    }

    /// Asks for whatever is missing, as much as may go out.
    pub fn ask(&mut self) -> bool {
        let Some(line) = &mut self.line else {
            return false;
        };
        let mut is_any = false;
        while let Some(load) = self.replica.next_load() {
            line.up.push_back(load);
            self.loads += 1;
            is_any = true;
        }
        let open = line.down.iter().filter(|it| matches!(it, Frame::Page(_)));
        assert!(line.up.len() + open.count() <= wire::limits::LOADS);
        is_any
    }

    /// A pass of the server for this connection: first what is new, then what
    /// was asked for.
    pub fn stream(&mut self, server: &Server) {
        let cursor = self.replica.cursor;
        let Some(line) = &mut self.line else {
            return;
        };
        let last = line.down.iter().rev().find_map(|frame| match frame {
            Frame::News(news) => Some(news.to),
            Frame::Page(_) => None,
        });
        let from = last.unwrap_or(cursor);
        if from < server.seq() {
            line.down
                .push_back(Frame::News(server.deliver(self.me, from)));
        }
        for _ in 0..2 {
            if let Some((request, load)) = line.up.pop_front() {
                let page = server.load(self.me, request, &load);
                line.down.push_back(Frame::Page(page));
            }
        }
    }

    pub fn receive(&mut self) -> bool {
        let frame = self.line.as_mut().and_then(|line| line.down.pop_front());
        let step = match frame {
            Some(Frame::News(news)) => self.replica.deliver(&mut self.root, news),
            Some(Frame::Page(page)) => self.replica.page(&mut self.root, page),
            None => return false,
        };
        self.done(step.expect("no gap"));
        true
    }

    pub fn send(&mut self) -> bool {
        if self.request.is_some() || self.line.is_none() {
            return false;
        }
        self.request = self.replica.next_batch().cloned().map(Request::Sent);
        self.request.is_some()
    }

    pub fn reach(&mut self, server: &mut Server) {
        if let Some(Request::Sent(batch)) = &self.request {
            self.request = Some(Request::Answered(server.take(self.me, batch)));
        }
    }

    pub fn hear(&mut self) {
        let is_answered = |it: &mut Request| matches!(it, Request::Answered(_));
        let Some(Request::Answered(answer)) = self.request.take_if(is_answered) else {
            return;
        };
        match self.replica.answer(&mut self.root, &answer) {
            Ok(step) => {
                let is_refused = matches!(answer.outcome, Outcome::Refused(_));
                assert_eq!(step.refused.is_empty(), !is_refused);
                self.done(step);
            }
            Err(mismatch) => assert_eq!(mismatch, Mismatch::OtherHistory),
        }
    }

    /// Everything there is to do with a connection, until nothing is left.
    pub fn settle(&mut self, server: &mut Server) {
        if self.line.is_none() {
            self.connect(server);
        }
        for _ in 0..10_000 {
            self.save();
            self.send();
            let is_sent = self.request.is_some();
            self.reach(server);
            self.hear();
            let is_asked = self.ask();
            self.stream(server);
            let is_news = self.receive();
            if !is_sent && !is_news && !is_asked {
                assert_eq!(self.replica.waiting(), 0);
                self.save();
                return;
            }
        }
        panic!("it never ends");
    }

    // The screen

    pub fn chat(&self, id: ConversationId) -> &Conversation {
        self.root.conversation(id).expect("in sight")
    }

    pub fn message(&self, path: MessagePath) -> &Message {
        self.root.message_at(path).expect("it is there")
    }

    pub fn texts(&self, id: ConversationId) -> Vec<String> {
        let messages = self.chat(id).messages.iter();
        let texts = messages.filter(|it| it.event.is_none());
        texts.map(|it| it.body.to_string()).collect()
    }

    pub fn replies(&self, id: ConversationId, root: MessageId) -> Vec<String> {
        let root = self.root.message(id, root).expect("it is there");
        root.replies.iter().map(|it| it.body.to_string()).collect()
    }

    /// Scrolls up until nothing is above, in everything there is.
    pub fn read_everything(&mut self, server: &mut Server) {
        self.look(Vec::new());
        let ids: Vec<_> = self.root.conversations.iter().map(|it| it.id).collect();
        for id in ids {
            self.look(vec![OnScreen::Chat(id)]);
            self.settle(server);
            while self.act(|it| it.load_earlier((id, None))) {
                self.settle(server);
            }
            assert!(self.chat(id).messages_here().is_start);
        }
    }
}
