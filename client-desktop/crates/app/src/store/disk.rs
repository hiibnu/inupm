//! The files that keep everything between two launches. Knows nothing of the
//! interface, and runs in the background except at the start and the end.
//!
//! The folder holds `workspace.inupm` with its previous version, `files` with
//! what was pasted, `sync` with the copies of workspaces on a server, `cache`
//! with pictures from there,
//! `account.json` with who is signed in there, `preferences`, `session`, and
//! `lock`. In debug builds `keys.json` holds the session of the server, which
//! is in the Keychain otherwise. `running` says where the copy of the application that
//! works here listens to others (`one.rs`). A workspace that
//! could not be read, or that someone replaced, stays under a name of its own.

mod copies;
mod tidy;

pub use copies::{cache_of, read_private, write_private};

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Write as _},
    path::{Path, PathBuf},
    time::SystemTime,
};

use inupm_domain::{FileDamage, KeptFile, NeededFiles, SavedFile, Workspace, sync::Replica};

/// The ending of every file with workspaces.
pub const ENDING: &str = "inupm";
const MAIN: &str = "workspace.inupm";
const PREVIOUS: &str = "workspace-previous.inupm";
const FILES: &str = "files";
const LOCK: &str = "lock";
/// Says where the copy that works here listens, see `one.rs`.
pub const RUNNING: &str = "running";
pub const PREFERENCES: &str = "preferences";
pub const SESSION: &str = "session";
pub const ACCOUNT: &str = "account.json";
pub const KEYS: &str = "keys.json";
/// Set aside while someone was signed in on a server.
const DAMAGED_OF_ACCOUNT: &str = "damaged-account";
const NEWER_OF_ACCOUNT: &str = "newer-account";

/// What someone has to know about the start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The application is open already, and that one saves.
    Busy,
    /// The data was damaged, so an older copy of it is on screen.
    Older,
    /// Nothing could be read, so this is the sample. The rest was set aside.
    Damaged,
    /// A later version wrote the data, which was set aside.
    Newer,
    /// The data is there but may not be read or moved, so nothing is saved.
    Unreadable,
}

/// What was there at the start.
pub struct Loaded {
    pub workspace: Option<Workspace>,
    /// Messages that were due while the application was closed.
    pub sent: usize,
    pub trouble: Option<Trouble>,
}

/// What a save writes. Only what is given.
#[derive(Default)]
pub struct Work {
    /// Written first: the workspace must never hold a change that this copy of
    /// it does not have.
    pub copy: Option<Replica>,
    pub workspace: Option<Workspace>,
    pub texts: Vec<(&'static str, String)>,
    /// Counts the saves, because they can overtake each other in the background.
    pub turn: u64,
    /// The application ends.
    pub is_last: bool,
}

pub struct Disk {
    folder: PathBuf,
    /// Holds the folder for this process as long as it is open.
    lock: Option<File>,
    is_busy: bool,
    /// Whether a file of the person is in the way that nobody could read.
    is_blocked: bool,
    /// The sum of the workspace that is in the file.
    written: Option<u64>,
    texts: HashMap<&'static str, String>,
    /// The revision of each copy that is in its file since the start.
    copies: HashMap<PathBuf, u64>,
    /// Copies that could neither be read nor moved aside.
    stuck: HashSet<PathBuf>,
    /// The last turn that came with small files, and with a workspace.
    turns: (u64, u64),
    /// Saves of copies up to this turn come too late.
    forgotten: u64,
    /// Whether unused files may still go, see `tidy`.
    may_tidy: bool,
    /// The pasted files that came or were asked for since the start.
    needed: NeededFiles,
}

enum Found {
    Nothing,
    Good(Box<SavedFile>),
    Bad(FileDamage),
    Unreadable,
}

/// Who works in a folder.
pub enum Lock {
    /// This copy of the application, as long as the file is open.
    Mine(File),
    /// Another one.
    Taken,
    /// Not every disk has locks. Without one this copy still saves.
    Missing,
}

impl Lock {
    pub fn take(folder: &Path) -> Self {
        // An error comes back with the first save, which can tell someone.
        _ = fs::create_dir_all(folder);
        // Never emptied: Windows may refuse that while another copy holds it, and then
        // this one would not know that it is the second.
        let mut how = File::options();
        let how = how.write(true).create(true).truncate(false);
        let Ok(file) = how.open(folder.join(LOCK)) else {
            return Self::Missing;
        };
        match file.try_lock() {
            Ok(()) => Self::Mine(file),
            Err(fs::TryLockError::WouldBlock) => Self::Taken,
            Err(fs::TryLockError::Error(_)) => Self::Missing,
        }
    }
}

impl Disk {
    #[cfg(test)]
    pub fn open(folder: &Path) -> Self {
        Self::with(folder, Lock::take(folder))
    }

