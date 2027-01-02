//! A real server on a real database, and applications that only know it through
//! HTTP and the open connection.

#![allow(dead_code, reason = "every test file uses another part")]

pub mod approvals;
pub mod calls;
pub mod copy;
pub mod device;
pub mod docs;
pub mod files;
pub mod github;
pub mod goals;
pub mod google;
pub mod inbox;
pub mod live;
pub mod logs;
pub mod mailbox;
pub mod own;
pub mod rules;
pub mod work;

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

pub use copy::Copy;
pub use device::Device;
use inupm_protocol::{
    Answer, Batch, ChannelField, Command, CommandId, ConversationId, Dates, Emoji, Epoch, IdMint,
    Lane, Load, MemberId, MessageId, NewChannel, NewMessage, NewTask, Outcome, PROTOCOL, Priority,
    ProjectId, Refusal, RefusalReason, Resume, Seq, Snapshot, StageId, TaskField, TaskId,
    Timestamp, WorkspaceId, http, http::ErrorBody,
};
use inupm_server::{Accounts, Storage, dev_seed, serve};
pub use live::Live;
use sqlx::PgPool;
use tokio::{
    net::TcpListener,
    sync::oneshot,
    time::{sleep, timeout},
};

pub const PATIENCE: Duration = Duration::from_secs(20);

static COUNT: AtomicU64 = AtomicU64::new(1);

pub fn fresh() -> u64 {
    COUNT.fetch_add(1, Ordering::Relaxed)
}

pub fn content() -> inupm_protocol::ContentId {
    // Higher than everything the server made up to now, and never the same.
    let start = 1_900_000_000_000 + i64::try_from(fresh()).unwrap();
    IdMint::default().next(Timestamp::from_unix_millis(start), 0)
}

pub fn message_id() -> MessageId {
    content().into()
}

pub fn conversation_id() -> ConversationId {
    content().into()
}

pub fn task_id() -> TaskId {
    content().into()
}

/// Small and always the same, so that a failure can be repeated.
pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % sides
    }

    pub fn pick<T: std::marker::Copy>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.roll(from.len())])
    }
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

/// A folder for files that nobody else uses, and that is not there yet.
pub fn new_folder() -> PathBuf {
    let name = format!("files-{}-{}", std::process::id(), fresh());
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(name)
}

pub fn storage(folder: &Path, changed: &[(&str, &str)]) -> Storage {
    let storage = Storage::read(|name| {
        let changed = changed.iter().find(|(known, _)| *known == name);
        match (name, changed) {
            (_, Some((_, value))) => Some((*value).to_owned()),
            ("INUPM_FILES", None) => Some(folder.to_str().unwrap().to_owned()),
            // How full this computer is says nothing about the server.
            ("INUPM_FILES_KEEP_FREE_GB", None) => Some("0".to_owned()),
            _ => None,
        }
    });
    storage.unwrap()
}

type Serving = tokio::task::JoinHandle<inupm_server::Result<()>>;

