//! Keeps everything between two launches: the workspaces, the preferences, and
//! what was on screen. This is the only code that touches those files.
//!
//! Without a folder everything stays in memory. The driver and the performance
//! run have none unless `INUPM_DATA` names one, so they never see the data of
//! the person at this computer. Interface tests hand over a folder of their
//! own.

mod disk;

use std::{
    env, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime},
};

use gpui_kit::{App, AppContext, Entity, Global, Task, WeakEntity};
use inupm_domain::{SavedFile, Workspace, sync::Replica};
use inupm_protocol::{MemberId, WorkspaceId};
use inupm_ui::Preferences;

use crate::{APP_NAME, remote::Remote, shell};
use disk::{ACCOUNT, Disk, Loaded, PREFERENCES, SESSION, Work};
pub use disk::{ENDING, KEYS, Lock, RUNNING, Trouble, export, read_private, write_private};

/// Names the folder to use instead of the usual one.
const FOLDER: &str = "INUPM_DATA";
/// How long after a change it is saved, together with what followed it.
const SETTLE: Duration = Duration::from_secs(1);

struct Store {
    folder: PathBuf,
    disk: Arc<Mutex<Disk>>,
    workspace: Option<Entity<Workspace>>,
    /// Has the copy of a workspace on a server.
    remote: Option<WeakEntity<Remote>>,
    session: String,
    is_workspace_changed: bool,
    /// Whether the timer runs. It never starts while nothing changes.
    is_waiting: bool,
    turn: u64,
    /// Someone was told already that saving does not work.
    has_failed: bool,
}

impl Global for Store {}

/// The lock of the folder that is opened next, if it was taken before the interface
/// started.
struct Held(Lock);

impl Global for Held {}

/// Opens the next folder with this lock. Taking another one would find it taken.
pub fn hold(lock: Lock, cx: &mut App) {
    cx.set_global(Held(lock));
}

/// What the last session left behind.
#[derive(Default)]
pub struct Left {
    pub workspace: Option<Workspace>,
    pub session: String,
    pub sent: usize,
    pub trouble: Option<Trouble>,
}

/// The folder for this run, or `None` to keep everything in memory.
pub fn folder() -> Option<PathBuf> {
    if let Some(folder) = env::var_os(FOLDER).filter(|it| !it.is_empty()) {
        return Some(folder.into());
    }
    if cfg!(any(feature = "driver", feature = "perf", test)) {
        return None;
    }
    let folder = if cfg!(target_os = "macos") {
        PathBuf::from(env::var_os("HOME")?).join("Library/Application Support")
    } else if cfg!(windows) {
        PathBuf::from(env::var_os("APPDATA")?)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                let home = PathBuf::from(env::var_os("HOME")?);
                Some(home.join(".config"))
            })?
    };
    Some(folder.join(APP_NAME))
}

/// Reads what was left in a folder, applies the preferences, and saves every
/// change of them from now on.
pub fn open(folder: &Path, cx: &mut App) -> Left {
    let lock = if cx.has_global::<Held>() {
        cx.remove_global::<Held>().0
    } else {
        Lock::take(folder)
    };
    let mut disk = Disk::with(folder, lock);
    if let Some(saved) = disk.text(PREFERENCES) {
        Preferences::change(cx, |preferences| *preferences = Preferences::decode(&saved));
    }
    let session = disk.text(SESSION).unwrap_or_default();
    let Loaded {
        workspace,
        sent,
        trouble,
    } = disk.load(SystemTime::now());
    cx.set_global(Store {
        folder: folder.to_owned(),
        disk: Arc::new(Mutex::new(disk)),
        workspace: None,
        remote: None,
        session: session.clone(),
        is_workspace_changed: false,
        is_waiting: false,
        turn: 0,
        has_failed: false,
    });
    cx.observe_global::<Preferences>(wait).detach();
    cx.on_app_quit(|cx| {
        shell::finish_windows(cx);
        save_last(cx);
        async {}
    })
    .detach();
    Left {
        workspace,
        session,
        sent,
        trouble,
    }
}

/// Saves every change of the workspace from now on.
pub fn watch(workspace: &Entity<Workspace>, cx: &mut App) {
    if !cx.has_global::<Store>() {
        return;
    }
    let store = cx.global_mut::<Store>();
    store.workspace = Some(workspace.clone());
    // The clock goes on from the first save.
    store.is_workspace_changed = true;
    wait(cx);
    let (disk, data) = (
        cx.global::<Store>().disk.clone(),
        workspace.read(cx).clone(),
    );
    // Before anything can change, so that nobody can take back a change that
    // needs one of these files.
    cx.background_spawn(async move {
        with(&disk, |disk| disk.tidy(&data, SystemTime::now()));
    })
    .detach();
    cx.observe(workspace, |_, cx| {
        cx.global_mut::<Store>().is_workspace_changed = true;
        wait(cx);
    })
    .detach();
}

