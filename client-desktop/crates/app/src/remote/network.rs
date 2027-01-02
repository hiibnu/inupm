//! The two threads that wait for the server, so that nothing else has to: one
//! for requests, and one for the open connection. They know nothing about what
//! they carry and decide nothing. The first does one thing at a time. The other
//! also says what it is told to between two things that it hears.

use std::{
    cell::Cell,
    io::{self, Read, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs as _},
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread::{Builder, JoinHandle},
    time::{Duration, Instant},
};

use inupm_protocol::{
    Answer, Batch, ClientFrame, CommandId, ErrorBody, ErrorCode, FileId, PROTOCOL, Secret,
    ServerFrame, SessionInfo, Snapshot, WorkspaceId,
    files::{self, FileState, NewFile},
    http::{self, PROTOCOL_HEADER},
};
use serde::de::DeserializeOwned;
use tungstenite::{
    HandshakeError, Message, WebSocket,
    client::IntoClientRequest as _,
    client_tls_with_config,
    http::HeaderValue,
    protocol::WebSocketConfig,
    stream::{MaybeTlsStream, NoDelay},
};
use ureq::Agent;

use super::{
    address::Address,
    mailbox::{self, Sender, mailbox},
};

const CONNECT: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(30);
/// Until a snapshot begins to come.
const SNAPSHOT: Duration = Duration::from_secs(60);
/// Until all of it is here. A workspace with many documents is large, and a link
/// can be slow.
const WHOLE_SNAPSHOT: Duration = Duration::from_mins(15);
/// The server says something at least every 20 seconds.
const SILENCE: Duration = Duration::from_secs(60);
/// For a delivery and for a snapshot, which hold a whole workspace at worst.
const LARGEST: usize = 256 * 1024 * 1024;
/// How long the thread of the connection listens before it looks for something
/// to say.
const LISTEN: Duration = Duration::from_millis(200);
/// Frames that the connection did not take yet.
const TO_SAY: usize = 16;
/// News that the interface has not looked at yet. Then the server has to wait.
const WAITING: usize = 16;

/// Why something did not come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The server can never answer this request.
    Malformed,
    SignedOut,
    Unavailable,
    Outdated,
    /// It is there already, and not the same.
    Changed,
    /// The server takes no more files.
    NoRoom,
    /// Too many of these, and how many seconds to wait.
    TooMany(u32),
    /// Something answers, but not as it should. That may be over in a moment.
    Failing,
    /// Nothing answers.
    Unreachable,
}

pub enum Request {
    Session,
    Snapshot(WorkspaceId),
    /// With the files that the batch names, which the server has to know first.
    Commands(WorkspaceId, Batch, Vec<NewFile>),
}

#[derive(Debug)]
pub enum News {
    Session(Result<SessionInfo, Failure>),
    Snapshot(WorkspaceId, Result<Snapshot, Failure>),
    Answer(CommandId, Result<Answer, Failure>),
    /// The batch did not go out, because the server does not have all of this
    /// file.
    NotWhole(CommandId, FileId, Result<FileState, Failure>),
    /// From the connection with this number.
    Frame(u64, ServerFrame),
    /// That connection is over, or never began.
    Closed(u64, Failure),
}

/// Where to ask, and as whom.
#[derive(Clone)]
pub(super) struct Place {
    pub address: Address,
    pub session: Secret,
}

/// The value of the header that opens a session.
pub(super) fn bearer(session: &Secret) -> String {
    format!("Bearer {}", session.reveal())
}

struct Join {
    number: u64,
    workspace: WorkspaceId,
    start: ClientFrame,
    /// What to say after that.
    frames: Receiver<ClientFrame>,
}

/// The connection that counts. Everything about an earlier one is ignored.
#[derive(Default)]
struct Line {
    number: u64,
    socket: Option<TcpStream>,
    frames: Option<SyncSender<ClientFrame>>,
}

type SharedLine = Arc<Mutex<Line>>;

/// Ends its threads when it goes: both notice that nobody asks any more.
pub struct Network {
    requests: SyncSender<Request>,
    joins: SyncSender<Join>,
    line: SharedLine,
    _threads: [JoinHandle<()>; 2],
}

