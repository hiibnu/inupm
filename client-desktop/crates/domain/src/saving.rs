//! The file that keeps every workspace on this computer between two launches, and
//! what the time in between means. Nothing here touches the disk.

mod pasted;
#[cfg(test)]
mod tests;

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{
    Attachment, CallState, FileId, FileSource, Moment, WorkClock, Workspace, WorkspaceId,
    clock::MOST_DAYS,
    codec::{Damage, Kept, Read, Reader, Stored, Writer, stored},
    ids::MOST,
    task::MOST_NUMBER,
};

pub use pasted::{NeededFiles, is_pasted_name};

const MAGIC: &[u8; 6] = b"inupm\0";
/// Goes up only when an older version could not make sense of a file. A new
/// field does not need that.
const FORMAT: u32 = 2;
/// No version will ever get here, so a number from here on is damage.
const LAST_FORMAT: u32 = 1000;

const HOUR: u64 = 60 * 60;
/// The clock of the workspace never gets here.
const LAST_SECOND: u64 = MOST_DAYS as u64 * 24 * HOUR;
/// The IDs of a workspace begin far apart, see `WorkspaceId::first`.
const MOST_WORKSPACES: u64 = 1 << 32;
/// More than this comes from a wrong clock of the computer.
const LONGEST_AWAY: u64 = 366 * 24 * HOUR;
/// A call of others is over after this long.
const LONGEST_CALL: u64 = 2 * HOUR;

/// Longer endings are no kind of file.
const LONGEST_ENDING: usize = 8;

/// Why a file cannot be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileDamage {
    /// It is no file of ours, or not as it was written.
    Broken,
    /// A later version of the application wrote it.
    Newer,
}

/// Something that was pasted, and so has no file of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptFile {
    /// The name of its file in the folder for pasted files.
    pub name: Arc<str>,
    /// `None` when it was there already.
    pub bytes: Option<Arc<[u8]>>,
}

/// All workspaces as bytes, still without what was pasted.
pub struct Snapshot {
    body: Vec<u8>,
    seconds: u64,
    pub pasted: Vec<KeptFile>,
}

impl Snapshot {
    /// The same number means the same content, whatever the time is.
    pub fn sum(&self) -> u64 {
        sum(&self.body)
    }

    /// The content of the file. Pictures belong only into a file that travels.
    pub fn to_bytes(&self, saved: SystemTime, pasted: &[(Arc<str>, Arc<[u8]>)]) -> Vec<u8> {
        let mut out = Writer::new(Path::new(""));
        out.number(self.seconds);
        out.number(unix_seconds(saved));
        out.raw(&self.body);
        out.number(pasted.len() as u64);
        for (name, bytes) in pasted {
            out.raw(name.as_bytes());
            out.raw(bytes);
        }
        let (content, _) = out.finish();
        let mut file = Vec::with_capacity(content.len() + 32);
        file.extend(MAGIC);
        file.extend(FORMAT.to_le_bytes());
        file.extend(content);
        file.extend(sum(&file).to_le_bytes());
        file
    }
}

/// A file that was read.
#[derive(Debug)]
pub struct SavedFile {
    workspace: Workspace,
    /// What the clock of the workspace said, in seconds.
    seconds: u64,
    /// Seconds since 1970, at the same time.
    saved: u64,
    pub pasted: Vec<(Arc<str>, Arc<[u8]>)>,
}

impl SavedFile {
    /// Reads what [`Snapshot::to_bytes`] wrote. `files` is the folder where the
    /// pasted files are, or will be.
    pub fn read(file: &[u8], files: &Path) -> Result<Self, FileDamage> {
        let rest = file.strip_prefix(MAGIC).ok_or(FileDamage::Broken)?;
        let (format, _) = rest.split_first_chunk().ok_or(FileDamage::Broken)?;
        // First, because a later version may also sum up another way.
        let format = u32::from_le_bytes(*format);
        if (FORMAT + 1..LAST_FORMAT).contains(&format) {
            return Err(FileDamage::Newer);
        }
        if format > FORMAT {
            return Err(FileDamage::Broken);
        }
        let (content, told) = file.split_last_chunk().ok_or(FileDamage::Broken)?;
        if u64::from_le_bytes(*told) != sum(content) {
            return Err(FileDamage::Broken);
        }
        let content = content.get(MAGIC.len() + 4..).ok_or(FileDamage::Broken)?;
        Self::read_content(content, files).map_err(|Damage| FileDamage::Broken)
    }

