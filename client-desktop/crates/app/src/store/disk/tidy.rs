//! Removes pasted files that nothing uses any more. This deletes data of a
//! person, so whatever is unclear keeps every one of them.

use std::{
    ffi::OsStr,
    fs, io,
    path::Path,
    time::{Duration, SystemTime},
};

use inupm_domain::{NeededFiles, Workspace, is_pasted_name};

use super::{
    ACCOUNT, Disk, ENDING, FILES, KEYS, LOCK, MAIN, PREFERENCES, PREVIOUS, RUNNING, SESSION,
    copies::{CACHE, FOLDER},
};

/// A younger file stays, whatever it is for.
const YOUNGEST: Duration = Duration::from_hours(30 * 24);
/// Leaves its notes about a folder there.
const FINDER: &str = ".DS_Store";
/// What [`RUNNING`] is called until all of it is written, which may be right now.
const RUNNING_SOON: &str = "running.new";

/// Something could not be read or is not ours, so nobody can tell what is
/// still needed.
struct Unclear;

impl From<io::Error> for Unclear {
    fn from(_: io::Error) -> Self {
        Self
    }
}

impl Disk {
    /// Removes the pasted files that neither this workspace nor any copy in the
    /// folder names, once after each start. Returns how many went.
    pub fn tidy(&mut self, workspace: &Workspace, now: SystemTime) -> usize {
        let may_tidy = std::mem::take(&mut self.may_tidy);
        // Both are gone after the last save.
        if !may_tidy || self.lock.is_none() {
            return 0;
        }
        self.remove_unused(workspace, now).unwrap_or_default()
    }

    fn remove_unused(&self, workspace: &Workspace, now: SystemTime) -> Result<usize, Unclear> {
        let files = self.files();
        // Not what a link leads to.
        if !fs::symlink_metadata(&files)?.is_dir() {
            return Err(Unclear);
        }
        let mut needed = self.needed.clone();
        needed.note_workspace(workspace, &files);
        if self.note_copies(&mut needed)? != 2 {
            return Err(Unclear);
        }

        let mut unused = Vec::new();
        for entry in fs::read_dir(&files)? {
            let entry = entry?;
            let name = entry.file_name();
            let is_unused = |name: &str| !needed.has(name) && is_old_and_ours(&entry, name, now);
            if name.to_str().is_some_and(is_unused) {
                unused.push(entry.path());
            }
        }
        // An error means that the file stays until another start.
        let gone = unused.iter().filter(|path| fs::remove_file(path).is_ok());
        Ok(gone.count())
    }

    /// Removes what was pasted for a server and that nothing else here needs.
    /// What is unclear stays until `tidy` finds it.
    pub(super) fn remove_pasted(&self, of: &NeededFiles, left: &Workspace) -> io::Result<()> {
        let files = self.files();
        let mut needed = NeededFiles::default();
        needed.note_workspace(left, &files);
        if self.note_copies(&mut needed).is_err() {
            return Ok(());
        }
        // An error means that nothing was ever pasted.
        let all = fs::read_dir(&files).into_iter().flatten();
        for entry in all.filter_map(Result::ok) {
            let name = entry.file_name();
            if name
                .to_str()
                .is_some_and(|name| of.has(name) && !needed.has(name))
            {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// Notes what every version in the folder needs. Returns how many there are
    /// of the current one and the one before it.
    fn note_copies(&self, needed: &mut NeededFiles) -> Result<usize, Unclear> {
        let mut found = 0;
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or(Unclear)?;
            let plain = [FILES, LOCK, FINDER, CACHE, ACCOUNT, KEYS];
            if plain.contains(&name) || [RUNNING, RUNNING_SOON].contains(&name) {
                continue;
            }
            if name == FOLDER && entry.file_type()?.is_dir() {
                for copy in fs::read_dir(entry.path())? {
                    needed.note_bytes(&fs::read(copy?.path())?);
                }
                continue;
            }
            if !entry.file_type()?.is_file() {
                return Err(Unclear);
            }
            let bytes = fs::read(entry.path())?;
            if [PREFERENCES, SESSION].contains(&name) {
                needed.note_bytes(&bytes);
            } else if Path::new(name).extension() == Some(OsStr::new(ENDING)) {
                let read = needed.note_file(&bytes, &self.files());
                read.map_err(|_| Unclear)?;
                found += usize::from([MAIN, PREVIOUS].contains(&name));
            } else {
                return Err(Unclear);
            }
        }
        Ok(found)
    }
}

/// Whether a pasted file is a plain one that we named and that has been there
/// for long. A time that is missing or still ahead says nothing.
fn is_old_and_ours(entry: &fs::DirEntry, name: &str, now: SystemTime) -> bool {
    let is_old = |time: io::Result<SystemTime>| {
        let age = time.ok().and_then(|time| now.duration_since(time).ok());
        age.is_some_and(|age| age >= YOUNGEST)
    };
    // This does not follow links. On Windows `entry` itself can hold an old time.
    fs::symlink_metadata(entry.path()).is_ok_and(|file| {
        file.is_file()
            && is_pasted_name(name, file.len())
            && is_old(file.modified())
            && is_old(file.created())
    })
}

#[cfg(test)]
mod tests;
