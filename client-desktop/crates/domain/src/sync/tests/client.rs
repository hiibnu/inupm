//! An application without a window: a screen, its copy, a disk, and a wire that
//! can be cut at any moment.

use std::{collections::VecDeque, path::Path, sync::Arc, time::UNIX_EPOCH};

use inupm_protocol as wire;
use wire::{Answer, Batch, Delivery, Outcome};

use super::server::{COMPANY, Server, member};
use crate::{
    Conversation, ConversationId, MessageId, SavedFile, TaskId, Workspace, mock,
    sync::{Mismatch, Refused, Replica, Step},
};

/// A request with commands on its way.
#[derive(Clone, Debug)]
pub enum Request {
    Sent(Batch),
    /// The server is done, but nobody here knows that.
    Answered(Answer),
}

#[derive(Clone)]
pub struct Client {
    pub me: u64,
    pub root: Workspace,
    pub replica: Replica,
    pub request: Option<Request>,
    /// Deliveries on their way, if there is a connection.
    pub wire: Option<VecDeque<Delivery>>,
    /// The file of the copy and the one of the workspace.
    pub disk: (Option<Vec<u8>>, Option<Vec<u8>>),
    pub refused: Vec<Refused>,
    /// Keeps the devices of one person apart.
    device: u128,
    starts: u128,
}

fn files() -> &'static Path {
    Path::new("")
}

pub const fn chat(id: u64) -> ConversationId {
    ConversationId(id)
}

impl Client {
    /// One that never was here before, with a snapshot.
    pub fn new(me: u64, server: &Server) -> Self {
        Self::device(me, 0, server)
    }

    pub fn device(me: u64, device: u128, server: &Server) -> Self {
        let company = wire::WorkspaceId::new(COMPANY).expect("an ID");
        let mut client = Self {
            me,
            root: mock::workspace(),
            replica: Replica::new("http://127.0.0.1".into(), company, member(me)),
            request: None,
            wire: None,
            disk: (None, None),
            refused: Vec::new(),
            device,
            starts: 0,
        };
        client.load(server);
        client.show();
        client
    }

