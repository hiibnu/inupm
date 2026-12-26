//! Carries files to the server, a part at a time and two files at once. What
//! should go is decided in `inupm_domain::sync`, and nothing here is needed to
//! go on after a crash. See `backend/docs/ARCHITECTURE.md`, section 24.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Cursor, Read, Seek, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::Builder,
    time::{Duration, Instant, UNIX_EPOCH},
};

use gpui_kit::{Context, Task};
use inupm_domain::{
    FileSource, UploadProblem, is_pasted_name,
    sync::{Replica, Upload},
};
use inupm_protocol::{
    Done, FileId, PROTOCOL, WorkspaceId,
    files::{self, FileState, PART, PART_HASH, part_size},
    http::PROTOCOL_HEADER,
};
use ureq::{Agent, SendBody};

use super::{
    Failure, Phase, Remote, Stop,
    line::dice,
    mailbox::{Sender, mailbox},
    network::{Place, agent, bearer, begin_upload, read},
    pause::Pauses,
};

const AT_ONCE: usize = 2;
/// For one part, and for a wire that takes nothing.
const PART_TIME: Duration = Duration::from_mins(10);
const STUCK: Duration = Duration::from_mins(1);
/// How often somebody hears how far a part is.
const TELL: Duration = Duration::from_millis(250);
const LARGEST_ANSWER: u64 = 1024 * 1024;

/// What a thread says about its file.
enum Told {
    State(FileState),
    Sent(u64),
    End(Problem),
}

#[derive(Clone, Copy)]
enum Problem {
    OfFile(UploadProblem),
    OfServer(Failure),
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Changed => Self::OfFile(UploadProblem::Changed),
            Failure::NoRoom => Self::OfFile(UploadProblem::NoRoom),
            Failure::Malformed => Self::OfFile(UploadProblem::Refused),
            other => Self::OfServer(other),
        }
    }
}

/// One file on its way. The thread ends when this goes.
struct Carrying {
    is_over: Arc<AtomicBool>,
    /// How many parts the server did not have when it said so last.
    missing: Option<usize>,
    _listening: Task<()>,
}

impl Drop for Carrying {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub struct Uploads {
    carrying: HashMap<FileId, Carrying>,
    seeing: Option<Task<()>>,
    pauses: Pauses,
    resting: Option<Task<()>>,
}

impl Uploads {
    /// Something answers again, so nobody has to wait any longer.
    pub fn wake(&mut self) {
        self.pauses.reset();
        self.resting = None;
    }
}

/// When a file was changed last and how large it is. What was pasted is known
/// by its content, and its time says only when it was last needed.
fn stamp(source: &FileSource) -> Result<(u64, u64), UploadProblem> {
    let path = match source {
        FileSource::Path(path) => path,
        FileSource::Bytes(bytes) => return Ok((0, bytes.len() as u64)),
        FileSource::Server { .. } => return Err(UploadProblem::Refused),
    };
    let facts = fs::metadata(path).map_err(|_| UploadProblem::Missing)?;
    if !facts.is_file() {
        return Err(UploadProblem::Missing);
    }
    let size = facts.len();
    let name = path.file_name().and_then(|it| it.to_str());
    if name.is_some_and(|it| is_pasted_name(it, size)) {
        return Ok((0, size));
    }
    // A disk without times still has sizes.
    let time = facts.modified().ok();
    let time = time.and_then(|it| it.duration_since(UNIX_EPOCH).ok());
    let millis = time.map_or(0, |it| u64::try_from(it.as_millis()).unwrap_or(0));
    Ok((millis, size))
}

fn read_part(upload: &Upload, number: u32) -> Result<Arc<[u8]>, UploadProblem> {
    let size = part_size(upload.size, number).ok_or(UploadProblem::Refused)?;
    let size = usize::try_from(size).map_err(|_| UploadProblem::Refused)?;
    let start = u64::from(number) * PART;
    match &upload.source {
        FileSource::Bytes(bytes) => {
            let start = usize::try_from(start).map_err(|_| UploadProblem::Refused)?;
            let part = bytes.get(start..start + size);
            part.map(Into::into).ok_or(UploadProblem::Changed)
        }
        FileSource::Path(path) => {
            let mut bytes = vec![0; size];
            let mut fill = || {
                let mut file = File::open(path)?;
                file.seek(SeekFrom::Start(start))?;
                file.read_exact(&mut bytes)
            };
            fill().map_err(|error: io::Error| match error.kind() {
                io::ErrorKind::UnexpectedEof => UploadProblem::Changed,
                _ => UploadProblem::Missing,
            })?;
            Ok(bytes.into())
        }
        FileSource::Server { .. } => Err(UploadProblem::Refused),
    }
}

/// Counts what the wire takes, and stops when nobody wants it any more.
struct Counted<'a> {
    bytes: Cursor<Arc<[u8]>>,
    before: u64,
    said: Instant,
    tell: &'a Sender<Told>,
    is_over: &'a AtomicBool,
}