    pub fn with(folder: &Path, lock: Lock) -> Self {
        let is_busy = matches!(lock, Lock::Taken);
        let lock = match lock {
            Lock::Mine(file) => Some(file),
            Lock::Taken | Lock::Missing => None,
        };
        Self {
            folder: folder.to_owned(),
            lock,
            is_busy,
            is_blocked: false,
            written: None,
            texts: HashMap::new(),
            copies: HashMap::new(),
            stuck: HashSet::new(),
            turns: (0, 0),
            forgotten: 0,
            may_tidy: false,
            needed: NeededFiles::default(),
        }
    }

    /// One of the small files.
    pub fn text(&mut self, name: &'static str) -> Option<String> {
        // An error means there is none, as on the first start.
        let bytes = fs::read(self.folder.join(name)).ok()?;
        // One bad byte spoils only its own line.
        let text = String::from_utf8_lossy(&bytes).into_owned();
        self.texts.insert(name, text.clone());
        Some(text)
    }

    /// Reads the workspace, or else its previous version. What cannot be read
    /// keeps its content under another name.
    pub fn load(&mut self, now: SystemTime) -> Loaded {
        let main = self.find(MAIN);
        let trouble = match &main {
            Found::Good(_) => None,
            _ if self.is_busy => Some(Trouble::Busy),
            Found::Nothing if !self.folder.join(PREVIOUS).exists() => None,
            Found::Nothing => Some(Trouble::Older),
            Found::Bad(FileDamage::Newer) => Some(Trouble::Newer),
            Found::Bad(FileDamage::Broken) => Some(Trouble::Damaged),
            Found::Unreadable => Some(Trouble::Unreadable),
        };
        let file = match (main, trouble) {
            (Found::Good(file), _) => Some(file),
            // An older copy would only hide that a later version is needed.
            (_, Some(Trouble::Newer | Trouble::Unreadable) | None) => None,
            _ => match self.find(PREVIOUS) {
                Found::Good(file) => Some(file),
                _ => None,
            },
        };
        let trouble = match trouble {
            _ if self.is_busy => Some(Trouble::Busy),
            Some(Trouble::Damaged) if file.is_some() => Some(Trouble::Older),
            Some(Trouble::Older) if file.is_none() => Some(Trouble::Damaged),
            other => other,
        };
        let trouble = trouble.map(|trouble| self.clear_the_way(trouble));
        self.may_tidy = trouble.is_none() && file.is_some();
        let (workspace, sent) = file.map(|file| file.resume(now)).unzip();
        Loaded {
            workspace,
            sent: sent.unwrap_or_default(),
            trouble,
        }
    }

