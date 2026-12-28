//! The files with the copies of workspaces on a server, one for each server,
//! workspace, and member. They hold no session.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use inupm_domain::{
    NeededFiles, Workspace,
    sync::{Replica, pasted_for},
};
use inupm_protocol::{MemberId, WorkspaceId};

use super::{ACCOUNT, DAMAGED_OF_ACCOUNT, Disk, NEWER_OF_ACCOUNT, PREVIOUS, SESSION, write_with};
use crate::APP_NAME;

pub(super) const FOLDER: &str = "sync";
/// Pictures, in a folder for each server and account.
pub(super) const CACHE: &str = "cache";
const ENDING: &str = "json";

impl Disk {
    fn copies(&self) -> PathBuf {
        self.folder.join(FOLDER)
    }

    /// The copy of one member, or else the one of this server that was written
    /// last. What cannot be read is moved aside: it may hold the only trace of
    /// what was not sent. If it cannot be moved, nothing is written over it.
    pub fn read_copy(
        &mut self,
        server: &str,
        whose: Option<(WorkspaceId, MemberId)>,
    ) -> Option<Replica> {
        let path = match whose {
            Some((workspace, me)) => self
                .copies()
                .join(name_of(server, workspace.get(), me.get())),
            None => last_of(&self.copies(), server)?,
        };
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                eprintln!("{APP_NAME}: the copy of the workspace is out of reach: {error}");
                self.set_aside(path);
                return None;
            }
        };
        // It counts its revisions from the start again.
        self.copies.remove(&path);
        match Replica::read(&bytes) {
            // Two addresses could have the same sum.
            Ok(mut replica) => {
                replica.find_pasted(&self.files());
                (**replica.server() == *server).then_some(replica)
            }
            Err(damage) => {
                eprintln!("{APP_NAME}: {damage}");
                self.set_aside(path);
                None
            }
        }
    }

    /// All of a server that can be read.
    pub fn read_copies(&mut self, server: &str) -> Vec<Replica> {
        let copies = files_of(&self.copies(), server).filter_map(|path| {
            let is_whole = is_whole(&path, server);
            let bytes = fs::read(path).ok().filter(|_| is_whole)?;
            // One that is damaged is moved aside when someone opens it.
            let mut replica = Replica::read(&bytes).ok()?;
            replica.find_pasted(&self.files());
            Some(replica)
        });
        copies.filter(|it| **it.server() == *server).collect()
    }

    /// Whether everything of a server was deleted after this turn began.
    pub fn is_forgotten(&self, turn: u64) -> bool {
        turn < self.forgotten
    }

    /// Deletes every copy of a server, also those that were moved aside, and
    /// writes what is left of the workspaces without keeping the version before.
    pub fn forget_server(&mut self, server: &str, left: &Workspace, turn: u64) -> io::Result<()> {
        if self.is_busy {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        self.forgotten = turn;
        self.turns.1 = self.turns.1.max(turn);
        let folder = self.copies();
        let mut pasted = NeededFiles::default();
        for path in files_of(&folder, server) {
            // An error means that it names nothing that could be found.
            let bytes = fs::read(path).unwrap_or_default();
            pasted.note_bytes(&bytes);
            // What was sent is named nowhere else any more.
            pasted.note_sums(&pasted_for(&bytes));
        }
        let caches = files_of(&self.folder.join(CACHE), server);
        let cleared = caches.map(|path| match fs::remove_dir_all(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        });
        let cleared = cleared.fold(Ok(()), Result::and);
        let gone = files_of(&folder, server).map(|path| {
            self.copies.remove(&path);
            self.stuck.remove(&path);
            remove(&path)
        });
        // Every one is tried, whatever becomes of the others.
        let gone = gone.fold(cleared, Result::and);
        let gone = self
            .set_aside_of_account()
            .fold(gone, |gone, path| gone.and(remove(&path)));
        // What was searched for or chosen on a page is in there.
        self.turns.0 = self.turns.0.max(turn);
        self.texts.remove(SESSION);
        let gone = gone.and(remove(&self.folder.join(SESSION)));
        let saved = if self.is_blocked {
            Ok(())
        } else {
            self.save_workspace(left, true)
        };
        gone.and(saved)
            .and_then(|()| remove(&self.folder.join(PREVIOUS)))
            .and_then(|()| self.remove_pasted(&pasted, left))
    }

    /// Workspace files that nobody could read while someone was signed in.
    fn set_aside_of_account(&self) -> impl Iterator<Item = PathBuf> + use<> {
        // An error means that there is none.
        let files = fs::read_dir(&self.folder).into_iter().flatten();
        let files = files.filter_map(Result::ok).map(|file| file.path());
        files.filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let mut all = [DAMAGED_OF_ACCOUNT, NEWER_OF_ACCOUNT].into_iter();
            all.any(|it| name.starts_with(&format!("workspace-{it}-")))
        })
    }

    pub fn write_account(&self, bytes: Option<&[u8]>) -> io::Result<()> {
        if self.is_busy {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        let path = self.folder.join(ACCOUNT);
        match bytes {
            Some(bytes) => write_private(&path, bytes),
            None => remove(&path),
        }
    }

    fn set_aside(&mut self, path: PathBuf) {
        if self.is_busy {
            return;
        }
        self.copies.remove(&path);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let names = (1..).map(|number| format!("damaged-{number}-{name}"));
        let mut free = names.map(|name| self.copies().join(name));
        let free = free.find(|path| !path.exists());
        if let Some(Err(error)) = free.map(|free| fs::rename(&path, free)) {
            eprintln!("{APP_NAME}: the damaged copy stays where it is: {error}");
            self.stuck.insert(path);
        } else {
            self.stuck.remove(&path);
        }
    }

    /// Only after this is anything in it allowed to leave. The older one of two
    /// saves that overtook each other is left out.
    pub fn save_copy(&mut self, copy: &Replica) -> io::Result<()> {
        if self.is_busy {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        let name = name_of(copy.server(), copy.workspace().0, copy.me().0);
        let path = self.copies().join(name);
        if self.stuck.contains(&path) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if self
            .copies
            .get(&path)
            .is_some_and(|last| *last >= copy.revision())
        {
            return Ok(());
        }
        // The copy only names them.
        for (name, bytes) in copy.pasted() {
            self.store_file(&name, &bytes)?;
            self.needed.note_bytes(name.as_bytes());
        }
        write_with(for_me(), &path, &copy.to_bytes()?)?;
        self.copies.insert(path, copy.revision());
        Ok(())
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// `None` if there is none.
pub fn read_private(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn write_private(path: &Path, content: &[u8]) -> io::Result<()> {
    write_with(for_me(), path, content)
}

/// Nobody else on this computer may read it.
fn for_me() -> fs::OpenOptions {
    let mut options = File::options();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

fn last_of(folder: &Path, server: &str) -> Option<PathBuf> {
    let files = files_of(folder, server).filter(|path| is_whole(path, server));
    files.max_by_key(|path| fs::metadata(path).and_then(|it| it.modified()).ok())
}

/// Everything about a server, also drafts and what was moved aside.
fn files_of(folder: &Path, server: &str) -> impl Iterator<Item = PathBuf> + use<> {
    let sum = format!("{:016x}-", sum_of(server));
    // An error means that there is none yet.
    let files = fs::read_dir(folder).into_iter().flatten();
    let files = files.filter_map(Result::ok).map(|file| file.path());
    files.filter(move |path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().contains(&sum)
    })
}

/// Neither a draft nor moved aside.
fn is_whole(path: &Path, server: &str) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.extension().is_some_and(|it| it == ENDING)
        && name.starts_with(&format!("{:016x}-", sum_of(server)))
}

/// Neither the server nor the address can be read from its name.
pub fn cache_of(folder: &Path, server: &str, account: &str) -> PathBuf {
    let name = format!("{:016x}-{:016x}", sum_of(server), sum_of(account));
    folder.join(CACHE).join(name)
}

fn name_of(server: &str, workspace: u64, me: u64) -> String {
    format!("{:016x}-{workspace}-{me}.{ENDING}", sum_of(server))
}

/// FNV-1a, because an address has characters that no file name can have.
fn sum_of(server: &str) -> u64 {
    server.bytes().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests;
