//! Workspaces that come from a server and go, and conversations in them that get
//! another name.

use std::sync::Arc;

use inupm_protocol as wire;
use wire::{Replaced, ReplacedSection, ReplacedTag};

use super::{Replica, SERVER, UnsentPlace, rename};
use crate::{ConversationId, DraftPlace, MemberId, Moment, Workspace, WorkspaceId};

/// The file of the workspace is never older than so many conversations.
const MOST_ALIASES: usize = 100;

impl Replica {
    /// Somebody else was first to start a conversation, so everything here means
    /// that one from now on.
    pub(super) fn replace(&mut self, it: Replaced) {
        if it.from == it.to || self.aliases.contains(&it) {
            return;
        }
        self.revision += 1;
        rename::rename(&mut self.queue, it.from, it.to, self.revision);
        for unsent in &mut self.unsent {
            match &mut unsent.place {
                UnsentPlace::Message { conversation }
                | UnsentPlace::Reply { conversation, .. }
                | UnsentPlace::Purpose { conversation }
                    if *conversation == it.from =>
                {
                    *conversation = it.to;
                }
                _ => {}
            }
        }
        self.aliases.retain(|other| other.from != it.from);
        self.aliases.push(it);
        let extra = self.aliases.len().saturating_sub(MOST_ALIASES);
        self.aliases.drain(..extra);
        self.moves.push(it);
    }

    /// Somebody else was first to give a name to a tag.
    pub(super) fn replace_tag(&mut self, it: ReplacedTag) {
        if it.from == it.to || self.tag_aliases.contains(&it) {
            return;
        }
        self.revision += 1;
        rename::rename_tag(&mut self.queue, it.from, it.to, self.revision);
        self.tag_aliases.retain(|other| other.from != it.from);
        self.tag_aliases.push(it);
        let extra = self.tag_aliases.len().saturating_sub(MOST_ALIASES);
        self.tag_aliases.drain(..extra);
    }
}

impl Replica {
    /// A section with this name was there already, made by another device.
    pub(super) fn replace_section(&mut self, it: ReplacedSection) {
        if it.from == it.to || self.section_aliases.contains(&it) {
            return;
        }
        self.revision += 1;
        rename::rename_section(&mut self.queue, it.from, it.to, self.revision);
        self.section_aliases.retain(|other| other.from != it.from);
        self.section_aliases.push(it);
        let extra = self.section_aliases.len().saturating_sub(MOST_ALIASES);
        self.section_aliases.drain(..extra);
    }

    /// A section that became another one can be made after all, once the other
    /// one is deleted. Then it stands for itself.
    pub(super) fn forget_section_aliases(&mut self) {
        let sections = &self.base.personal.sections;
        self.section_aliases
            .retain(|it| sections.iter().all(|own| own.id != it.from));
    }
}

impl Workspace {
    /// Lets everything that only this device knows about a conversation belong
    /// to another one, and takes the first one away. Returns whether there was
    /// anything.
    pub(super) fn move_chat(&mut self, from: ConversationId, to: ConversationId) -> bool {
        let mut is_changed = self.move_draft(from, to);
        let Some(ix) = self.conversations.iter().position(|chat| chat.id == from) else {
            return is_changed;
        };
        is_changed = true;
        if self.conversation(to).is_none() {
            self.conversations[ix].id = to;
            self.arrangement.rename(from, to);
            return is_changed;
        }
        let old = self.conversations.remove(ix);
        self.arrangement.remove(from);
        if let Some(chat) = self.conversation_mut(to) {
            chat.mine.is_starred |= old.mine.is_starred;
            chat.mine.section = chat.mine.section.or(old.mine.section);
            chat.mine.tab = old.mine.tab;
        }
        is_changed
    }

    fn move_draft(&mut self, from: ConversationId, to: ConversationId) -> bool {
        let mut is_changed = false;
        for draft in &mut self.drafts {
            if let DraftPlace::Thread(chat, _) = &mut draft.place
                && *chat == from
            {
                *chat = to;
                is_changed = true;
            }
        }
        for mark in &mut self.draft_marks {
            if let DraftPlace::Thread(chat, _) = &mut mark.place
                && *chat == from
            {
                *chat = to;
            }
        }
        let place = DraftPlace::Chat(from);
        self.draft_marks.retain(|mark| mark.place != place);
        let Some(old) = self.drop_draft(place) else {
            return is_changed;
        };
        let place = DraftPlace::Chat(to);
        let (text, mut files) = match self.drop_draft(place) {
            Some(known) if known.text.trim().is_empty() => (old.text.to_string(), known.files),
            Some(known) if old.text.trim().is_empty() => (known.text.to_string(), known.files),
            Some(known) => (format!("{}\n{}", known.text, old.text), known.files),
            None => (old.text.to_string(), Vec::new()),
        };
        files.extend(old.files);
        self.resume(place, &text, files)
    }
}

