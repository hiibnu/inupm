//! The file of one copy. Everything is in one, because a cursor without its
//! records, or a queue without its cursor, would be a lie.

use std::sync::Arc;

use inupm_protocol as wire;
use serde::{Deserialize, Serialize};
use wire::{
    Capability, DraftPlace, Epoch, IdMint, RECORDS, Record, RecordKey, Replaced, ReplacedSection,
    ReplacedTag, SHOWN_FROM, Seq, Stretch,
};

use super::{
    Replica, Unsent,
    base::Base,
    bin::{Bin, Gone},
    inbox::Kept,
    own::{Own, OwnFact, OwnSetting},
    queue::Entry,
};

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

/// The sums of what was pasted for the workspace of a copy, whatever version
/// wrote its records. Nothing if nobody can tell.
pub fn pasted_for(bytes: &[u8]) -> Vec<u64> {
    #[derive(Deserialize)]
    struct Pasted {
        #[serde(default)]
        pasted: Vec<u64>,
    }
    serde_json::from_slice(bytes).map_or_else(|_| Vec::new(), |it: Pasted| it.pasted)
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
    settings: Vec<OwnSetting>,
    #[serde(default)]
    mint: IdMint,
    #[serde(default)]
    unsent: Vec<Unsent>,
    #[serde(default)]
    aliases: Vec<Replaced>,
    #[serde(default)]
    tag_aliases: Vec<ReplacedTag>,
    #[serde(default)]
    section_aliases: Vec<ReplacedSection>,
    #[serde(default)]
    taken_over: bool,
    #[serde(default)]
    draft_versions: Vec<(DraftPlace, Seq)>,
    #[serde(default)]
    facts: Vec<OwnFact>,
    #[serde(default)]
    pasted: Vec<u64>,
    /// Nothing before it is told, also if an older version did not say so.
    #[serde(default)]
    told_to: Option<Seq>,
    #[serde(default)]
    jumped: Option<(Seq, Seq)>,
}

/// Belongs to one version of the records.
#[derive(Serialize, Deserialize)]
struct Copied {
    base: Vec<Record>,
    /// How far back every conversation in it goes.
    #[serde(default)]
    tails: Vec<Stretch>,
    #[serde(default)]
    bin: Vec<Record>,
    #[serde(default)]
    parts: Vec<Gone>,
    #[serde(default)]
    inbox: Kept,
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
    /// Whether this device had everything once, even if it cannot show that
    /// any more.
    pub fn was_loaded(&self) -> bool {
        self.epoch.is_some()
    }

    /// The content of its file. The clone of a replica shares its records, so
    /// this can happen in the background.
    pub fn to_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(&Whole {
            format: FORMAT,
            records: self.records,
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
                settings: self.settings.clone(),
                mint: self.mint,
                unsent: self.unsent.clone(),
                aliases: self.aliases.clone(),
                tag_aliases: self.tag_aliases.clone(),
                section_aliases: self.section_aliases.clone(),
                taken_over: self.taken_over,
                draft_versions: self.versions_in_order(),
                facts: self.facts.clone(),
                pasted: self.pasted.clone(),
                told_to: Some(self.telling.told_to),
                jumped: self.telling.jumped,
            },
            copied: Copied {
                base: self.base.records(),
                tails: self.base.tails(),
                bin: self.bin.records(),
                parts: self.bin.parts.clone(),
                inbox: self.base.inbox.kept(),
            },
        })
    }

    /// The same every time, so that the same copy is the same file.
    fn versions_in_order(&self) -> Vec<(DraftPlace, Seq)> {
        let versions = self.drafts.versions.iter();
        let mut versions: Vec<_> = versions.map(|(place, seq)| (*place, *seq)).collect();
        versions.sort_unstable();
        versions
    }

    /// Reads what [`Self::to_bytes`] wrote. Records of another version have
    /// holes in them, so a snapshot is needed. Until it came, those of a recent
    /// version are shown, and of any other only the rest counts.
    pub fn read(bytes: &[u8]) -> Result<Self, CopyDamage> {
        let head: Head = serde_json::from_slice(bytes)?;
        if head.format > FORMAT {
            return Err(CopyDamage::Newer);
        }
        let kept: Lasting = serde_json::from_slice(bytes)?;
        let is_shown = (SHOWN_FROM..=RECORDS).contains(&head.records);
        let copied = if is_shown {
            serde_json::from_slice(bytes)?
        } else {
            Copied {
                base: Vec::new(),
                tails: Vec::new(),
                bin: Vec::new(),
                parts: Vec::new(),
                inbox: Kept::default(),
            }
        };
        let mut replica = Self::new(kept.server.into(), kept.workspace, kept.me);
        replica.epoch = kept.epoch;
        replica.cursor = kept.cursor;
        replica.capabilities = kept.capabilities;
        replica.queue = kept.queue;
        replica.bin = Bin::from_parts(kept.deleted, copied.bin, copied.parts);
        replica.own = kept.own;
        replica.settings = kept.settings;
        replica.mint = kept.mint;
        replica.unsent = kept.unsent;
        replica.aliases = kept.aliases;
        replica.tag_aliases = kept.tag_aliases;
        replica.facts = kept.facts;
        replica.pasted = kept.pasted;
        // Zero has nothing in it and is no version, whatever happens next.
        replica.records = if is_shown { head.records } else { 0 };
        replica.section_aliases = kept.section_aliases;
        replica.taken_over = kept.taken_over;
        replica.drafts.versions = kept.draft_versions.into_iter().collect();
        replica.telling.told_to = kept.told_to.unwrap_or(kept.cursor);
        replica.telling.jumped = kept.jumped;
        replica.base = Base::from_records(copied.base, &copied.tails);
        Arc::make_mut(&mut replica.base.inbox).go_on(copied.inbox);
        replica.rebuild();
        Ok(replica)
    }
}