    /// Other bits for each device and each start.
    fn random(&mut self) -> [u8; 16] {
        self.starts += 1;
        let bits = (self.device << 96) + (u128::from(self.me) << 64) + self.starts;
        bits.wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835)
            .to_be_bytes()
    }

    pub fn show(&mut self) {
        assert!(self.root.open_shared(&self.replica));
        let random = self.random();
        assert!(self.replica.attach(&mut self.root, random));
    }

    /// Notes what a step told, and checks that the screen shows the copy.
    pub fn done(&mut self, step: Step) {
        self.refused.extend(step.refused);
        self.check();
    }

    /// Nothing on the screen is news to the copy, and the other way round.
    pub fn check(&self) {
        if self.replica.needs_snapshot() {
            return;
        }
        let (mut root, mut replica) = (self.root.clone(), self.replica.clone());
        let queue = replica.queue.clone();
        let step = replica.notice(&mut root);
        let found = replica.queue.iter().skip(queue.len()).map(|it| &it.batch);
        let found: Vec<_> = found.collect();
        assert!(found.is_empty(), "a step left something to find: {found:?}");
        assert_eq!(replica.queue, queue, "a step changed the queue");
        assert!(!step.is_changed, "a step left something to show");
        self.save_whole();
    }

    /// The workspace file opens again. Otherwise the next start would show the
    /// sample.
    fn save_whole(&self) {
        let data = &self.root;
        let mut order = data.task_order.clone();
        order.sort_unstable();
        assert!(order.array_windows().all(|[a, b]| a != b), "a task twice");
        let is_placed = |id| order.binary_search(id).is_ok();
        assert!(data.tasks.keys().all(is_placed), "a task without a place");
    }

    /// Someone did something, and the workspace says that it changed.
    pub fn act<T>(&mut self, act: impl FnOnce(&mut Workspace) -> T) -> T {
        let done = act(&mut self.root);
        self.notice();
        done
    }

    pub fn notice(&mut self) {
        let step = self.replica.notice(&mut self.root);
        self.done(step);
    }

    pub fn save(&mut self) {
        self.save_copy();
        self.save_workspace();
    }

    pub fn save_copy(&mut self) {
        let revision = self.replica.revision();
        self.disk.0 = Some(self.replica.to_bytes().expect("a file"));
        self.replica.saved(revision);
    }

    /// The whole of it, with the other workspaces.
    pub fn save_workspace(&mut self) {
        self.disk.1 = Some(self.root.snapshot(files()).to_bytes(UNIX_EPOCH, &[]));
    }

    /// Ends the application without a word and starts it again.
    pub fn restart(&mut self) {
        self.request = None;
        self.wire = None;
        self.root = match &self.disk.1 {
            Some(bytes) => {
                let file = SavedFile::read(bytes, files());
                file.expect("a good file").resume(UNIX_EPOCH).0
            }
            None => mock::workspace(),
        };
        self.replica = match &self.disk.0 {
            Some(bytes) => Replica::read(bytes).expect("a good file"),
            None => Replica::new(
                Arc::clone(self.replica.server()),
                self.replica.workspace,
                self.replica.me,
            ),
        };
        if self.replica.has_content() {
            self.show();
        }
        self.check();
    }

    // The network

    pub fn load(&mut self, server: &Server) {
        let all = server.snapshot(self.me);
        let step = self.replica.load(&mut self.root, all);
        let step = step.expect("a sound snapshot");
        self.done(step);
    }

    /// Connects, with a snapshot if the server wants that.
    pub fn connect(&mut self, server: &Server) {
        if self.replica.needs_snapshot() {
            self.load(server);
            self.show_first();
        }
        let Some(wire::ClientFrame::Start { epoch, cursor, .. }) = self.replica.start() else {
            panic!("a copy with a snapshot can start");
        };
        let hello = server.hello(self.me, epoch, cursor);
        if self.replica.greet(&hello).is_err() {
            self.load(server);
        }
        self.wire = Some(VecDeque::new());
    }

    /// As the application does it: before a snapshot, whatever may have arrived
    /// is settled.
    pub fn reconnect(&mut self, server: &mut Server) {
        let is_known = || {
            let start = self.replica.start()?;
            let wire::ClientFrame::Start { epoch, cursor, .. } = start else {
                return None;
            };
            let hello = server.hello(self.me, epoch, cursor);
            self.replica.clone().greet(&hello).ok()
        };
        if is_known().is_none()
            && let Some(batch) = self.replica.in_doubt().cloned()
        {
            self.replica.leaves(batch.id);
            let answer = server.take(self.me, &batch);
            let step = self.replica.settle_doubt(&mut self.root, &answer);
            self.refused.extend(step.refused);
        }
        self.connect(server);
    }

    fn show_first(&mut self) {
        if !self.replica.is_attached(&self.root) {
            self.show();
        }
    }

    pub fn cut(&mut self) {
        self.wire = None;
        self.request = None;
    }

    /// The server sends what is new to a connection.
    pub fn stream(&mut self, server: &Server) {
        if let Some(wire) = &mut self.wire {
            let from = wire.back().map_or(self.replica.cursor, |last| last.to);
            if from < server.seq() {
                wire.push_back(server.deliver(self.me, from));
            }
        }
    }

    pub fn receive(&mut self) -> bool {
        let news = self.wire.as_mut().and_then(VecDeque::pop_front);
        let Some(news) = news else {
            return false;
        };
        let step = self.replica.deliver(&mut self.root, news);
        self.done(step.expect("no gap"));
        true
    }

    /// Lets the first batch go, if it may.
    pub fn send(&mut self) -> bool {
        if self.request.is_some() || self.wire.is_none() {
            return false;
        }
        let batch = self.replica.next_batch().cloned();
        if let Some(batch) = &batch {
            self.replica.leaves(batch.id);
        }
        self.request = batch.map(Request::Sent);
        self.request.is_some()
    }

    /// The server does what was sent.
    pub fn reach(&mut self, server: &mut Server) {
        if let Some(Request::Sent(batch)) = &self.request {
            self.request = Some(Request::Answered(server.take(self.me, batch)));
        }
    }

    pub fn hear(&mut self) {
        let Some(Request::Answered(answer)) = self.request.take_if(is_answered) else {
            return;
        };
        let mut queue = self.replica.queue.iter();
        let entry = queue.find(|it| it.batch.id == answer.id);
        let has_files = entry.is_some_and(|it| !it.files.is_empty());
        // Somebody else's change can make one needless that is on its way.
        let is_dropped = entry.is_none();
        match self.replica.answer(&mut self.root, &answer) {
            Ok(step) => {
                let is_refused = matches!(answer.outcome, Outcome::Refused(_));
                // The first time its files may just be gone, and are sent again.
                let is_silent = step.refused.is_empty();
                assert!(is_silent != is_refused || is_silent && (has_files || is_dropped));
                self.done(step);
            }
            Err(mismatch) => assert_eq!(mismatch, Mismatch::OtherHistory),
        }
    }

    /// Answers what is asked for, if the server has nothing newer. Later pages
    /// are dropped, which `talk` tests.
    pub fn ask(&mut self, server: &Server) -> bool {
        if self.wire.is_none() || self.replica.cursor != server.seq() {
            return false;
        }
        let mut is_any = false;
        while let Some((request, load)) = self.replica.next_load() {
            let page = server.page(self.me, request, &load);
            let step = self.replica.page(&mut self.root, page);
            self.done(step.expect("no gap"));
            is_any = true;
        }
        is_any
    }

    /// Sends the files that wait.
    pub fn upload(&mut self, server: &mut Server) {
        for file in self.replica.unseen_files() {
            let step = self
                .replica
                .note_stamp(&mut self.root, file.id, 7, file.size);
            self.done(step);
        }
        self.save_copy();
        for file in self.replica.uploads() {
            let sent = wire::files::File {
                id: file.id,
                name: file.name.clone(),
                size: file.size,
                picture: None,
            };
            server.has_upload(self.me, sent);
            let state = wire::files::FileState {
                id: file.id,
                missing: Vec::new(),
            };
            let step = self.replica.note_state(&mut self.root, &state);
            self.done(step);
        }
    }

    /// Everything there is to do with a connection, until nothing is left.
    pub fn settle(&mut self, server: &mut Server) {
        if self.wire.is_none() {
            self.connect(server);
        }
        for _ in 0..10_000 {
            self.save();
            self.upload(server);
            let is_behind = self.replica.cursor < server.seq();
            let is_sent = !(is_behind && self.replica.wants_news_first()) && self.send();
            self.reach(server);
            self.hear();
            self.stream(server);
            let is_news = self.receive();
            let is_page = self.ask(server);
            if !is_sent && !is_news && !is_page {
                assert_eq!(self.replica.waiting(), 0);
                self.save();
                return;
            }
        }
        panic!("it never ends");
    }

    // The screen

    pub fn chat(&self, id: u64) -> &Conversation {
        self.root.conversation(chat(id)).expect("in sight")
    }

    pub fn texts(&self, chat: u64) -> Vec<String> {
        let messages = self.chat(chat).messages.iter();
        let texts = messages.filter(|it| it.event.is_none());
        texts.map(|it| it.body.to_string()).collect()
    }

    pub fn find(&self, chat: u64, body: &str) -> MessageId {
        let mut messages = self.chat(chat).messages.iter();
        let message = messages.find(|it| *it.body == *body);
        message.expect("it is there").id
    }

    pub fn titles(&self) -> Vec<String> {
        let tasks = self.root.task_order.iter();
        let tasks = tasks.filter_map(|id| self.root.task(*id));
        tasks.map(|task| task.title.to_string()).collect()
    }

    pub fn task(&self, title: &str) -> TaskId {
        let mut tasks = self.root.tasks.values();
        let task = tasks.find(|task| *task.title == *title);
        task.expect("it is there").id
    }

    /// Everything that is the same on all devices of one person, as text.
    pub fn picture(&self) -> String {
        use std::fmt::Write;

        let data = &self.root;
        let mut out = format!("{} {}\n", data.name, data.utc_offset);
        for member in data.members.iter().chain(&data.former_members) {
            let line = (member.id, &member.name, member.access);
            writeln!(out, "{line:?}").expect("room");
        }
        for project in &data.projects {
            writeln!(out, "{project:?}").expect("room");
        }
        let tasks = data.task_order.iter().filter_map(|id| data.task(*id));
        for task in tasks {
            writeln!(out, "{task:?}").expect("room");
        }
        let mut docs: Vec<_> = data.docs.iter().filter(|it| !it.is_deleted).collect();
        docs.sort_by_key(|doc| doc.id);
        for doc in docs {
            let about = (doc.id, doc.home, doc.author, doc.now());
            writeln!(out, "{about:?}").expect("room");
            for comment in doc.comments() {
                writeln!(out, "  {comment:?}").expect("room");
            }
        }
        for goal in data.living_goals() {
            writeln!(out, "{:?} {:?}", goal.id, goal.plan).expect("room");
            for news in goal.check_ins() {
                writeln!(out, "  {news:?}").expect("room");
            }
        }
        let mut rules: Vec<_> = data.rules().collect();
        rules.sort_by_key(|rule| rule.id);
        for rule in rules {
            let about = (rule.id, &rule.plan, rule.by, rule.at, rule.is_on);
            let run = (rule.runs_as, rule.last_run);
            writeln!(out, "{about:?} {run:?}").expect("room");
        }
        let mut chats: Vec<_> = data.conversations.iter().collect();
        chats.sort_by_key(|chat| chat.id);
        for chat in chats {
            let people = (&chat.members, &chat.managers, chat.first_unread);
            let about = (&chat.name, chat.is_private, chat.is_archived, chat.project);
            writeln!(out, "{:?} {people:?} {about:?}", chat.id).expect("room");
            for message in &chat.messages {
                writeln!(out, "{message:?}").expect("room");
            }
        }
        out
    }
}

fn is_answered(request: &mut Request) -> bool {
    matches!(request, Request::Answered(_))
}
