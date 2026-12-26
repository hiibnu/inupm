//! A real server on a real database, and applications that only know it through
//! HTTP and the open connection.

#![allow(dead_code, reason = "every test file uses another part")]

pub mod device;
pub mod google;
pub mod logs;
pub mod mailbox;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{ErrorKind, Write},
    net::{SocketAddr, TcpStream},
    sync::atomic::{AtomicU64, Ordering},
    thread::{self, JoinHandle},
    time::Duration,
};

pub use device::Device;
use inupm_protocol::{
    Access, Answer, Batch, ClientFrame, Command, CommandId, Conversation, ConversationId, Dates,
    Delivery, Epoch, GoodbyeReason, Hello, IdMint, MemberId, MessageId, NewTask, Outcome, PROTOCOL,
    Priority, Project, ProjectId, Record, RecordKey, Refusal, RefusalReason, Resume, Scope, Seq,
    ServerFrame, Snapshot, StageId, TaskField, TaskId, Timestamp, WorkspaceId, http,
};
use inupm_server::{Accounts, dev_seed, serve};
use sqlx::PgPool;
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot},
    time::{sleep, timeout},
};
use tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig};

pub const PATIENCE: Duration = Duration::from_secs(20);

static COUNT: AtomicU64 = AtomicU64::new(1);

pub fn fresh() -> u64 {
    COUNT.fetch_add(1, Ordering::Relaxed)
}

fn content_id() -> inupm_protocol::ContentId {
    // Higher than everything the server made up to now, and never the same.
    let start = 1_900_000_000_000 + i64::try_from(fresh()).unwrap();
    IdMint::default().next(Timestamp::from_unix_millis(start), 0)
}

pub fn message_id() -> MessageId {
    content_id().into()
}

pub fn task_id() -> TaskId {
    content_id().into()
}

pub fn batch(commands: Vec<Command>) -> Batch {
    let mut id = [7; 16];
    id[..8].copy_from_slice(&fresh().to_be_bytes());
    Batch {
        id: CommandId::from_bytes(id),
        commands,
    }
}

/// What a test server is configured with, invented here. The later ones count.
pub fn accounts(changed: &[(&str, &str)]) -> Accounts {
    let smtp = mailbox::smtp_url();
    let known = [
        (
            "INUPM_SECRET",
            "6b0f2c94d1e7a35882c6194ebd70f35a1746e9032bd8c57f60a41e93dc285b7f",
        ),
        ("INUPM_PUBLIC_URL", "https://inupm.example"),
        ("INUPM_SMTP_URL", &smtp),
        ("INUPM_MAIL_FROM", "inupm <hello@inupm.example>"),
    ];
    let accounts = Accounts::read(|name| {
        let mut values = known.iter().chain(changed).rev();
        let value = values.find(|(known, _)| *known == name);
        value.map(|(_, value)| (*value).to_owned())
    });
    accounts.unwrap()
}

pub struct World {
    pub pool: PgPool,
    pub address: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    server: Option<tokio::task::JoinHandle<inupm_server::Result<()>>>,
    pub rani: Person,
    pub dewi: Person,
    pub budi: Person,
    /// In another company.
    pub sari: Person,
}

impl World {
    pub async fn new(pool: PgPool) -> Self {
        Self::with(pool, &[]).await
    }