fn lock(line: &SharedLine) -> MutexGuard<'_, Line> {
    line.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Network {
    pub fn start(
        address: &Address,
        session: Secret,
    ) -> io::Result<(Self, mailbox::Receiver<News>)> {
        let address = &Place {
            address: address.clone(),
            session,
        };
        let (news, incoming) = mailbox(WAITING);
        // One request that runs, and one that waits for a slow one before it.
        let (requests, asked) = sync_channel(2);
        let (joins, wanted) = sync_channel(2);
        let line = SharedLine::default();
        let asking = {
            let (address, news) = (address.clone(), news.clone());
            let agent = agent();
            let run = move || answer_all(&agent, &address, &asked, &news);
            Builder::new().name("server requests".into()).spawn(run)?
        };
        let listening = {
            let (address, line) = (address.clone(), line.clone());
            let run = move || join_all(&address, &wanted, &line, &news);
            Builder::new().name("server news".into()).spawn(run)?
        };
        let network = Self {
            requests,
            joins,
            line,
            _threads: [asking, listening],
        };
        Ok((network, incoming))
    }

    /// False if too much waits already.
    pub fn ask(&self, request: Request) -> bool {
        self.requests.try_send(request).is_ok()
    }

    /// Opens a connection in the place of the last one, and returns its number.
    pub fn join(&self, workspace: WorkspaceId, start: ClientFrame) -> Option<u64> {
        let number = self.cut();
        let (say, frames) = sync_channel(TO_SAY);
        let join = Join {
            number,
            workspace,
            start,
            frames,
        };
        self.joins.try_send(join).ok()?;
        lock(&self.line).frames = Some(say);
        Some(number)
    }

    /// Says something over the connection with this number. False if it is over
    /// or if too much waits already.
    pub fn say(&self, number: u64, frame: ClientFrame) -> bool {
        let line = lock(&self.line);
        let frames = line.frames.as_ref().filter(|_| line.number == number);
        frames.is_some_and(|it| it.try_send(frame).is_ok())
    }

    /// Ends the connection at once, also while it is being made.
    pub fn cut(&self) -> u64 {
        let mut line = lock(&self.line);
        line.number += 1;
        line.frames = None;
        if let Some(socket) = line.socket.take() {
            // An error means that it is over already.
            _ = socket.shutdown(Shutdown::Both);
        }
        line.number
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        self.cut();
    }
}

pub(super) fn agent() -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        // The session goes to this server and to nobody else.
        .max_redirects(0)
        .proxy(None)
        .timeout_connect(Some(CONNECT))
        .timeout_global(Some(ANSWER))
        .build()
        .new_agent()
}

fn answer_all(agent: &Agent, address: &Place, asked: &Receiver<Request>, news: &Sender<News>) {
    for request in asked {
        let found = match request {
            Request::Session => News::Session(get(agent, address, http::SESSION, (ANSWER, ANSWER))),
            Request::Snapshot(workspace) => {
                let path = http::snapshot(workspace);
                News::Snapshot(
                    workspace,
                    get(agent, address, &path, (SNAPSHOT, WHOLE_SNAPSHOT)),
                )
            }
            Request::Commands(workspace, batch, needed) => {
                let mut asked = needed.iter().map(|it| {
                    let state = begin_upload(agent, address, workspace, it);
                    (it.id, state)
                });
                let is_whole = |it: &Result<FileState, Failure>| {
                    it.as_ref().is_ok_and(|it| it.missing.is_empty())
                };
                match asked.find(|(_, state)| !is_whole(state)) {
                    Some((file, state)) => News::NotWhole(batch.id, file, state),
                    None => News::Answer(batch.id, send(agent, address, workspace, &batch)),
                }
            }
        };
        if !news.send(found) {
            return;
        }
    }
}

fn get<T: DeserializeOwned>(
    agent: &Agent,
    place: &Place,
    path: &str,
    (begins, whole): (Duration, Duration),
) -> Result<T, Failure> {
    let request = agent
        .get(place.address.request(path))
        .header("authorization", bearer(&place.session))
        .header(PROTOCOL_HEADER, PROTOCOL.to_string());
    let request = request.config().timeout_recv_response(Some(begins));
    let request = request.timeout_global(Some(whole)).build();
    read(request.call(), LARGEST as u64)
}

fn send(
    agent: &Agent,
    place: &Place,
    workspace: WorkspaceId,
    batch: &Batch,
) -> Result<Answer, Failure> {
    let request = agent
        .post(place.address.request(&http::commands(workspace)))
        .header("authorization", bearer(&place.session))
        .header(PROTOCOL_HEADER, PROTOCOL.to_string());
    read(request.send_json(batch), LARGEST as u64)
}