/// Something on screen may have changed. What it is gets asked for only when it
/// is saved, so this may be called for every frame of a scroll.
pub fn note_change(cx: &mut App) {
    if cx.has_global::<Store>() {
        wait(cx);
    }
}

/// Notes what is on screen, because nobody can ask the main window any more.
pub fn note_session(session: String, cx: &mut App) {
    if cx.has_global::<Store>() {
        cx.global_mut::<Store>().session = session;
        wait(cx);
    }
}

/// Starts the one timer that saves, unless it runs already. A change never
/// moves it, so constant changes are saved as well.
fn wait(cx: &mut App) {
    let store = cx.global_mut::<Store>();
    if store.is_waiting {
        return;
    }
    store.is_waiting = true;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SETTLE).await;
        let saving = cx.update(|cx| {
            cx.global_mut::<Store>().is_waiting = false;
            let (disk, work) = work(false, cx);
            let copy = work.copy.clone();
            let saving = cx.background_spawn(async move { with(&disk, |disk| disk.save(work)) });
            (saving, copy)
        });
        let (saving, copy) = saving;
        let saved = saving.await;
        cx.update(|cx| match saved {
            Ok(()) => {
                cx.global_mut::<Store>().has_failed = false;
                let remote = cx.global::<Store>().remote.clone();
                if let Some((copy, remote)) = copy.zip(remote) {
                    // An error means that the application ends.
                    _ = remote.update(cx, |remote, cx| remote.saved(&copy, cx));
                }
            }
            Err(error) => report(&error, cx),
        });
    })
    .detach();
}

fn save_last(cx: &mut App) {
    let (disk, work) = work(true, cx);
    // Nobody is there any more to be told.
    if let Err(error) = with(&disk, |disk| disk.save(work)) {
        eprintln!("{APP_NAME}: the last changes were not saved: {error}");
    }
}

/// What has to be saved now. The copy of the workspace shares its long texts
/// with the original, so it takes about a millisecond.
fn work(is_last: bool, cx: &mut App) -> (Arc<Mutex<Disk>>, Work) {
    let preferences = Preferences::get(cx).encode();
    if let Some(session) = shell::session_now(cx) {
        cx.global_mut::<Store>().session = session;
    }
    // Before the workspace is read, because it may take something back.
    let remote = cx.global::<Store>().remote.clone();
    let copy = remote.and_then(|remote| {
        // An error means that nothing talks to the server any more.
        let copy = remote.update(cx, Remote::copy_to_save);
        copy.ok().flatten()
    });
    let store = cx.global_mut::<Store>();
    store.turn += 1;
    let is_changed = std::mem::take(&mut store.is_workspace_changed) || is_last;
    let (disk, turn) = (store.disk.clone(), store.turn);
    let texts = vec![(PREFERENCES, preferences), (SESSION, store.session.clone())];
    let workspace = store.workspace.clone().filter(|_| is_changed);
    let work = Work {
        workspace: workspace.map(|workspace| workspace.read(cx).clone()),
        copy,
        texts,
        turn,
        is_last,
    };
    (disk, work)
}

fn with<T>(disk: &Mutex<Disk>, then: impl FnOnce(&mut Disk) -> T) -> T {
    // Every step leaves the files whole, so a panic in one spoils nothing.
    then(&mut disk.lock().unwrap_or_else(PoisonError::into_inner))
}

/// The change still applies to this session, and the next one is saved again.
pub fn report(error: &io::Error, cx: &mut App) {
    eprintln!("{APP_NAME}: the changes were not saved: {error}");
    if !cx.has_global::<Store>() {
        return;
    }
    let store = cx.global_mut::<Store>();
    // The next save has to try again.
    store.is_workspace_changed = true;
    if !std::mem::replace(&mut store.has_failed, true) {
        shell::tell_main("data.not_saved", cx);
    }
}

// The copy of a workspace on a server

/// Saves this copy together with the workspace from now on, and before it.
pub fn watch_copy(remote: &Entity<Remote>, cx: &mut App) {
    if cx.has_global::<Store>() {
        cx.global_mut::<Store>().remote = Some(remote.downgrade());
    }
}