    pub async fn with(pool: PgPool, changed: &[(&str, &str)]) -> Self {
        // The pool of a test is small, and some tests hold locks in it.
        let options = (*pool.connect_options()).clone();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(12)
            .connect_with(options)
            .await
            .unwrap();
        let mut people = dev_seed(&pool).await.unwrap();
        // Every test begins with the same numbers, and all share one mailbox.
        for person in &mut people {
            let new = mailbox::address(person.name);
            let update = "UPDATE accounts SET email = lower($1) WHERE email = $2";
            let query = sqlx::query(update).bind(&new).bind(&person.email);
            query.execute(&pool).await.unwrap();
            person.email = new.to_lowercase();
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let serving = serve(listener, pool.clone(), accounts(changed), async {
            stopped.await.ok();
        });
        let server = tokio::spawn(serving);
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let person = |it: inupm_server::Seeded| Person {
            http: http.clone(),
            address,
            workspace: it.workspace,
            id: it.member,
            token: it.token,
            email: it.email,
        };
        let [rani, dewi, budi, sari] = people
            .into_iter()
            .map(person)
            .collect::<Vec<_>>()
            .try_into()
            .ok()
            .unwrap();
        Self {
            pool,
            address,
            stop: Some(stop),
            server: Some(server),
            rani,
            dewi,
            budi,
            sari,
        }
    }

    /// An application that nobody signed in to yet.
    pub fn device(&self) -> Device {
        Device::new(self.address, None)
    }

    pub async fn stop(&mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        let ended = timeout(PATIENCE, self.server.take().unwrap()).await;
        ended.expect("the server ends").unwrap().unwrap();
    }

    /// Every row of these tables as PostgreSQL writes it.
    pub async fn dump(&self, tables: &[&str]) -> String {
        let mut dump = String::new();
        for table in tables {
            let rows = format!("SELECT coalesce(string_agg(t::text, ' '), '') FROM {table} t");
            let query = sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(rows));
            dump += &query.fetch_one(&self.pool).await.unwrap();
        }
        dump
    }

    /// One statement without parameters, which must change something.
    pub async fn run(&self, sql: &'static str) {
        let done = sqlx::query(sql).execute(&self.pool).await.unwrap();
        assert!(done.rows_affected() > 0, "{sql}");
    }

    pub async fn number(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }

    pub async fn sql(&self, sql: &'static str, id: impl Into<i64>) {
        let query = sqlx::query(sql).bind(i64::from(self.rani.workspace));
        let done = query.bind(id.into()).execute(&self.pool).await.unwrap();
        assert!(done.rows_affected() > 0, "{sql}");
    }

    /// Waits until this many statements of the server wait for a lock.
    pub async fn wait_for_blocked(&self, count: i64) {
        let blocked = "
            SELECT count(*) FROM pg_stat_activity
            WHERE datname = current_database() AND wait_event_type = 'Lock'
        ";
        let wait = async {
            while sqlx::query_scalar::<_, i64>(blocked)
                .fetch_one(&self.pool)
                .await
                .unwrap()
                < count
            {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(PATIENCE, wait).await.expect("someone waits");
    }

    /// Takes the lock that every batch needs first.
    pub async fn hold(&self) -> sqlx::Transaction<'static, sqlx::Postgres> {
        let mut tx = self.pool.begin().await.unwrap();
        let lock = "SELECT seq FROM workspace_counters WHERE workspace_id = $1 FOR UPDATE";
        let query = sqlx::query(lock).bind(i64::from(self.rani.workspace));
        query.execute(&mut *tx).await.unwrap();
        tx
    }
}

#[derive(Clone)]
pub struct Person {
    http: reqwest::Client,
    address: SocketAddr,
    pub workspace: WorkspaceId,
    pub id: MemberId,
    pub token: String,
    pub email: String,
}

impl Person {
    pub fn device(&self) -> Device {
        Device::new(self.address, Some(self.token.clone()))
    }

    pub fn move_to(&mut self, address: SocketAddr) {
        self.address = address;
    }

    pub fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let url = format!("http://{}{path}", self.address);
        self.http
            .request(method, url)
            .bearer_auth(&self.token)
            .header(http::PROTOCOL_HEADER, PROTOCOL)
    }

    pub async fn get(&self, path: &str) -> (u16, String) {
        answer(self.request(reqwest::Method::GET, path)).await
    }

    pub async fn post(&self, batch: &Batch) -> (u16, String) {
        let path = http::commands(self.workspace);
        let body = serde_json::to_string(batch).unwrap();
        answer(self.request(reqwest::Method::POST, &path).body(body)).await
    }

