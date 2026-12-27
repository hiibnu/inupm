//! Brings files of the server to this computer. Pictures stay in a folder of
//! the account, which is bounded and which signing out deletes. See
//! `backend/docs/ARCHITECTURE.md`, section 24.

use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use gpui_kit::{Context, Task};
use inupm_domain::{Attachment, FileProblem, Picture, WorkspaceId as LocalId};
use inupm_protocol::{FileId, PROTOCOL, Secret, WorkspaceId, files, http::PROTOCOL_HEADER, limits};
use inupm_ui::files::{self as ui_files, Fetched, ServerFiles};
use ureq::Agent;

use super::{
    Failure, Remote,
    address::Address,
    ask::apart,
    line::dice,
    network::{agent, bearer, refusal},
};
use crate::{APP_NAME, store};

/// For the pictures of one account.
const MOST: u64 = 500 * 1024 * 1024;
/// Requests for files at once, half of what the server allows.
const AT_ONCE: usize = 4;
/// How often a download goes on after a break before somebody is told.
const TRIES: u32 = 4;
const WHOLE: Duration = Duration::from_hours(2);
const STUCK: Duration = Duration::from_secs(75);
/// The ending of what is not whole yet.
const PIECE: &str = "part";

/// Lets a few through at a time.
#[derive(Default)]
struct Gate {
    running: Mutex<usize>,
    room: Condvar,
}

struct Pass<'a>(&'a Gate);

impl Gate {
    fn enter(&self) -> Pass<'_> {
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        let running = self.room.wait_while(running, |it| *it >= AT_ONCE);
        *running.unwrap_or_else(PoisonError::into_inner) += 1;
        Pass(self)
    }
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        let running = self.0.running.lock();
        *running.unwrap_or_else(PoisonError::into_inner) -= 1;
        self.0.room.notify_one();
    }
}

/// The folder. Everything that adds to it or takes from it holds `is_open`.
struct Folder {
    /// `None` keeps nothing, for a run without a folder for its data.
    path: Option<PathBuf>,
    is_open: Mutex<bool>,
    /// Goes up when files leave because of lost rights. What was on its way
    /// before that is not kept.
    era: AtomicU64,
}

impl Folder {
    fn lock(&self) -> MutexGuard<'_, bool> {
        self.is_open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn entries(&self) -> impl Iterator<Item = PathBuf> + use<> {
        let read = self.path.as_ref().map(fs::read_dir);
        // An error means that there is nothing yet.
        let read = read.and_then(Result::ok).into_iter().flatten();
        read.filter_map(Result::ok).map(|it| it.path())
    }

    /// Deletes what `is_gone` says, by the workspace and the file.
    fn remove(&self, is_gone: impl Fn(WorkspaceId, FileId) -> bool) {
        let _held = self.lock();
        self.era.fetch_add(1, Ordering::AcqRel);
        for path in self.entries() {
            if let Some((workspace, file)) = named(&path)
                && is_gone(workspace, file)
                && let Err(error) = fs::remove_file(&path)
            {
                eprintln!("{APP_NAME}: a picture stays in the cache: {error}");
            }
        }
    }

    /// Lets go of what was used longest ago until the rest fits.
    fn shrink(&self, most: u64) {
        let _held = self.lock();
        let files = self.entries().filter_map(|path| {
            let facts = fs::metadata(&path).ok()?;
            let used = facts.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((used, facts.len(), path))
        });
        let mut files: Vec<_> = files.collect();
        let mut size: u64 = files.iter().map(|(_, size, _)| size).sum();
        files.sort_unstable();
        for (_, bytes, path) in files {
            if size <= most {
                return;
            }
            // One that stays counts again the next time.
            if fs::remove_file(path).is_ok() {
                size -= bytes;
            }
        }
    }
}

fn name_of(workspace: WorkspaceId, file: FileId) -> String {
    format!("{workspace}-{file}")
}

fn named(path: &Path) -> Option<(WorkspaceId, FileId)> {
    let (workspace, file) = path.file_stem()?.to_str()?.split_once('-')?;
    let workspace = WorkspaceId::new(workspace.parse().ok()?)?;
    Some((workspace, FileId::new(file.parse().ok()?)?))
}

/// The files of one workspace.
struct Files {
    folder: Arc<Folder>,
    address: Address,
    /// `None` while nobody is signed in. What is here can still be seen.
    session: Option<Secret>,
    workspace: WorkspaceId,
    agent: Agent,
    gate: Arc<Gate>,
}