/// Asks for room, or how far a file is that has it already.
pub(super) fn begin_upload(
    agent: &Agent,
    place: &Place,
    workspace: WorkspaceId,
    file: &NewFile,
) -> Result<FileState, Failure> {
    let request = agent
        .post(place.address.request(&files::files(workspace)))
        .header("authorization", bearer(&place.session))
        .header(PROTOCOL_HEADER, PROTOCOL.to_string());
    read(request.send_json(file), LARGEST as u64)
}

/// Never says why, because an error can quote what was sent.
pub(super) fn read<T: DeserializeOwned>(
    answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    largest: u64,
) -> Result<T, Failure> {
    let mut answer = answer.map_err(|_| Failure::Unreachable)?;
    let status = answer.status().as_u16();
    let body = answer.body_mut().with_config().limit(largest);
    if status == 200 {
        return body.read_json().map_err(|_| Failure::Failing);
    }
    Err(refusal(status, &body.read_to_vec().unwrap_or_default()))
}

/// Whatever stands between can answer with the same numbers, so only an answer
/// in the words of the server ends anything.
pub(super) fn refusal(status: u16, body: &[u8]) -> Failure {
    let body = serde_json::from_slice::<ErrorBody>(body);
    let wait = body.as_ref().ok().and_then(|it| it.wait);
    match (status, body.map(|it| it.error)) {
        (400 | 413, Ok(ErrorCode::Malformed)) | (413, _) => Failure::Malformed,
        (401, Ok(ErrorCode::SignedOut)) => Failure::SignedOut,
        (404, Ok(ErrorCode::Unavailable)) => Failure::Unavailable,
        (426, Ok(ErrorCode::Outdated)) => Failure::Outdated,
        (409, Ok(ErrorCode::Changed)) => Failure::Changed,
        (507, Ok(ErrorCode::OverQuota | ErrorCode::NoRoom)) => Failure::NoRoom,
        (429, _) => Failure::TooMany(wait.unwrap_or(60)),
        _ => Failure::Failing,
    }
}

fn join_all(address: &Place, wanted: &Receiver<Join>, line: &SharedLine, news: &Sender<News>) {
    for join in wanted {
        let number = join.number;
        let failure = match listen(address, &join, line, news) {
            Ok(Listened::Closed) => Failure::Unreachable,
            Ok(Listened::Alone) => return,
            Err(failure) => failure,
        };
        if !news.send(News::Closed(number, failure)) {
            return;
        }
    }
}

enum Listened {
    Closed,
    /// Nobody wants to hear anything any more.
    Alone,
}

fn listen(
    address: &Place,
    join: &Join,
    line: &SharedLine,
    news: &Sender<News>,
) -> Result<Listened, Failure> {
    let heard = Rc::new(Cell::new(Instant::now()));
    let mut socket = open(address, join, line, &heard)?;
    let start = serde_json::to_string(&join.start).map_err(|_| Failure::Malformed)?;
    let sent = socket.send(Message::text(start));
    sent.map_err(|_| Failure::Unreachable)?;
    loop {
        for frame in join.frames.try_iter() {
            let frame = serde_json::to_string(&frame).map_err(|_| Failure::Malformed)?;
            let sent = socket.send(Message::text(frame));
            sent.map_err(|_| Failure::Unreachable)?;
        }
        // Reading answers the pings as well.
        let message = match socket.read() {
            Ok(message) => message,
            Err(tungstenite::Error::Io(error)) if is_pause(&error) => {
                if heard.get().elapsed() > SILENCE {
                    return Err(Failure::Unreachable);
                }
                continue;
            }
            Err(_) => return Err(Failure::Unreachable),
        };
        let Message::Text(text) = message else {
            continue;
        };
        let frame = serde_json::from_str(&text).map_err(|_| Failure::Unreachable)?;
        let is_last = matches!(frame, ServerFrame::Goodbye { .. });
        if !news.send(News::Frame(join.number, frame)) {
            return Ok(Listened::Alone);
        }
        if is_last {
            return Ok(Listened::Closed);
        }
    }
}