/// The copy of a workspace that someone has, or else the last one of this
/// server.
pub fn read_copy(
    server: &str,
    whose: Option<(WorkspaceId, MemberId)>,
    cx: &App,
) -> Option<Replica> {
    let store = cx.try_global::<Store>()?;
    with(&store.disk, |disk| disk.read_copy(server, whose))
}

/// Saves the copy of a workspace that is about to be left, and waits for it.
pub fn save_left_copy(copy: &Replica, cx: &App) -> io::Result<()> {
    let store = cx.try_global::<Store>();
    store.map_or(Ok(()), |store| {
        with(&store.disk, |disk| disk.save_copy(copy))
    })
}

/// Saves it at once, because something in it waits to be sent. Without a folder
/// nothing survives this run anyway.
pub fn save_copy(copy: Replica, cx: &App) -> Task<io::Result<()>> {
    let Some(store) = cx.try_global::<Store>() else {
        return Task::ready(Ok(()));
    };
    let (disk, turn) = (store.disk.clone(), store.turn);
    cx.background_spawn(async move {
        with(&disk, |disk| {
            if disk.is_forgotten(turn) {
                return Ok(());
            }
            disk.save_copy(&copy)
        })
    })
}

/// Every copy of a server.
pub fn read_copies(server: &str, cx: &App) -> Task<Vec<Replica>> {
    let Some(store) = cx.try_global::<Store>() else {
        return Task::ready(Vec::new());
    };
    let (disk, server) = (store.disk.clone(), server.to_owned());
    cx.background_spawn(async move { with(&disk, |disk| disk.read_copies(&server)) })
}

/// The same for someone who waits for it.
pub fn read_copies_now(server: &str, cx: &App) -> Vec<Replica> {
    let store = cx.try_global::<Store>();
    store.map_or_default(|store| with(&store.disk, |disk| disk.read_copies(server)))
}

/// Deletes every copy of a server, and every trace of its workspaces in the
/// file of the others, which is `left` from now on.
pub fn forget_server(server: &str, left: &Workspace, cx: &mut App) -> io::Result<()> {
    if !cx.has_global::<Store>() {
        return Ok(());
    }
    let store = cx.global_mut::<Store>();
    // Whatever was on its way to the disk is older than this.
    store.turn += 1;
    store.session.clear();
    let (disk, turn) = (store.disk.clone(), store.turn);
    with(&disk, |disk| disk.forget_server(server, left, turn))
}

// The account on a server

/// Another copy of the application has the folder, and only that one saves.
pub fn is_busy(cx: &App) -> bool {
    let store = cx.try_global::<Store>();
    store.is_some_and(|store| with(&store.disk, |disk| disk.is_busy()))
}

pub fn read_account(cx: &App) -> Option<Vec<u8>> {
    let store = cx.try_global::<Store>()?;
    // An error means that somebody has to sign in, which is all that it says.
    read_private(&store.folder.join(ACCOUNT)).ok().flatten()
}

/// Waits until it is on the disk. `None` deletes it.
pub fn write_account(bytes: Option<&[u8]>, cx: &App) -> io::Result<()> {
    let Some(store) = cx.try_global::<Store>() else {
        return Ok(());
    };
    with(&store.disk, |disk| disk.write_account(bytes))
}

// For the settings

/// The folder of this session, if it has one.
pub fn folder_in_use(cx: &App) -> Option<&Path> {
    cx.try_global::<Store>().map(|store| &*store.folder)
}

/// Where pasted files are. Without a folder nothing is ever stored there.
pub fn files_folder(cx: &App) -> PathBuf {
    folder_in_use(cx).map_or_default(disk::files_in)
}

/// Where pictures of an account on a server are kept.
pub fn cache_folder(server: &str, account: &str, cx: &App) -> Option<PathBuf> {
    // One that another copy of the application deletes from is never shared.
    folder_in_use(cx)
        .filter(|_| !is_busy(cx))
        .map(|it| disk::cache_of(it, server, account))
}

/// Keeps a copy of everything before it is replaced, and stores what was pasted
/// into the file that replaces it.
pub fn prepare_change(
    workspace: &Workspace,
    next: Option<SavedFile>,
    cx: &App,
) -> Task<io::Result<Option<SavedFile>>> {
    let disk = cx.try_global::<Store>().map(|store| store.disk.clone());
    let current = workspace.clone();
    cx.background_spawn(async move {
        if let Some(disk) = disk {
            with(&disk, |disk| {
                disk.keep_copy(&current)?;
                next.as_ref().map_or(Ok(()), |next| disk.take_files(next))
            })?;
        }
        Ok(next)
    })
}