/// Why a request for a file ended early.
enum Break {
    /// What came so far is good, and more can be asked for.
    Pause,
    Over(FileProblem),
}

fn disk(error: io::Error) -> Break {
    drop(error);
    Break::Over(FileProblem::Unreadable)
}

fn problem_of(failure: Failure) -> Break {
    match failure {
        Failure::Unavailable | Failure::Malformed => Break::Over(FileProblem::Gone),
        Failure::SignedOut | Failure::Outdated => Break::Over(FileProblem::Offline),
        _ => Break::Pause,
    }
}

impl Files {
    fn picture(&self, id: FileId, size: u64) -> Result<Arc<[u8]>, FileProblem> {
        let place = self.folder.path.as_ref();
        let place = place.map(|it| it.join(name_of(self.workspace, id)));
        if let Some(bytes) = place.as_ref().and_then(|it| self.kept(it, size)) {
            return Ok(bytes);
        }
        let era = self.folder.era.load(Ordering::Acquire);
        let mut bytes = Vec::new();
        self.fetch(id, size, &mut bytes)?;
        let Some(place) = place else {
            return Ok(bytes.into());
        };
        let piece = place.with_extension(PIECE);
        let folder = place.parent().unwrap_or(Path::new("."));
        let is_open = self.folder.lock();
        if *is_open && self.folder.era.load(Ordering::Acquire) == era {
            // Without it the picture is only fetched again the next time.
            let kept = fs::create_dir_all(folder)
                .and_then(|()| for_me().open(&piece)?.write_all(&bytes))
                .and_then(|()| fs::rename(&piece, &place));
            if let Err(error) = kept {
                eprintln!("{APP_NAME}: a picture was not kept: {error}");
            }
        }
        drop(is_open);
        self.folder.shrink(MOST);
        Ok(bytes.into())
    }

    fn kept(&self, place: &Path, size: u64) -> Option<Arc<[u8]>> {
        let is_open = self.folder.lock();
        let bytes = fs::read(place).ok().filter(|_| *is_open)?;
        if size > 0 && bytes.len() as u64 != size {
            return None;
        }
        // An error means that it looks older than it is.
        _ = File::options()
            .write(true)
            .open(place)
            .and_then(|it| it.set_modified(SystemTime::now()));
        Some(bytes.into())
    }

    /// Beside its place first, so that nobody finds half a file there.
    fn download(&self, id: FileId, size: u64, to: &Path) -> Result<(), FileProblem> {
        let (piece, mut file) = piece_beside(to).map_err(|_| FileProblem::Unreadable)?;
        let fetched = (|| {
            self.fetch(id, size, &mut file)?;
            file.sync_all().map_err(|_| FileProblem::Unreadable)?;
            fs::rename(&piece, to).map_err(|_| FileProblem::Unreadable)
        })();
        if fetched.is_err() {
            // An error means that there is nothing to clean up.
            _ = fs::remove_file(&piece);
        }
        fetched
    }

    /// All of a file, also over a line that breaks. A `size` of 0 is not known.
    fn fetch(&self, id: FileId, size: u64, into: &mut dyn io::Write) -> Result<(), FileProblem> {
        let session = self.session.as_ref().ok_or(FileProblem::Offline)?;
        let _pass = self.gate.enter();
        let (mut have, mut tries) = (0, 0);
        loop {
            let before = have;
            match self.ask(session, id, size, &mut have, into) {
                Ok(()) => return Ok(()),
                Err(Break::Over(problem)) => return Err(problem),
                Err(Break::Pause) => {}
            }
            if !*self.folder.lock() {
                return Err(FileProblem::Offline);
            }
            // It counts anew as long as something comes.
            tries = if have > before { 1 } else { tries + 1 };
            if tries >= TRIES {
                return Err(FileProblem::Offline);
            }
            std::thread::sleep(Duration::from_millis(250) * tries);
        }
    }