    fn find(&self, name: &str) -> Found {
        match fs::read(self.folder.join(name)) {
            Ok(bytes) => match SavedFile::read(&bytes, &self.files()) {
                Ok(file) => Found::Good(Box::new(file)),
                Err(damage) => Found::Bad(damage),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Found::Nothing,
            Err(_) => Found::Unreadable,
        }
    }

    /// Sets aside what could not be read, so that no save replaces it.
    fn clear_the_way(&mut self, trouble: Trouble) -> Trouble {
        // Then a server has all that is in it, and signing out has to delete it.
        let has_account = self.folder.join(ACCOUNT).exists();
        let of = |ending, of_account| if has_account { of_account } else { ending };
        let (names, ending): (&[_], _) = match trouble {
            Trouble::Busy => return trouble,
            Trouble::Unreadable => (&[], ""),
            Trouble::Older => (&[MAIN], of("damaged", DAMAGED_OF_ACCOUNT)),
            Trouble::Damaged => (&[MAIN, PREVIOUS], of("damaged", DAMAGED_OF_ACCOUNT)),
            // The previous version is most likely of that later version, too.
            Trouble::Newer => (&[MAIN, PREVIOUS], of("newer", NEWER_OF_ACCOUNT)),
        };
        let mut is_clear = trouble != Trouble::Unreadable;
        for name in names {
            let path = self.folder.join(name);
            if path.exists() {
                is_clear &= fs::rename(&path, self.free_name(ending)).is_ok();
            }
        }
        self.is_blocked = !is_clear;
        if is_clear {
            trouble
        } else {
            Trouble::Unreadable
        }
    }

    /// The path of a workspace file that does not exist yet.
    fn free_name(&self, what: &str) -> PathBuf {
        let names = (1..).map(|number| format!("workspace-{what}-{number}.{ENDING}"));
        let mut paths = names.map(|name| self.folder.join(name));
        paths
            .find(|path| !path.exists())
            .unwrap_or_else(|| self.folder.join(what))
    }

    fn files(&self) -> PathBuf {
        files_in(&self.folder)
    }

    pub fn save(&mut self, work: Work) -> io::Result<()> {
        if self.is_busy {
            // Whoever thinks that a copy is safe would send what is in it.
            return work.copy.map_or(Ok(()), |copy| self.save_copy(&copy));
        }
        // A save without a workspace must not keep an earlier one from being
        // written, because nothing else holds that change.
        let is_new = |last: &mut u64| {
            let is_new = work.turn >= *last;
            *last = work.turn.max(*last);
            is_new
        };
        let texts = Some(work.texts).filter(|texts| texts.is_empty() || is_new(&mut self.turns.0));
        let workspace = work.workspace.filter(|_| is_new(&mut self.turns.1));
        let mut texts = texts.into_iter().flatten();
        let texts = texts.try_for_each(|(name, text)| {
            if self.texts.get(name) != Some(&text) {
                write_whole(&self.folder.join(name), text.as_bytes())?;
                self.texts.insert(name, text);
            }
            Ok(())
        });
        let copy = work.copy.filter(|_| !self.is_forgotten(work.turn));
        let copied = copy.map_or(Ok(()), |copy| self.save_copy(&copy));
        let workspace = workspace.filter(|_| !self.is_blocked);
        let saved = copied.and_then(|()| match workspace {
            Some(workspace) => self.save_workspace(&workspace, work.is_last),
            None => Ok(()),
        });
        if work.is_last {
            // Closing the file lets another process have the folder. Whatever is
            // still under way here must not write over what that one saves.
            self.lock = None;
            self.is_busy = true;
        }
        saved.and(texts)
    }

    pub fn is_busy(&self) -> bool {
        self.is_busy
    }

    /// `is_last` writes also when nothing changed, because the clock went on.
    fn save_workspace(&mut self, workspace: &Workspace, is_last: bool) -> io::Result<()> {
        let snapshot = workspace.snapshot(&self.files());
        let sum = snapshot.sum();
        if self.written == Some(sum) && !is_last {
            return Ok(());
        }
        self.store_files(&snapshot.pasted)?;
        let main = self.folder.join(MAIN);
        let is_same = self.written == Some(sum);
        if main.exists() && !is_same {
            keep_previous(&main, &self.folder.join(PREVIOUS))?;
        }
        write_whole(&main, &snapshot.to_bytes(SystemTime::now(), &[]))?;
        self.written = Some(sum);
        Ok(())
    }

    /// Pasted files get their place before anything mentions it.
    fn store_files(&mut self, files: &[KeptFile]) -> io::Result<()> {
        for file in files {
            if let Some(bytes) = &file.bytes {
                self.store_file(&file.name, bytes)?;
            }
            self.needed.note_bytes(file.name.as_bytes());
        }
        Ok(())
    }

    fn store_file(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.files().join(name);
        // The name tells the content, so a file of this size is the right one.
        let is_there = fs::metadata(&path).is_ok_and(|it| it.len() == bytes.len() as u64);
        if !is_there {
            write_whole(&path, bytes)?;
        } else if !self.needed.has(name) {
            // It came again today, so `tidy` must not take it for an old one.
            // An error means that it keeps its age.
            _ = File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_modified(SystemTime::now()));
        }
        Ok(())
    }