impl Read for Counted<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.is_over.load(Ordering::Acquire) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        let count = self.bytes.read(into)?;
        if self.said.elapsed() >= TELL {
            self.said = Instant::now();
            let sent = self.before + self.bytes.position();
            if !self.tell.send(Told::Sent(sent)) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
        }
        Ok(count)
    }
}

/// All of one file that the server does not have.
fn carry(
    agent: &Agent,
    place: &Place,
    workspace: WorkspaceId,
    upload: &Upload,
    tell: &Sender<Told>,
    is_over: &AtomicBool,
) -> Result<(), Problem> {
    let mut state = begin_upload(agent, place, workspace, &upload.announced())?;
    loop {
        let next = state.missing.first().copied();
        if !tell.send(Told::State(state.clone())) || is_over.load(Ordering::Acquire) {
            return Ok(());
        }
        let Some(number) = next else {
            return Ok(());
        };
        let known = Ok((upload.stamp.unwrap_or(0), upload.size));
        let is_known = |now: Result<_, _>| match now {
            Err(problem) => Err(Problem::OfFile(problem)),
            now if now == known => Ok(()),
            _ => Err(Problem::OfFile(UploadProblem::Changed)),
        };
        is_known(stamp(&upload.source))?;
        let bytes = read_part(upload, number).map_err(Problem::OfFile)?;
        // It may have changed while it was read.
        is_known(stamp(&upload.source))?;
        let missing = state.missing.iter();
        let missing = missing.filter_map(|it| part_size(upload.size, *it));
        let mut body = Counted {
            before: upload.size.saturating_sub(missing.sum()),
            said: Instant::now(),
            tell,
            is_over,
            bytes: Cursor::new(bytes.clone()),
        };
        let request = agent
            .put(
                place
                    .address
                    .request(&files::part(workspace, upload.id, number)),
            )
            .header("authorization", bearer(&place.session))
            .header(PROTOCOL_HEADER, PROTOCOL.to_string())
            .header(PART_HASH, super::sha256::sha256(&bytes))
            .header("content-type", "application/octet-stream")
            .header("content-length", bytes.len().to_string());
        let request = request.config().timeout_global(Some(PART_TIME));
        let request = request.timeout_per_write(Some(STUCK)).build();
        let answer = request.send(SendBody::from_reader(&mut body));
        let before = state.missing.len();
        state = read(answer, LARGEST_ANSWER)?;
        if state.missing.len() >= before {
            // It would never end.
            return Err(Failure::Failing.into());
        }
    }
}

impl Remote {
    /// Whether changes and files of a copy may go out now.
    fn may_send(&self, copy: &Replica) -> bool {
        let is_open = self
            .replica
            .as_ref()
            .is_some_and(|it| std::ptr::eq(it, copy));
        match self.phase {
            Phase::Live(_) => is_open || self.is_member(copy),
            Phase::Stopped(Stop::Unavailable) => !is_open && self.is_member(copy),
            _ => false,
        }
    }