    fn ask(
        &self,
        session: &Secret,
        id: FileId,
        size: u64,
        have: &mut u64,
        into: &mut dyn io::Write,
    ) -> Result<(), Break> {
        let request = self
            .agent
            .get(self.address.request(&files::file(self.workspace, id)))
            .header("authorization", bearer(session))
            .header(PROTOCOL_HEADER, PROTOCOL.to_string());
        let request = if *have > 0 {
            request.header("range", format!("bytes={have}-"))
        } else {
            request
        };
        let request = request.config().timeout_global(Some(WHOLE));
        let request = request.timeout_per_read(Some(STUCK)).build();
        let mut answer = request.call().map_err(|_| Break::Pause)?;
        let status = answer.status().as_u16();
        let is_right = if *have > 0 {
            status == 206
        } else {
            status == 200
        };
        if !is_right {
            if status == 200 {
                // The rest was asked for, and this is all of it.
                return Err(Break::Over(FileProblem::Offline));
            }
            let body = answer.body_mut().with_config().limit(64 * 1024);
            let body = body.read_to_vec().unwrap_or_default();
            return Err(problem_of(refusal(status, &body)));
        }
        let most = if size > 0 {
            size
        } else {
            limits::PICTURE_BYTES
        };
        let mut body = answer.body_mut().with_config().limit(u64::MAX).reader();
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let count = body.read(&mut buffer).map_err(|_| Break::Pause)?;
            if count == 0 {
                break;
            }
            if *have + count as u64 > most {
                return Err(Break::Over(FileProblem::Unreadable));
            }
            into.write_all(&buffer[..count]).map_err(disk)?;
            *have += count as u64;
        }
        if size > 0 && *have < size {
            return Err(Break::Pause);
        }
        Ok(())
    }
}