    fn read_content(content: &[u8], files: &Path) -> Read<Self> {
        let mut from = Reader::new(content, files)?;
        let (seconds, saved) = (from.number()?, from.number()?);
        let body = from.raw()?;
        let mut pasted = Vec::new();
        for _ in 0..from.number()? {
            let name = Arc::<str>::read(&mut from)?;
            let bytes = Arc::<[u8]>::read(&mut from)?;
            if !is_kept_name(&name) || name.split('.').next() != Some(&*stem_of(&bytes)) {
                return Err(Damage);
            }
            pasted.push((name, bytes));
        }
        let mut body = Reader::new(body, files)?;
        let mut workspace = Workspace::read(&mut body)?;
        workspace.settle_accounts();
        let is_whole = from.is_done() && body.is_done();
        if !is_whole || seconds > LAST_SECOND || !workspace.repair_and_check() {
            return Err(Damage);
        }
        Ok(Self {
            workspace,
            seconds,
            saved,
            pasted,
        })
    }

    /// The names of the workspaces in it that belong to an account, the open
    /// one first. What others have there is none of its business.
    pub fn names(&self, account: &str) -> Vec<Arc<str>> {
        let own = self.workspace.owned_by(account);
        own.map(|it| it.name.clone()).collect()
    }

    /// Goes on after a break. Returns the workspace and how many messages went
    /// out that were due in the meantime.
    pub fn resume(self, now: SystemTime) -> (Workspace, usize) {
        let away = unix_seconds(now).saturating_sub(self.saved);
        let mut workspace = self.workspace;
        let sent = workspace.go_on(self.seconds, away.min(LONGEST_AWAY));
        (workspace, sent)
    }
}

/// Where an attachment is: in a file of the person, or in our folder.
enum Place {
    Path(String),
    Kept(Arc<str>),
    /// Its copy says all about it as soon as it is open.
    Server,
}

stored! {
    enum Place { Path(it), Kept(it), Server }
}

impl Stored for Attachment {
    fn write(&self, out: &mut Writer) {
        let Self {
            id,
            name,
            size,
            source,
        } = self;
        let place = match source {
            FileSource::Bytes(bytes) => {
                let kept = kept_name(name, bytes);
                out.kept.insert(kept.clone(), Some(bytes.clone()));
                Place::Kept(kept)
            }
            FileSource::Path(path) => match name_in(path, out.files()) {
                Some(kept) => {
                    out.kept.entry(kept.clone()).or_default();
                    Place::Kept(kept)
                }
                // A path on macOS is always UTF-8.
                None => Place::Path(path.to_string_lossy().into_owned()),
            },
            FileSource::Server { .. } => Place::Server,
        };
        id.write(out);
        name.write(out);
        size.write(out);
        place.write(out);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        Ok(Self {
            id: FileId::read(from)?,
            name: Arc::read(from)?,
            size: u64::read(from)?,
            source: match Place::read(from)? {
                Place::Path(path) => FileSource::Path(Path::new(&path).into()),
                Place::Kept(name) if is_kept_name(&name) => {
                    FileSource::Path(from.files().join(&*name).into())
                }
                Place::Kept(_) => return Err(Damage),
                Place::Server => FileSource::Server { picture: None },
            },
        })
    }
}

/// The name of a file of ours, if it is one.
fn name_in(path: &Path, files: &Path) -> Option<Arc<str>> {
    let name = path.strip_prefix(files).ok()?.to_str()?;
    is_kept_name(name).then(|| name.into())
}

/// The same content gets the same name, so it is kept once. The ending tells
/// other programs what it is.
pub(crate) fn kept_name(name: &str, bytes: &[u8]) -> Arc<str> {
    let ending = name
        .rsplit_once('.')
        .map(|(_, ending)| ending.to_lowercase());
    let ending = ending.filter(|ending| {
        (1..=LONGEST_ENDING).contains(&ending.len()) && ending.bytes().all(is_plain)
    });
    let stem = stem_of(bytes);
    match ending {
        Some(ending) => format!("{stem}.{ending}").into(),
        None => stem.into(),
    }
}

fn stem_of(bytes: &[u8]) -> String {
    format!("{:016x}-{:x}", sum(bytes), bytes.len())
}

/// The sum in the name of a file, if we could have given it that name.
pub(crate) fn sum_in(path: &Path) -> Option<u64> {
    let name = path
        .file_name()?
        .to_str()
        .filter(|name| is_kept_name(name))?;
    let (sum, _) = name.split_once('-').filter(|(sum, _)| sum.len() == 16)?;
    u64::from_str_radix(sum, 16).ok()
}

/// Whether a name can only be a file directly in our folder.
pub(crate) fn is_kept_name(name: &str) -> bool {
    let (stem, ending) = name.split_once('.').unwrap_or((name, ""));
    let is_stem = |it: u8| is_plain(it) || it == b'-';
    !stem.is_empty() && stem.bytes().all(is_stem) && ending.bytes().all(is_plain)
}