impl Workspace {
    /// Opens a workspace on a server, which has nothing in it before
    /// [`Replica::attach`]. One that is here already keeps what only this
    /// computer knows about it, unless it is that of another member.
    pub fn open_shared(&mut self, replica: &Replica) -> bool {
        let (id, me) = (replica.workspace(), replica.me());
        if !id.is_on_server() {
            return false;
        }
        self.parked.retain(|it| it.id != id || it.me == me);
        // The session of the server opens it, whoever was in here before.
        let known = self.account.email.clone();
        let email = if known.is_empty() {
            SERVER.into()
        } else {
            known
        };
        self.let_in(&email);
        if self.id == id && self.me == me {
            self.owner = email;
            return true;
        }
        let ix = self.parked.iter().position(|it| it.id == id);
        let next = ix.map(|ix| self.parked.remove(ix));
        let mut next = next.unwrap_or_else(|| {
            let mut new = Self::empty(id, "", me, self.clock);
            new.floor = Arc::new(crate::Floor::small(&[me]));
            new
        });
        next.owner = email;
        self.open(next);
        self.parked
            .retain(|it| it.id != id && it.id != WorkspaceId::VACANT);
        true
    }

    /// Opens nothing, for someone who is in no workspace of the server yet.
    /// What was open waits, so nothing in it goes on by itself.
    pub fn open_vacant(&mut self) {
        if self.id == WorkspaceId::VACANT {
            return;
        }
        self.parked.retain(|it| it.id != WorkspaceId::VACANT);
        let mut vacant = Self::empty(WorkspaceId::VACANT, "", MemberId(1), self.clock);
        vacant.owner = self.account.email.clone();
        self.open(vacant);
    }

    /// When something happened, in the time of this workspace.
    pub fn moment_of(&self, at: wire::Timestamp) -> Moment {
        Moment::of(at, self.utc_offset)
    }

    /// Texts in a workspace that someone began and never sent.
    pub fn drafts_in(&self, id: WorkspaceId) -> usize {
        let mut all = self.all().filter(|it| it.id == id);
        all.next().map_or(0, |it| it.drafts.len())
    }

    /// Whose session of the server it is from now on.
    pub fn set_account(&mut self, email: &str) {
        self.let_in(&email.into());
    }

    /// Takes everything of a server out of this computer, also what is open.
    pub fn forget_servers(&mut self) {
        self.open_vacant();
        self.parked.retain(|it| !it.id.is_on_server());
        self.set_account("");
        // The vacant one was made for the account that goes.
        self.owner = self.account.email.clone();
    }

    /// Whether it is open or waits in the open one.
    pub fn holds_workspace(&self, id: WorkspaceId) -> bool {
        self.all().any(|it| it.id == id)
    }

    /// Nothing keeps this one up to date any more, so nobody can go on in it.
    pub fn unlink(&mut self, id: WorkspaceId) {
        if self.id == id {
            self.link = None;
        }
        for parked in self.parked.iter_mut().filter(|it| it.id == id) {
            parked.link = None;
        }
    }

    /// Leaves a workspace on a server that nothing keeps up to date, because
    /// what someone did in it would go nowhere. Without another one of the same
    /// account they have to sign in. False if there is none at all.
    pub fn leave_unlinked(&mut self) -> bool {
        if !self.is_on_server() || self.link.is_some() {
            return true;
        }
        let parked = self.parked.iter().enumerate();
        let local = parked.filter(|(_, it)| !it.is_on_server());
        let is_mine = |it: &Self| it.owner == self.account.email;
        let last = local.max_by_key(|(_, it)| (is_mine(it), it.opened));
        let Some((ix, is_mine)) = last.map(|(ix, it)| (ix, is_mine(it))) else {
            return false;
        };
        let next = self.parked.remove(ix);
        self.open(next);
        if !is_mine {
            self.sign_out();
            self.account.email = "".into();
        }
        true
    }
}