    /// Looks what has to be carried now, and stops what nobody needs any more.
    pub(super) fn move_files(&mut self, cx: &mut Context<Self>) {
        self.drop_uploads(cx);
        self.see_files(cx);
        let mut wanted = Vec::new();
        for copy in self.replica.iter().chain(&self.others) {
            if self.may_send(copy) {
                let whose = copy.id_on_server();
                wanted.extend(copy.uploads().into_iter().map(|it| (whose, it)));
            }
        }
        let carrying = &mut self.uploads.carrying;
        carrying.retain(|id, _| wanted.iter().any(|(_, it)| it.id == *id));
        if self.uploads.resting.is_some() {
            return;
        }
        for (whose, upload) in wanted {
            if self.uploads.carrying.len() >= AT_ONCE {
                return;
            }
            if !self.uploads.carrying.contains_key(&upload.id) {
                self.carry(whose, upload, cx);
            }
        }
    }

    /// Files that nobody looked at since they were chosen.
    fn see_files(&mut self, cx: &mut Context<Self>) {
        if self.uploads.seeing.is_some() {
            return;
        }
        let copies = self.replica.iter().chain(&self.others);
        let unseen: Vec<_> = copies.flat_map(Replica::unseen_files).collect();
        if unseen.is_empty() {
            return;
        }
        let looking = cx.background_executor().spawn(async move {
            let seen = unseen.into_iter().map(|it| (it.id, stamp(&it.source)));
            seen.collect::<Vec<_>>()
        });
        self.uploads.seeing = Some(cx.spawn(async move |this, cx| {
            let seen = looking.await;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                for (id, seen) in seen {
                    let whose = this.whose(id);
                    // It cannot fail, because nothing comes from the server.
                    _ = this.step_in(whose, cx, |replica, data| {
                        Ok(match seen {
                            Ok((time, size)) => replica.note_stamp(data, id, time, size),
                            Err(problem) => replica.note_problem(data, id, problem),
                        })
                    });
                }
                this.uploads.seeing = None;
                this.move_files(cx);
            });
        }));
    }

    /// The place among the others of the copy that a file belongs to.
    fn whose(&self, id: FileId) -> Option<usize> {
        self.others.iter().position(|it| it.has_upload(id))
    }

    fn carry(&mut self, whose: WorkspaceId, upload: Upload, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let place = Place {
            address: self.address.clone(),
            session,
        };
        let id = upload.id;
        let is_over = Arc::new(AtomicBool::new(false));
        let (tell, mut told) = mailbox(4);
        let run = {
            let is_over = is_over.clone();
            move || {
                let end = carry(&agent(), &place, whose, &upload, &tell, &is_over);
                if let Err(problem) = end {
                    // False means that nobody wants to know any more.
                    _ = tell.send(Told::End(problem));
                }
            }
        };
        if Builder::new().name("upload".into()).spawn(run).is_err() {
            self.rest_uploads(None, cx);
            return;
        }
        let listening = cx.spawn(async move |this, cx| {
            while let Some(told) = told.next().await {
                let heard = this.update(cx, |this, cx| this.hear_upload(id, told, cx));
                if heard.is_err() {
                    return;
                }
            }
        });
        self.uploads.carrying.insert(
            id,
            Carrying {
                is_over,
                missing: None,
                _listening: listening,
            },
        );
    }

    fn hear_upload(&mut self, id: FileId, told: Told, cx: &mut Context<Self>) {
        let Some(carrying) = self.uploads.carrying.get_mut(&id) else {
            return;
        };
        if let Told::State(state) = &told {
            // That a server answers at all does not mean that anything arrives.
            let missing = state.missing.len();
            let before = carrying.missing.replace(missing);
            if before.is_some_and(|before| missing < before) {
                self.uploads.pauses.reset();
            }
        }
        let whose = self.whose(id);
        match told {
            Told::Sent(sent) => {
                let copy = match whose {
                    Some(ix) => self.others.get_mut(ix),
                    None => self.replica.as_mut(),
                };
                if let Some(copy) = copy {
                    self.workspace.update(cx, |data, cx| {
                        if copy.note_sent(data, id, sent) {
                            cx.notify();
                        }
                    });
                }
            }
            Told::State(state) => {
                // It cannot fail, because it only takes note.
                _ = self.step_in(whose, cx, |replica, data| {
                    Ok(replica.note_state(data, &state))
                });
            }
            Told::End(problem) => self.end_upload(id, problem, cx),
        }
    }

    fn end_upload(&mut self, id: FileId, problem: Problem, cx: &mut Context<Self>) {
        self.uploads.carrying.remove(&id);
        match problem {
            Problem::OfFile(problem) => {
                let whose = self.whose(id);
                // It cannot fail, because it only takes note.
                _ = self.step_in(whose, cx, |replica, data| {
                    Ok(replica.note_problem(data, id, problem))
                });
            }
            Problem::OfServer(failure @ (Failure::SignedOut | Failure::Outdated)) => {
                self.fail(failure, cx);
            }
            Problem::OfServer(Failure::TooMany(wait)) => {
                self.rest_uploads(Some(Duration::from_secs(wait.into())), cx);
            }
            Problem::OfServer(_) => self.rest_uploads(None, cx),
        }
    }

    /// Tries again later. Nothing is lost by it, because the server says what it
    /// has.
    fn rest_uploads(&mut self, wait: Option<Duration>, cx: &mut Context<Self>) {
        let next = self.uploads.pauses.next(dice());
        let wait = wait.unwrap_or(next);
        self.uploads.resting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                this.uploads.resting = None;
                this.move_files(cx);
            });
        }));
    }

    /// The batch waits until the server has this file again.
    pub(super) fn hear_not_whole(
        &mut self,
        batch: inupm_protocol::CommandId,
        file: FileId,
        state: Result<FileState, Failure>,
        cx: &mut Context<Self>,
    ) {
        let whose = self.whose(file);
        let copy = match whose {
            Some(ix) => self.others.get_mut(ix),
            None => self.replica.as_mut(),
        };
        if let Some(copy) = copy {
            copy.stays(batch);
        }
        match state.map_err(Problem::from) {
            Ok(state) => {
                // It cannot fail, because it only takes note.
                _ = self.step_in(whose, cx, |replica, data| {
                    Ok(replica.note_state(data, &state))
                });
            }
            Err(Problem::OfFile(problem)) => {
                _ = self.step_in(whose, cx, |replica, data| {
                    Ok(replica.note_problem(data, file, problem))
                });
            }
            Err(Problem::OfServer(failure @ (Failure::SignedOut | Failure::Outdated))) => {
                self.fail(failure, cx);
            }
            Err(Problem::OfServer(_)) => self.send_later(cx),
        }
    }

    /// Tells the server once. What it does not hear of goes by itself after a
    /// day.
    fn drop_uploads(&mut self, cx: &mut Context<Self>) {
        let mut gone = Vec::new();
        for copy in self.replica.iter_mut().chain(&mut self.others) {
            let whose = copy.id_on_server();
            gone.extend(copy.take_dropped().into_iter().map(|id| (whose, id)));
        }
        for (_, id) in &gone {
            self.uploads.carrying.remove(id);
        }
        let Some(session) = self.session.filter(|_| !gone.is_empty()) else {
            return;
        };
        let asker = self.asker.clone();
        self.run_errand(cx, async move |_, _| {
            for (whose, id) in gone {
                let path = files::upload(whose, id);
                // Once is enough, whatever comes of it.
                _ = asker.delete::<Done>(&path, session).await;
            }
        });
    }
}