const fn is_plain(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

/// FNV-1a. Finds damage, not intent.
pub(crate) fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

fn unix_seconds(time: SystemTime) -> u64 {
    // An error means that the clock of the computer is before 1970.
    time.duration_since(UNIX_EPOCH).map_or(0, |it| it.as_secs())
}

impl WorkClock {
    /// Goes on from a number of seconds of the mock calendar.
    fn resuming(seconds: u64) -> Self {
        let origin = u32::try_from(seconds / 60).unwrap_or_default();
        let clock = Self::starting_at(Moment::new(0, 0, 0).plus_minutes(origin));
        clock.begun(Duration::from_secs(seconds % 60))
    }
}

impl Workspace {
    /// Everything, also the other workspaces. `files` is the folder where
    /// pasted files belong.
    pub fn snapshot(&self, files: &Path) -> Snapshot {
        let mut out = Writer::new(files);
        self.write(&mut out);
        let (body, kept): (_, Kept) = out.finish();
        let pasted = kept.into_iter();
        Snapshot {
            body,
            seconds: self.clock.seconds(),
            pasted: pasted
                .map(|(name, bytes)| KeptFile { name, bytes })
                .collect(),
        }
    }

    /// Checks what the interface takes for granted.
    fn repair_and_check(&mut self) -> bool {
        self.index_members();
        let mut ordered = self.task_order.clone();
        ordered.sort_unstable();
        let count = ordered.len();
        ordered.dedup();
        let counters = [
            self.next_task,
            self.next_entry,
            self.next_message,
            self.next_section,
            self.next_keep,
            self.robots.next_run,
            self.opened,
        ];
        let is_vacant = self.id == WorkspaceId::VACANT;
        // Nobody is in the vacant one.
        (is_vacant || self.member(self.me).is_some())
            // A guest on a server may be in none.
            && (self.is_on_server() || !self.conversations.is_empty())
            && count == ordered.len()
            // A new task must not take the place of one that is there. On a
            // server the counter is not used.
            && (self.is_on_server() || ordered.last().is_none_or(|last| last.0 < self.next_task))
            && self.tasks.iter().all(|(id, task)| *id == task.id)
            && self
                .tasks
                .keys()
                .all(|id| ordered.binary_search(id).is_ok())
            && counters.into_iter().all(|next| next < MOST / 2)
            && (is_vacant || self.id.0 < MOST_WORKSPACES)
            && self
                .spent_numbers
                .values()
                .all(|spent| *spent < MOST_NUMBER)
            && self.parked.iter_mut().all(|other| {
                other.id != self.id && other.parked.is_empty() && other.repair_and_check()
            })
    }

    /// Ends what cannot outlive the application, then lets the time pass.
    fn go_on(&mut self, seconds: u64, away: u64) -> usize {
        for data in &mut self.parked {
            data.wake(seconds, away);
        }
        self.wake(seconds, away);
        self.follow_time()
    }

    /// Does what became due, and returns how many messages went out. Nothing
    /// happens while nobody is signed in.
    pub(crate) fn follow_time(&mut self) -> usize {
        if !self.is_signed_in() {
            return 0;
        }
        self.follow_clock();
        self.send_due().len()
    }

    /// Makes up for the time that the computer slept, given what its clock says
    /// now. Returns whether that was noticeable.
    pub fn catch_up(&mut self, now: SystemTime) -> bool {
        let slept = self.clock.slept(now).as_secs().min(LONGEST_AWAY);
        if slept < 60 {
            return false;
        }
        let seconds = self.clock.seconds();
        self.end_calls(slept);
        self.set_clock(WorkClock::resuming(seconds + slept));
        self.follow_time();
        true
    }

    fn wake(&mut self, seconds: u64, away: u64) {
        self.set_clock(WorkClock::resuming(seconds));
        self.leave_call();
        self.end_calls(away);
        self.company.forget_moment();
        self.remind_again();
        self.set_clock(WorkClock::resuming(seconds + away));
    }

    /// Ends the calls that did not last while nobody was here for some seconds.
    /// A server does that itself.
    fn end_calls(&mut self, away: u64) {
        if self.is_on_server() {
            return;
        }
        let calls = self.calls.iter().filter(|call| match call.state {
            CallState::Ringing | CallState::Coming => true,
            CallState::Running => away > LONGEST_CALL,
            CallState::Over(_) => false,
        });
        let calls: Vec<_> = calls.map(|call| call.id).collect();
        for id in calls {
            self.close_call(id);
        }
    }
}
