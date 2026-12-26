//! The file of one copy. Everything is in one, because a cursor without its
//! records, or a queue without its cursor, would be a lie.

use inupm_protocol as wire;
use serde::{Deserialize, Serialize};
use wire::{Capability, Epoch, IdMint, RECORDS, Record, RecordKey, Seq};

use super::{Replica, Unsent, base::Base, bin::Bin, diff::Own, queue::Entry, view::View};

/// Goes up only when an older version could not make sense of a file.
const FORMAT: u32 = 1;

/// Why the file of a copy cannot be read. The server still has everything but
/// the queue, so the file is moved aside and never deleted.
#[derive(Debug, thiserror::Error)]
pub enum CopyDamage {
    #[error("the copy of the workspace is damaged")]
    Broken(#[from] serde_json::Error),
    #[error("a later version of the application wrote the copy")]
    Newer,
}

/// Enough to know how to read the rest.
#[derive(Deserialize)]
struct Head {
    format: u32,
    records: u32,
}

/// What stays readable whatever became of the records.
#[derive(Serialize, Deserialize)]
struct Lasting {
    server: String,
    workspace: wire::WorkspaceId,
    me: wire::MemberId,
    #[serde(default)]
    epoch: Option<Epoch>,
    #[serde(default)]
    cursor: Seq,
    #[serde(default)]
    capabilities: Vec<Capability>,
    #[serde(default)]
    queue: Vec<Entry>,
    #[serde(default)]
    deleted: Vec<RecordKey>,
    #[serde(default)]
    own: Vec<Own>,
    #[serde(default)]
    mint: IdMint,
    #[serde(default)]
    unsent: Vec<Unsent>,
}

/// Belongs to one version of the records.
#[derive(Serialize, Deserialize)]
struct Copied {
    base: Vec<Record>,
    #[serde(default)]
    bin: Vec<Record>,
}

#[derive(Serialize)]
struct Whole {
    format: u32,
    records: u32,
    #[serde(flatten)]
    lasting: Lasting,
    #[serde(flatten)]
    copied: Copied,
}

impl Replica {
    /// The content of its file. The clone of a replica shares its records, so
    /// this can happen in the background.
    pub fn to_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(&Whole {
            format: FORMAT,
            records: if self.is_outdated { 0 } else { RECORDS },
            lasting: Lasting {
                server: self.server.to_string(),
                workspace: self.workspace,
                me: self.me,
                epoch: self.epoch,
                cursor: self.cursor,
                capabilities: self.capabilities.clone(),
                queue: self.queue.clone(),
                deleted: self.bin.keys(),
                own: self.own.clone(),
                mint: self.mint,
                unsent: self.unsent.clone(),
            },
            copied: Copied {
                base: self.base.records(),
                bin: self.bin.records(),
            },
        })
    }

    /// Reads what [`Self::to_bytes`] wrote. Records of another version have
    /// holes in them, so then only the rest counts and a snapshot is needed.
    pub fn read(bytes: &[u8]) -> Result<Self, CopyDamage> {
        let head: Head = serde_json::from_slice(bytes)?;
        if head.format > FORMAT {
            return Err(CopyDamage::Newer);
        }
        let kept: Lasting = serde_json::from_slice(bytes)?;
        let is_outdated = head.records != RECORDS;
        let copied = if is_outdated {
            Copied {
                base: Vec::new(),
                bin: Vec::new(),
            }
        } else {
            serde_json::from_slice(bytes)?
        };
        let mut replica = Self::new(kept.server.into(), kept.workspace, kept.me);
        replica.epoch = kept.epoch;
        replica.cursor = kept.cursor;
        replica.capabilities = kept.capabilities;
        replica.queue = kept.queue;
        replica.bin = Bin::from_parts(kept.deleted, copied.bin);
        replica.own = kept.own;
        replica.mint = kept.mint;
        replica.unsent = kept.unsent;
        replica.is_outdated = is_outdated;
        replica.base = Base::from_records(copied.base);
        replica.view = View::of(&replica.base, replica.me.into());
        replica.rebuild();
        Ok(replica)
    }
}