/// Nothing came for a moment. What came of a message so far is kept.
fn is_pause(error: &io::Error) -> bool {
    use io::ErrorKind::{TimedOut, WouldBlock};
    /// What Windows can say instead of a timeout, and the standard library has no
    /// kind for it.
    const IO_PENDING: i32 = 997;
    matches!(error.kind(), TimedOut | WouldBlock)
        || cfg!(windows) && error.raw_os_error() == Some(IO_PENDING)
}

/// Remembers when something came last, also a part of a long message.
struct Wire {
    /// One handle for everyone, because on Windows a clone of a socket does not
    /// hear of a timeout that is set on the other one.
    stream: Rc<TcpStream>,
    heard: Rc<Cell<Instant>>,
}

impl Read for Wire {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let count = (&*self.stream).read(into)?;
        self.heard.set(Instant::now());
        Ok(count)
    }
}

impl Write for Wire {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        (&*self.stream).write(from)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self.stream).flush()
    }
}

impl NoDelay for Wire {
    fn set_nodelay(&mut self, is_on: bool) -> io::Result<()> {
        TcpStream::set_nodelay(&self.stream, is_on)
    }
}

type Socket = WebSocket<MaybeTlsStream<Wire>>;

fn open(
    place: &Place,
    join: &Join,
    line: &SharedLine,
    heard: &Rc<Cell<Instant>>,
) -> Result<Socket, Failure> {
    let address = &place.address;
    let stream = reach(address).map_err(|_| Failure::Unreachable)?;
    {
        let mut line = lock(line);
        if line.number != join.number {
            return Err(Failure::Unreachable);
        }
        line.socket = stream.try_clone().ok();
    }
    let request = address.live(&http::live(join.workspace));
    let request = request.into_client_request();
    let mut request = request.map_err(|_| Failure::Unreachable)?;
    let bearer = HeaderValue::from_str(&bearer(&place.session)).map_err(|_| Failure::SignedOut)?;
    let headers = request.headers_mut();
    headers.insert("authorization", bearer);
    headers.insert(PROTOCOL_HEADER, HeaderValue::from(PROTOCOL));
    let limits = WebSocketConfig::default()
        .max_message_size(Some(LARGEST))
        // One frame is much less without this, and the server sends one frame.
        .max_frame_size(Some(LARGEST));
    let stream = Rc::new(stream);
    let wire = Wire {
        stream: Rc::clone(&stream),
        heard: Rc::clone(heard),
    };
    // Two providers are linked, one of them by LiveKit, and rustls panics if nobody
    // chooses. An error means that it is chosen already.
    _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    match client_tls_with_config(request, wire, Some(limits), None) {
        Ok((socket, _)) => {
            let is_set = stream.set_read_timeout(Some(LISTEN));
            is_set.map_err(|_| Failure::Unreachable)?;
            Ok(socket)
        }
        Err(HandshakeError::Failure(tungstenite::Error::Http(answer))) => {
            let body = answer.body().as_deref().unwrap_or_default();
            Err(refusal(answer.status().as_u16(), body))
        }
        Err(_) => Err(Failure::Unreachable),
    }
}

/// Tries every address of the host.
fn reach(address: &Address) -> io::Result<TcpStream> {
    let mut last = io::ErrorKind::NotFound.into();
    for place in address.host().to_socket_addrs()? {
        match TcpStream::connect_timeout(&place, CONNECT) {
            Ok(stream) => {
                stream.set_nodelay(true)?;
                stream.set_read_timeout(Some(SILENCE))?;
                stream.set_write_timeout(Some(ANSWER))?;
                return Ok(stream);
            }
            Err(error) => last = error,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use std::{net::TcpListener, thread};

    use super::*;

    /// Without a chosen provider rustls panics, and nobody hears that the
    /// connection never began.
    #[test]
    fn a_connection_with_tls_fails_without_a_panic() {
        let server = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = server.local_addr().expect("its address").port();
        thread::spawn(move || drop(server.accept()));
        let place = Place {
            address: Address::new(&format!("https://127.0.0.1:{port}")).expect("an address"),
            session: "0".repeat(64).try_into().expect("a session"),
        };
        let join = Join {
            number: 0,
            workspace: WorkspaceId::new(1).expect("an ID"),
            start: ClientFrame::Unknown,
            frames: sync_channel(1).1,
        };
        let heard = Rc::new(Cell::new(Instant::now()));
        let opened = open(&place, &join, &SharedLine::default(), &heard);
        assert_eq!(opened.err(), Some(Failure::Unreachable));
    }
}