    pub async fn send(&self, batch: &Batch) -> Answer {
        let (status, body) = self.post(batch).await;
        assert_eq!(status, 200, "{body}");
        let answer: Answer = serde_json::from_str(&body).unwrap();
        assert_eq!(answer.id, batch.id);
        answer
    }

    pub async fn try_to(&self, command: Command) -> Outcome {
        self.send(&batch(vec![command])).await.outcome
    }

    /// Does it and returns the number of the batch.
    pub async fn act(&self, command: Command) -> Seq {
        let answer = self.send(&batch(vec![command.clone()])).await;
        assert_eq!(answer.outcome, Outcome::Accepted, "{command:?}");
        answer.seq
    }

    pub async fn say(&self, conversation: ConversationId, body: &str) -> MessageId {
        let id = message_id();
        self.act(says(id, conversation, body)).await;
        id
    }

    pub async fn say_seq(&self, conversation: ConversationId) -> Seq {
        self.act(says(message_id(), conversation, "Halo")).await
    }

    pub async fn plan(&self, project: ProjectId, title: &str) -> TaskId {
        let new = new_task(project, title, self.id);
        let id = new.id;
        self.act(Command::CreateTask(new)).await;
        id
    }

    pub async fn snapshot(&self) -> Snapshot {
        let (status, body) = self.get(&http::snapshot(self.workspace)).await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    pub async fn copy(&self) -> Copy {
        Copy::new(self.snapshot().await)
    }

    pub async fn channel(&self, name: &str) -> ConversationId {
        let copy = self.copy().await;
        copy.conversations()
            .find(|it| it.name == name)
            .expect("they see it")
            .id
    }

    pub async fn project(&self, name: &str) -> ProjectId {
        let copy = self.copy().await;
        copy.projects()
            .find(|it| it.name == name)
            .expect("they see it")
            .id
    }

    pub async fn open(&self, epoch: Epoch, cursor: Seq) -> Live {
        Live::open(self, epoch, cursor).await
    }

    /// The status of the answer to a new connection, which ends right away.
    pub async fn try_open(&self) -> u16 {
        let path = http::live(self.workspace);
        let request = self.request(reqwest::Method::GET, &path);
        let request = request
            .header("connection", "upgrade")
            .header("upgrade", "websocket")
            .header("sec-websocket-version", 13)
            .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
        let answer = timeout(PATIENCE, request.send()).await.expect("in time");
        answer.unwrap().status().as_u16()
    }

    pub async fn follow(&self, copy: &Copy) -> Live {
        let mut live = self.open(copy.epoch, copy.cursor).await;
        assert_eq!(live.hello().await.resume, Resume::Continue);
        live
    }
}

async fn answer(request: reqwest::RequestBuilder) -> (u16, String) {
    let answer = timeout(PATIENCE, request.send()).await.expect("in time");
    let answer = answer.unwrap();
    (answer.status().as_u16(), answer.text().await.unwrap())
}

pub fn says(id: MessageId, conversation: ConversationId, body: &str) -> Command {
    Command::SendMessage {
        id,
        conversation,
        body: body.to_owned(),
    }
}

pub fn new_task(project: ProjectId, title: &str, owner: MemberId) -> NewTask {
    NewTask {
        id: task_id(),
        project,
        title: title.to_owned(),
        description: String::new(),
        stage: stage(project, 0),
        priority: Priority::Normal,
        owner,
        dates: Dates::default(),
        after: None,
    }
}

pub fn stage(project: ProjectId, kind: u64) -> StageId {
    StageId::new(project.get() * 10 + kind).unwrap()
}

pub fn sets(task: TaskId, to: TaskField) -> Command {
    Command::ChangeTask {
        task,
        to,
        only_if: None,
    }
}

pub fn title(value: &str) -> TaskField {
    TaskField::Title {
        value: value.to_owned(),
    }
}

pub fn refused(reason: RefusalReason) -> Outcome {
    Outcome::Refused(Refusal { command: 0, reason })
}

pub const UNAVAILABLE: RefusalReason = RefusalReason::Unavailable;
pub const INVALID: RefusalReason = RefusalReason::Invalid;

/// What an application holds, built only from what it was sent, by the rules of
/// `Delivery`.
#[derive(Clone, Debug)]
pub struct Copy {
    pub epoch: Epoch,
    pub cursor: Seq,
    pub records: BTreeMap<RecordKey, Record>,
}

impl Copy {
    pub fn new(snapshot: Snapshot) -> Self {
        let mut copy = Self {
            epoch: snapshot.epoch,
            cursor: snapshot.seq,
            records: BTreeMap::new(),
        };
        for scope in snapshot.scopes {
            for record in scope.records {
                copy.put(record);
            }
        }
        copy
    }

