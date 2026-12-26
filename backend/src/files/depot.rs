//! The folder that holds the bytes. Every part is one object with a random
//! name, which says nothing about it.

use std::{
    error,
    fs::{self, DirBuilder},
    io,
    ops::Range,
    path::PathBuf,
    process::Command,
    sync::Arc,
    time::Duration,
};

use axum::body::Bytes;
use object_store::{
    ObjectStore, ObjectStoreExt, PutMode, PutPayload, local::LocalFileSystem, path::Path,
};
use tokio::{
    sync::Mutex,
    task::spawn_blocking,
    time::{Instant, timeout},
};

use crate::{
    ConfigError, Error, Result,
    config::{FOLDER, Storage},
};

/// How long an answer about free space counts.
const FRESH: Duration = Duration::from_secs(30);
/// A disk that does not answer by then is asked again later.
const DISK: Duration = Duration::from_secs(5);

pub struct Depot {
    store: Arc<dyn ObjectStore>,
    folder: PathBuf,
    /// For the files of one workspace.
    pub quota: u64,
    keep_free: u64,
    /// What was free when it was asked last, minus what was written since.
    free: Mutex<Option<(Instant, Option<u64>)>>,
}

impl Depot {
    /// Fails if files would not be safe there.
    pub async fn open(storage: Storage) -> Result<Self> {
        let folder = storage.folder.clone();
        let store = spawn_blocking(move || prepare(&folder)).await??;
        Ok(Self {
            store: Arc::new(store),
            folder: storage.folder,
            quota: storage.quota,
            keep_free: storage.keep_free,
            free: Mutex::default(),
        })
    }

    /// Writes a whole object or nothing. It is on the disk after this, also if
    /// the computer loses its power.
    pub async fn put(&self, name: &str, bytes: Bytes) -> Result<()> {
        let payload = PutPayload::from(bytes);
        let mode = PutMode::Create.into();
        self.store
            .put_opts(&Path::from(name), payload, mode)
            .await?;
        Ok(())
    }

    pub async fn read(&self, name: &str, range: Range<u64>) -> Result<Bytes> {
        let wanted = range.end - range.start;
        let bytes = self.store.get_range(&Path::from(name), range).await?;
        if u64::try_from(bytes.len())? != wanted {
            return Err(Error::Bug("an object is shorter than its row says"));
        }
        Ok(bytes)
    }

    /// One that is not there is as good as removed.
    pub async fn remove(&self, name: &str) -> Result<()> {
        // What the store leaves if the process ends while it writes. It never
        // lists or finds that itself.
        let half = self.folder.join(format!("{name}#1"));
        match tokio::fs::remove_file(half).await {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        match self.store.delete(&Path::from(name)).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// The name of every object that was written before this moment, in seconds
    /// since 1970.
    pub async fn older_than(&self, moment: i64) -> Result<Vec<String>> {
        let mut all = self.store.list(None);
        let mut old = Vec::new();
        while let Some(found) = std::future::poll_fn(|it| all.as_mut().poll_next(it)).await {
            let found = found?;
            if found.last_modified.timestamp() < moment {
                old.push(found.location.to_string());
            }
        }
        Ok(old)
    }

    /// Whether the disk keeps enough free space after so many bytes more.
    pub async fn has_room(&self, size: u64) -> bool {
        self.room(size, false).await
    }

    /// The same for bytes that are written right after this.
    pub async fn take_room(&self, size: u64) -> bool {
        self.room(size, true).await
    }

    async fn room(&self, size: u64, is_taken: bool) -> bool {
        let mut known = self.free.lock().await;
        if known.is_none_or(|(at, _)| at.elapsed() > FRESH) {
            let folder = self.folder.clone();
            let asked = spawn_blocking(move || free_space(&folder));
            let free = match timeout(DISK, asked).await {
                Ok(Ok(free)) => free,
                Ok(Err(_)) | Err(_) => None,
            };
            if free.is_none() {
                tracing::warn!("the disk does not say how much is free");
            }
            *known = Some((Instant::now(), free));
        }
        // Without an answer only a write that fails tells that it is full.
        let Some((_, Some(free))) = &mut *known else {
            return true;
        };
        let fits = free.saturating_sub(size) >= self.keep_free && *free >= size;
        if fits && is_taken {
            *free -= size;
        }
        fits
    }
}

/// Makes the folder if there is none, for nobody but the user of the server.
fn prepare(folder: &std::path::Path) -> Result<LocalFileSystem> {
    let wrong = |what| Error::Config(ConfigError::Folder(FOLDER, what));
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(folder)
        .map_err(|_| wrong("cannot be made"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(folder)?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(wrong("is open to others. `chmod 700` closes it"));
        }
    }
    let probe = folder.join("probe#0");
    let written = fs::write(&probe, b"it").and_then(|()| fs::remove_file(&probe));
    written.map_err(|_| wrong("cannot be written to"))?;
    Ok(LocalFileSystem::new_with_prefix(folder)?.with_fsync(true))
}

fn free_space(folder: &std::path::Path) -> Option<u64> {
    let answer = Command::new("df").arg("-Pk").arg(folder).output().ok()?;
    let answer = answer.status.success().then_some(answer.stdout)?;
    free_in(&String::from_utf8_lossy(&answer))
}

/// The names of a disk and of its place may hold spaces, so the numbers are
/// found by the share of use behind them.
fn free_in(answer: &str) -> Option<u64> {
    let words: Vec<_> = answer.lines().nth(1)?.split_whitespace().collect();
    let found = words.windows(4).find(|it| {
        let is_number = |word: &str| word.parse::<i64>().is_ok();
        it[..3].iter().all(|word| is_number(word)) && it[3].ends_with('%')
    })?;
    // Below zero once the reserve of the system is touched.
    let blocks = u64::try_from(found[2].parse::<i64>().ok()?).unwrap_or(0);
    Some(blocks.saturating_mul(1024))
}

/// Whether something failed because the disk is full.
pub fn is_full(error: &Error) -> bool {
    let mut cause: Option<&(dyn error::Error + 'static)> = Some(error);
    while let Some(error) = cause {
        let kind = error.downcast_ref::<io::Error>().map(io::Error::kind);
        if matches!(
            kind,
            Some(io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)
        ) {
            return true;
        }
        cause = error.source();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_space_is_read_whatever_the_disk_is_called() {
        let head = "Filesystem 1024-blocks Used Available Capacity Mounted on\n";
        let free = |line: &str| free_in(&format!("{head}{line}\n"));
        let plain = "/dev/disk3s5 482797652 406000000 45000000 91% /System/Volumes/Data";
        assert_eq!(free(plain), Some(45_000_000 * 1024));
        assert_eq!(
            free("//it@host/a 1 b 9 100 50 40 56% /mnt/a 7 b"),
            Some(40 * 1024)
        );
        assert_eq!(free("/dev/sda1 100 105 -5 105% /"), Some(0));
        assert_eq!(free("df: no such file"), None);
        assert_eq!(free_in(""), None);
        assert!(free_space(std::path::Path::new(".")).unwrap() > 0);
    }

    #[test]
    fn a_full_disk_is_found_below_other_errors() {
        let full = io::Error::from(io::ErrorKind::StorageFull);
        let wrapped = object_store::Error::Generic {
            store: "it",
            source: Box::new(full),
        };
        assert!(is_full(&wrapped.into()));
        let other = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(!is_full(&other.into()));
    }
}