pub struct World {
    pub pool: PgPool,
    pub address: SocketAddr,
    /// Where the files are.
    pub folder: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    server: Option<Serving>,
    changed: Vec<(String, String)>,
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
        let people = dev_seed(&pool).await.unwrap();
        Self::over(pool, people, changed).await
    }

    /// On a database that has these people already.
    pub async fn over(
        pool: PgPool,
        mut people: Vec<inupm_server::Seeded>,
        changed: &[(&str, &str)],
    ) -> Self {
        // The pool of a test is small, and some tests hold locks in it.
        let options = (*pool.connect_options()).clone();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(12)
            .connect_with(options)
            .await
            .unwrap();
        // Every test begins with the same numbers, and all share one mailbox.
        for person in &mut people {
            let new = mailbox::address(person.name);
            let update = "UPDATE accounts SET email = lower($1) WHERE email = $2";
            let query = sqlx::query(update).bind(&new).bind(&person.email);
            query.execute(&pool).await.unwrap();
            person.email = new.to_lowercase();
        }
        let folder = new_folder();
        let (address, stop, server) = Self::begin(&pool, &folder, changed).await;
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
            folder,
            stop: Some(stop),
            server: Some(server),
            changed: changed
                .iter()
                .map(|(a, b)| ((*a).into(), (*b).into()))
                .collect(),
            rani,
            dewi,
            budi,
            sari,
        }
    }

    /// For another server on the same files.
    pub fn storage(&self) -> Storage {
        storage(&self.folder, &[])
    }

    async fn begin(
        pool: &PgPool,
        folder: &Path,
        changed: &[(&str, &str)],
    ) -> (SocketAddr, oneshot::Sender<()>, Serving) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let serving = serve(
            listener,
            pool.clone(),
            accounts(changed),
            storage(folder, changed),
            async {
                stopped.await.ok();
            },
        );
        (address, stop, tokio::spawn(serving))
    }

    /// Configures the next server differently. An empty value is none.
    pub fn change(&mut self, name: &str, value: &str) {
        self.changed.push((name.to_owned(), value.to_owned()));
    }

    /// Another server on the same database. Everything in memory is gone.
    pub async fn restart(&mut self) {
        self.stop().await;
        self.server_again().await;
    }

    /// After `stop`.
    pub async fn server_again(&mut self) {
        let changed: Vec<_> = self.changed.iter().map(|(a, b)| (&**a, &**b)).collect();
        let (address, stop, server) = Self::begin(&self.pool, &self.folder, &changed).await;
        (self.stop, self.server) = (Some(stop), Some(server));
        self.address = address;
        for person in [
            &mut self.rani,
            &mut self.dewi,
            &mut self.budi,
            &mut self.sari,
        ] {
            person.move_to(address);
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

impl Drop for World {
    fn drop(&mut self) {
        // A server that still runs may be writing. What stays is only a test.
        std::fs::remove_dir_all(&self.folder).ok();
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

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The same person with the same session, somewhere else.
    pub fn in_workspace(&self, workspace: WorkspaceId, id: MemberId) -> Self {
        Self {
            workspace,
            id,
            ..self.clone()
        }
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

    /// The answer as it is written. Waits like the application if the server asks
    /// for it, which a slow computer makes it do sooner.
    pub async fn post_in_time(&self, batch: &Batch) -> String {
        let (mut status, mut body) = self.post(batch).await;
        while status == 429 {
            let error: ErrorBody = serde_json::from_str(&body).unwrap();
            sleep(Duration::from_secs(error.wait.unwrap().into())).await;
            (status, body) = self.post(batch).await;
        }
        assert_eq!(status, 200, "{body}");
        body
    }

    pub async fn send(&self, batch: &Batch) -> Answer {
        let body = self.post_in_time(batch).await;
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

    pub async fn reply(&self, conversation: ConversationId, thread: MessageId) -> MessageId {
        let id = message_id();
        let reply = Command::SendMessage(replies(id, conversation, thread));
        self.act(reply).await;
        id
    }

    pub async fn make_channel(
        &self,
        name: &str,
        is_private: bool,
        members: &[MemberId],
    ) -> ConversationId {
        let new = new_channel(name, is_private, members);
        let id = new.id;
        self.act(Command::CreateChannel(new)).await;
        id
    }

    /// Opens the conversation with these people, whoever made it.
    pub async fn start(&self, members: &[MemberId]) -> ConversationId {
        let id = conversation_id();
        let members = members.to_vec();
        let answer = self
            .send(&batch(vec![Command::StartChat { id, members }]))
            .await;
        assert_eq!(answer.outcome, Outcome::Accepted);
        answer.replaced.first().map_or(id, |it| it.to)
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

    /// With the end of the timeline of every conversation that they see, also
    /// of those that they are not in.
    pub async fn full_copy(&self) -> Copy {
        let mut copy = self.copy().await;
        let mut live = self.follow(&copy).await;
        let places: Vec<_> = copy.conversations().map(|it| it.id).collect();
        for conversation in places {
            let lane = timeline(conversation);
            copy.load(&mut live, Load::Latest { lane }).await;
        }
        copy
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

pub fn replies(id: MessageId, conversation: ConversationId, thread: MessageId) -> NewMessage {
    NewMessage {
        thread: Some(thread),
        ..NewMessage::text(id, conversation, "Balasan")
    }
}

pub fn passes_on(conversation: ConversationId, forwards: MessageId) -> NewMessage {
    NewMessage {
        forwards: Some(forwards),
        ..NewMessage::text(message_id(), conversation, "")
    }
}

pub fn new_channel(name: &str, is_private: bool, members: &[MemberId]) -> NewChannel {
    NewChannel {
        id: conversation_id(),
        name: name.to_owned(),
        description: String::new(),
        is_private,
        members: members.to_vec(),
    }
}

pub fn sets_channel(conversation: ConversationId, to: ChannelField) -> Command {
    Command::ChangeChannel {
        conversation,
        to,
        only_if: None,
    }
}

pub fn adds(conversation: ConversationId, member: MemberId) -> Command {
    Command::AddToChannel {
        conversation,
        members: vec![member],
    }
}

pub fn removes(conversation: ConversationId, member: MemberId) -> Command {
    Command::RemoveFromChannel {
        conversation,
        member,
    }
}

pub fn reacts(message: MessageId, text: &str, is_on: bool) -> Command {
    Command::React {
        message,
        emoji: Emoji::Plain {
            text: text.to_owned(),
        },
        is_on,
    }
}

pub fn thread(conversation: ConversationId, root: MessageId) -> Lane {
    Lane {
        conversation,
        thread: Some(root),
    }
}

pub fn timeline(conversation: ConversationId) -> Lane {
    Lane {
        conversation,
        thread: None,
    }
}

pub fn says(id: MessageId, conversation: ConversationId, body: &str) -> Command {
    Command::SendMessage(NewMessage::text(id, conversation, body))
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
        details: inupm_protocol::NewDetails::default(),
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
