//! The files with the copies of workspaces on a server, one for each server,
//! workspace, and member. They hold no session.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use inupm_domain::sync::Replica;
use inupm_protocol::{MemberId, WorkspaceId};

use super::{Disk, write_with};
use crate::APP_NAME;

const FOLDER: &str = "sync";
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
        match Replica::read(&bytes) {
            // Two addresses could have the same sum.
            Ok(replica) => (**replica.server() == *server).then_some(replica),
            Err(damage) => {
                eprintln!("{APP_NAME}: {damage}");
                self.set_aside(path);
                None
            }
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
        write_with(for_me(), &path, &copy.to_bytes()?)?;
        self.copies.insert(path, copy.revision());
        Ok(())
    }
}

/// Nobody else on this computer may read it.
fn for_me() -> fs::OpenOptions {
    let mut options = File::options();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

fn last_of(folder: &Path, server: &str) -> Option<PathBuf> {
    let start = format!("{:016x}-", sum_of(server));
    // An error means that there is none yet.
    let files = fs::read_dir(folder).ok()?.filter_map(Result::ok);
    let files = files.filter(|file| {
        let name = file.file_name();
        let is_whole = Path::new(&name).extension().is_some_and(|it| it == ENDING);
        is_whole && name.to_string_lossy().starts_with(&start)
    });
    let last = files.max_by_key(|file| file.metadata().and_then(|it| it.modified()).ok());
    last.map(|file| file.path())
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