    fn put(&mut self, record: Record) {
        self.records.insert(record.key(), record);
    }

    pub fn apply(&mut self, delivery: Delivery) {
        assert_eq!(delivery.from, self.cursor, "nothing is missing");
        assert!(delivery.to > delivery.from);
        let mut named = BTreeSet::new();
        for scope in delivery.lost {
            self.records.retain(|_, it| it.scope() != scope);
        }
        for content in delivery.gained {
            self.records.retain(|_, it| it.scope() != content.scope);
            for record in content.records {
                assert_eq!(record.scope(), content.scope);
                assert!(named.insert(record.key()), "each record once");
                self.put(record);
            }
        }
        for key in delivery.removed {
            assert!(named.insert(key), "each record once");
            self.records.remove(&key);
        }
        for record in delivery.records {
            assert!(named.insert(record.key()), "each record once");
            self.put(record);
        }
        self.cursor = delivery.to;
    }

    pub fn conversations(&self) -> impl Iterator<Item = &Conversation> {
        self.records.values().filter_map(|it| match it {
            Record::Conversation(it) => Some(it),
            _ => None,
        })
    }

    pub fn projects(&self) -> impl Iterator<Item = &Project> {
        self.records.values().filter_map(|it| match it {
            Record::Project(it) => Some(it),
            _ => None,
        })
    }

    pub fn tasks(&self) -> Vec<&inupm_protocol::Task> {
        let tasks = self.records.values().filter_map(|it| match it {
            Record::Task(it) => Some(it),
            _ => None,
        });
        let mut tasks: Vec<_> = tasks.collect();
        tasks.sort_by_key(|it| it.rank);
        tasks
    }

    pub fn task(&self, id: TaskId) -> Option<&inupm_protocol::Task> {
        match self.records.get(&RecordKey::Task { id })? {
            Record::Task(it) => Some(it),
            _ => None,
        }
    }

    pub fn messages(&self) -> Vec<&inupm_protocol::Message> {
        let messages = self.records.values().filter_map(|it| match it {
            Record::Message(it) => Some(it),
            _ => None,
        });
        let mut messages: Vec<_> = messages.collect();
        messages.sort_by_key(|it| (it.conversation, it.position));
        messages
    }

    pub fn has(&self, scope: Scope) -> bool {
        self.records.values().any(|it| it.scope() == scope)
    }

    pub fn access(&self, id: MemberId) -> Option<Access> {
        match self.records.get(&RecordKey::Member { id })? {
            Record::Member(it) => Some(it.access),
            _ => None,
        }
    }

    /// Follows the connection until everything up to `seq` arrived.
    pub async fn follow_to(&mut self, live: &mut Live, seq: Seq) {
        while self.cursor < seq {
            let delivery = live.delivery().await;
            self.apply(delivery);
        }
    }

    /// Compares with what the server would send to someone who starts anew.
    pub async fn must_match(&self, person: &Person) {
        let truth = person.copy().await;
        assert_eq!(self.cursor, truth.cursor);
        assert_eq!(self.records, truth.records);
    }
}

/// An open connection. It reads in a thread, because the client of the desktop
/// application blocks as well.
pub struct Live {
    pub frames: mpsc::Receiver<String>,
    stream: Option<TcpStream>,
    thread: Option<JoinHandle<()>>,
    /// Everything that ever arrived, as it was written.
    pub heard: String,
}

impl Live {
    pub async fn open(person: &Person, epoch: Epoch, cursor: Seq) -> Self {
        let start = ClientFrame::Start {
            protocol: PROTOCOL,
            epoch,
            cursor,
        };
        Self::open_with(person, serde_json::to_string(&start).unwrap()).await
    }