    /// Keeps a copy that no save replaces. Someone can import it again.
    pub fn keep_copy(&mut self, workspace: &Workspace) -> io::Result<()> {
        if self.is_busy {
            return Ok(());
        }
        let snapshot = workspace.snapshot(&self.files());
        self.store_files(&snapshot.pasted)?;
        let path = self.free_name("replaced");
        write_whole(&path, &snapshot.to_bytes(SystemTime::now(), &[]))
    }

    /// Puts the pasted files of an import into our folder.
    pub fn take_files(&mut self, file: &SavedFile) -> io::Result<()> {
        for (name, bytes) in &file.pasted {
            self.store_file(name, bytes)?;
            self.needed.note_bytes(name.as_bytes());
        }
        Ok(())
    }
}

/// Where pasted files belong.
pub fn files_in(folder: &Path) -> PathBuf {
    folder.join(FILES)
}

/// Writes everything, also what was pasted, into one file. Returns how many
/// pasted files are missing.
pub fn export(workspace: &Workspace, files: &Path, to: &Path) -> io::Result<usize> {
    let snapshot = workspace.snapshot(files);
    let mut pasted = Vec::new();
    let mut missing = 0;
    for file in &snapshot.pasted {
        match &file.bytes {
            Some(bytes) => pasted.push((file.name.clone(), bytes.clone())),
            None => match fs::read(files.join(&*file.name)) {
                Ok(bytes) => pasted.push((file.name.clone(), bytes.into())),
                Err(_) => missing += 1,
            },
        }
    }
    write_whole(to, &snapshot.to_bytes(SystemTime::now(), &pasted))?;
    Ok(missing)
}

/// Keeps the last version. The file itself stays where it is all the time.
fn keep_previous(main: &Path, previous: &Path) -> io::Result<()> {
    let draft = draft_of(previous);
    // An error means there was none.
    _ = fs::remove_file(&draft);
    // Not every disk has links.
    fs::hard_link(main, &draft).or_else(|_| fs::copy(main, &draft).map(drop))?;
    fs::rename(draft, previous)
}

/// Writes next to the old file and then replaces it, so an interrupted save
/// cannot damage what was there.
fn write_whole(path: &Path, content: &[u8]) -> io::Result<()> {
    write_with(File::options(), path, content)
}

fn write_with(mut how: fs::OpenOptions, path: &Path, content: &[u8]) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let draft = draft_of(path);
    how.write(true).create(true).truncate(true);
    let written = how.open(&draft).and_then(|mut file| {
        file.write_all(content)?;
        // Otherwise the name could reach the disk before the content.
        file.sync_all()
    });
    if let Err(error) = written.and_then(|()| fs::rename(&draft, path)) {
        // An error means there is nothing to clean up.
        _ = fs::remove_file(&draft);
        return Err(error);
    }
    // An error means that this disk cannot do it, and the content is safe.
    _ = File::open(folder).and_then(|folder| folder.sync_all());
    Ok(())
}

fn draft_of(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests;
