//! What a workspace on a server carries itself: the tie to its copy, and what
//! it takes to make IDs that no other device makes.

use inupm_protocol::{Capability, ContentId, IdMint};

use crate::{
    EmojiId, FileId, MessageId, ProjectId, StepId, TaskId, WorkClock, Workspace, clock::real_time,
};

/// Ties a screen to the [`Replica`](super::Replica) that it shows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    /// Random, and never stored.
    pub mark: u128,
    /// Counts what the replica did with the screen, so a clone from before does
    /// not pass for it.
    pub turn: u64,
    pub mint: IdMint,
    /// Where the random bits of the IDs come from.
    pub dice: u64,
    /// One bit for each thing that the server can do.
    pub offers: u64,
    /// Whether the server keeps what the member sets up for themselves, and has
    /// what this device kept until then.
    pub has_own: bool,
}

/// The bits of what a server says that it can do.
pub(super) fn bits_of(capabilities: &[Capability]) -> u64 {
    capabilities
        .iter()
        .map(|it| bit_of(*it))
        .fold(0, |all, it| all | it)
}

const fn bit_of(capability: Capability) -> u64 {
    match capability {
        Capability::Unknown => 0,
        known => 1 << known as u32,
    }
}

impl Link {
    /// `SplitMix64`. The bits only keep two devices apart that make an ID in
    /// the same millisecond.
    fn roll(&mut self) -> u64 {
        self.dice = self.dice.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut it = self.dice;
        it = (it ^ (it >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        it = (it ^ (it >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        it ^ (it >> 31)
    }
}

impl Workspace {
    /// Whether a server decides about it. Then nothing happens in it by itself:
    /// the server runs the rules, the schedules, and the reminders.
    pub fn is_on_server(&self) -> bool {
        self.id.is_on_server()
    }

    /// Whether something can be done here at all. On this computer alone
    /// everything can, and elsewhere only what the server knows. Whatever is
    /// not there stays hidden, because it would be gone again at once.
    pub fn offers(&self, what: Capability) -> bool {
        !self.is_on_server() || self.link.is_some_and(|it| it.offers & bit_of(what) != 0)
    }

    /// Goes on with a clock, in the time that belongs to this workspace.
    pub(crate) fn set_clock(&mut self, clock: WorkClock) {
        let utc_offset = self.is_on_server().then_some(self.utc_offset);
        self.clock = clock.showing(utc_offset);
    }

    fn mint(&mut self) -> Option<ContentId> {
        let link = self.link.as_mut()?;
        let random = link.roll();
        Some(link.mint.next(real_time(), random))
    }

    /// An ID that no other device makes, or nothing where this computer alone
    /// counts.
    pub(crate) fn mint_id(&mut self) -> Option<u64> {
        self.mint().map(ContentId::get)
    }

    /// The same for a project, whose IDs are shorter.
    pub(crate) fn mint_project(&mut self) -> Option<ProjectId> {
        let link = self.link.as_mut()?;
        let random = link.roll();
        Some(ProjectId(link.mint.next_project(real_time(), random).get()))
    }

    pub(crate) fn next_message_id(&mut self) -> MessageId {
        MessageId(self.mint_id().unwrap_or_else(|| {
            self.next_message += 1;
            self.next_message - 1
        }))
    }

    pub(crate) fn next_file_id(&mut self) -> FileId {
        let id = self.mint_id();
        FileId(id.unwrap_or_else(|| self.next_keep()))
    }

    pub(crate) fn next_step_id(&mut self) -> StepId {
        let id = self.mint_id();
        StepId(id.unwrap_or_else(|| self.next_entry()))
    }

    pub(crate) fn next_emoji_id(&mut self) -> EmojiId {
        let id = self.mint_id();
        EmojiId(id.unwrap_or_else(|| self.next_keep()))
    }

    pub(crate) fn next_task_id(&mut self) -> TaskId {
        TaskId(self.mint_id().unwrap_or_else(|| {
            self.next_task += 1;
            self.next_task - 1
        }))
    }
}