    pub async fn open_with(person: &Person, start: String) -> Self {
        let (go, wait) = std::sync::mpsc::channel();
        go.send(()).unwrap();
        Self::open_after(person, start, wait).await
    }

    /// Is connected at once, but says its first word only when told to.
    pub async fn open_after(
        person: &Person,
        start: String,
        wait: std::sync::mpsc::Receiver<()>,
    ) -> Self {
        let url = format!("ws://{}{}", person.address, http::live(person.workspace));
        let mut request = url.into_client_request().unwrap();
        let headers = request.headers_mut();
        let bearer = format!("Bearer {}", person.token);
        headers.insert("authorization", bearer.parse().unwrap());
        headers.insert(http::PROTOCOL_HEADER, PROTOCOL.into());
        let address = person.address;
        let (opened, is_open) = oneshot::channel();
        let (sender, frames) = mpsc::channel(4);
        // What the contract asks of an application.
        let config = WebSocketConfig::default()
            .max_message_size(Some(64 << 20))
            .max_frame_size(Some(64 << 20));
        let thread = thread::spawn(move || {
            let stream = TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(PATIENCE * 3)).unwrap();
            let kept = stream.try_clone().unwrap();
            let (mut socket, _) =
                tungstenite::client::client_with_config(request, stream, Some(config)).unwrap();
            opened.send(kept).unwrap();
            if wait.recv().is_err() {
                return;
            }
            socket.send(Message::text(start)).unwrap();
            loop {
                match socket.read() {
                    Ok(Message::Text(text)) => {
                        if sender.blocking_send(text.to_string()).is_err() {
                            return;
                        }
                    }
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(error))
                        if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                    {
                        return;
                    }
                    Err(_) => return,
                }
            }
        });
        let stream = timeout(PATIENCE, is_open).await.unwrap().unwrap();
        Self {
            frames,
            stream: Some(stream),
            thread: Some(thread),
            heard: String::new(),
        }
    }

    /// Bytes that no real application would send.
    pub fn write(&mut self, bytes: &[u8]) {
        self.stream.as_mut().unwrap().write_all(bytes).unwrap();
    }

    /// `None` once the server closed.
    pub async fn frame(&mut self) -> Option<ServerFrame> {
        let frame = timeout(PATIENCE, self.frames.recv()).await;
        let frame = frame.expect("a frame in time")?;
        self.heard.push_str(&frame);
        Some(serde_json::from_str(&frame).unwrap())
    }

    pub async fn hello(&mut self) -> Hello {
        match self.frame().await {
            Some(ServerFrame::Hello(hello)) => hello,
            other => panic!("not a hello: {other:?}"),
        }
    }

    pub async fn delivery(&mut self) -> Delivery {
        match self.frame().await {
            Some(ServerFrame::Delivery(delivery)) => delivery,
            other => panic!("not a delivery: {other:?}"),
        }
    }

    pub async fn goodbye(&mut self) -> GoodbyeReason {
        match self.frame().await {
            Some(ServerFrame::Goodbye { reason }) => reason,
            other => panic!("not a goodbye: {other:?}"),
        }
    }

    pub async fn is_closed(&mut self) -> bool {
        self.frame().await.is_none()
    }
}

/// Cuts the cable: the server is not told.
impl Drop for Live {
    fn drop(&mut self) {
        self.frames.close();
        if let Some(stream) = self.stream.take() {
            // The server may have closed it already.
            stream.shutdown(std::net::Shutdown::Both).ok();
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
            && !thread::panicking()
        {
            panic!("the reader broke");
        }
    }
}