/// A new file next to `to`. The name of any other file stays free of it, also
/// if the same place is chosen twice at once. It is short, because the name of
/// `to` can be as long as a name may be.
fn piece_beside(to: &Path) -> io::Result<(PathBuf, File)> {
    let mut last = io::ErrorKind::AlreadyExists.into();
    for _ in 0..8 {
        let piece = to.with_file_name(format!("{:08x}.inupm-part", dice()));
        match OpenOptions::new().write(true).create_new(true).open(&piece) {
            Ok(file) => return Ok((piece, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => last = error,
            Err(error) => return Err(error),
        }
    }
    Err(last)
}

/// Nobody else on this computer may read it.
fn for_me() -> OpenOptions {
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

/// What views ask for a file.
struct Asked(Arc<Files>);

impl ServerFiles for Asked {
    fn picture(&self, file: &Attachment) -> Fetched<Arc<[u8]>> {
        let (files, size) = (self.0.clone(), file.size);
        let Some(id) = FileId::new(file.id.0) else {
            return Box::pin(async { Err(FileProblem::Gone) });
        };
        let fetched = apart("picture", move || files.picture(id, size));
        Box::pin(async move { fetched.await.unwrap_or(Err(FileProblem::Offline)) })
    }

    fn download(&self, file: &Attachment, to: &Path) -> Fetched<()> {
        let (files, size, to) = (self.0.clone(), file.size, to.to_owned());
        let Some(id) = FileId::new(file.id.0) else {
            return Box::pin(async { Err(FileProblem::Gone) });
        };
        let fetched = apart("download", move || files.download(id, size, &to));
        Box::pin(async move { fetched.await.unwrap_or(Err(FileProblem::Offline)) })
    }
}

/// The files of the open workspace.
#[derive(Default)]
pub struct Shelf {
    /// Whose it is, and whether somebody was signed in.
    whose: Option<(LocalId, bool)>,
    files: Option<Arc<Files>>,
    gate: Arc<Gate>,
    /// Photos and emoji on their way, and those that did not come.
    coming: Vec<(FileId, Task<()>)>,
    missed: HashSet<FileId>,
}

impl Shelf {
    /// Nothing gets into the folder after this.
    pub fn close(&mut self) {
        if let Some(files) = self.files.take() {
            *files.folder.lock() = false;
        }
        (self.whose, self.coming) = (None, Vec::new());
        self.missed.clear();
    }
}

impl Remote {
    /// Views ask for the files of the workspace that is open.
    pub(super) fn follow_shelf(&mut self, cx: &mut Context<Self>) {
        let open = self.replica.as_ref();
        let whose = open.map(|it| (it.workspace(), self.session.is_some()));
        if self.shelf.whose != whose {
            self.shelf.close();
            self.shelf.whose = whose;
            self.shelf.files = open.map(|copy| {
                let path = store::cache_folder(self.address.server(), self.email(), cx);
                Arc::new(Files {
                    folder: Arc::new(Folder {
                        path,
                        is_open: Mutex::new(true),
                        era: AtomicU64::new(0),
                    }),
                    address: self.address.clone(),
                    session: self.session,
                    workspace: copy.id_on_server(),
                    agent: agent(),
                    gate: self.shelf.gate.clone(),
                })
            });
            let files = self.shelf.files.clone();
            let files = files.map(|it| Arc::new(Asked(it)) as Arc<dyn ServerFiles>);
            ui_files::set_server_files(files, cx);
            // Nobody remembers what the last run left there.
            if self.replica.as_ref().is_some_and(|it| !it.needs_snapshot()) {
                self.prune_shelf(cx);
            }
        }
        self.fetch_pictures(cx);
    }

    /// Photos and emoji come by themselves, because they are everywhere.
    fn fetch_pictures(&mut self, cx: &mut Context<Self>) {
        let Some((copy, files)) = self.replica.as_ref().zip(self.shelf.files.clone()) else {
            return;
        };
        for (id, here) in copy.missing_pictures() {
            let known = &self.shelf;
            if known.coming.len() >= AT_ONCE {
                return;
            }
            let is_known = known.coming.iter().any(|(it, _)| *it == id);
            if is_known || known.missed.contains(&id) {
                continue;
            }
            let files = files.clone();
            let fetched = apart("picture", move || {
                let bytes = match here {
                    Some(path) => fs::read(path).map(Arc::from).ok(),
                    None => files.picture(id, 0).ok(),
                };
                bytes.and_then(|bytes| Picture::read(bytes).ok())
            });
            let coming = cx.spawn(async move |this, cx| {
                let picture = fetched.await.flatten();
                // An error means that the application ends.
                _ = this.update(cx, |this, cx| {
                    this.shelf.coming.retain(|(it, _)| *it != id);
                    if let Some(picture) = picture {
                        // It cannot fail, because it only takes note.
                        _ = this.step(cx, |replica, data| {
                            Ok(replica.take_picture(data, id, picture))
                        });
                    } else {
                        this.shelf.missed.insert(id);
                        this.fetch_pictures(cx);
                    }
                });
            });
            self.shelf.coming.push((id, coming));
        }
    }

    /// What did not come is asked for again.
    pub(super) fn wake_shelf(&mut self, cx: &mut Context<Self>) {
        self.shelf.missed.clear();
        ui_files::retry_pictures(cx);
        self.fetch_pictures(cx);
    }

    /// Something is out of sight now, so its files go. What is only needed for a
    /// while, such as for a result of a search, goes with it and comes again.
    pub(super) fn prune_shelf(&mut self, cx: &mut Context<Self>) {
        let Some((copy, files)) = self.replica.as_ref().zip(self.shelf.files.clone()) else {
            return;
        };
        let (named, open) = (copy.named_files(), copy.id_on_server());
        let folder = files.folder.clone();
        ui_files::forget_pictures(cx);
        self.run_errand(cx, async move |_, cx| {
            let work = move || folder.remove(|whose, id| whose == open && !named.contains(&id));
            cx.background_executor().spawn(async move { work() }).await;
        });
    }

    /// The person is not in this workspace any more.
    pub(super) fn clear_shelf(&mut self, cx: &mut Context<Self>) {
        let Some((copy, files)) = self.replica.as_ref().zip(self.shelf.files.clone()) else {
            return;
        };
        let (open, folder) = (copy.id_on_server(), files.folder.clone());
        ui_files::forget_pictures(cx);
        self.run_errand(cx, async move |_, cx| {
            let work = move || folder.remove(|whose, _| whose == open);
            cx.background_executor().spawn(async move { work() }).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_used_longest_ago_goes_first() {
        let path = std::env::temp_dir().join(format!("inupm-cache-{}", std::process::id()));
        fs::create_dir_all(&path).expect("a folder");
        let folder = Folder {
            path: Some(path.clone()),
            is_open: Mutex::new(true),
            era: AtomicU64::new(0),
        };
        for (number, age) in [(1, 30), (2, 10), (3, 20)] {
            let file = File::create(path.join(format!("7-{number}"))).expect("a file");
            file.set_len(10).expect("ten bytes");
            let time = SystemTime::now() - Duration::from_secs(age);
            file.set_modified(time).expect("a time");
        }
        let left = || {
            let mut left: Vec<_> = folder.entries().filter_map(|it| named(&it)).collect();
            left.sort_unstable();
            left.into_iter().map(|(_, id)| id.get()).collect::<Vec<_>>()
        };
        folder.shrink(25);
        assert_eq!(left(), [2, 3]);
        folder.remove(|_, file| file.get() == 3);
        assert_eq!(left(), [2]);
        fs::remove_dir_all(path).expect("removed");
    }
}
