//! The records of teams, of rooms for meetings, of requests for approval, and of what a member sets up
//! for themselves. The copy of the server and the view hold them in the same
//! shape. See `backend/docs/ARCHITECTURE.md`, sections 56, 58 to 61, 85, and 111.

use std::collections::BTreeMap;

use inupm_protocol as wire;
use wire::{
    ApprovalId, ConversationId, DraftPlace, MessageId, Record, RecordKey, RoomId, Scope, TeamId,
    ViewId,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Personal {
    pub teams: BTreeMap<TeamId, wire::Team>,
    pub rooms: BTreeMap<RoomId, wire::MeetingRoom>,
    /// Missing if nothing is chosen for a conversation.
    pub choices: BTreeMap<ConversationId, wire::ChatChoice>,
    pub settings: Option<wire::Settings>,
    /// In their order.
    pub sections: Vec<wire::Section>,
    pub views: BTreeMap<ViewId, wire::SavedView>,
    pub drafts: BTreeMap<DraftPlace, wire::Draft>,
    pub scheduled: BTreeMap<MessageId, wire::Scheduled>,
    /// Only those that this person asked for or answers.
    pub approvals: BTreeMap<ApprovalId, wire::Approval>,
}

impl Personal {
    /// Hands back what is no record of this kind.
    pub fn put(&mut self, record: Record) -> Option<Record> {
        match record {
            Record::Team(it) => _ = self.teams.insert(it.id, it),
            Record::MeetingRoom(it) => _ = self.rooms.insert(it.id, it),
            Record::ChatChoice(it) => _ = self.choices.insert(it.conversation, it),
            Record::Settings(it) => self.settings = Some(it),
            Record::Section(it) => {
                self.sections.retain(|other| other.id != it.id);
                let place = (it.rank, it.id);
                let sections = &self.sections;
                let ix = sections.partition_point(|other| (other.rank, other.id) < place);
                self.sections.insert(ix, it);
            }
            Record::SavedView(it) => _ = self.views.insert(it.id, it),
            // One of a kind that this version does not know.
            Record::Draft(it) if it.place == DraftPlace::Unknown => {}
            Record::Draft(it) => _ = self.drafts.insert(it.place, it),
            Record::Scheduled(it) => _ = self.scheduled.insert(it.message, it),
            Record::Approval(it) => _ = self.approvals.insert(it.id, it),
            other => return Some(other),
        }
        None
    }

    pub fn remove(&mut self, key: RecordKey) {
        match key {
            RecordKey::Team { id } => _ = self.teams.remove(&id),
            RecordKey::MeetingRoom { id } => _ = self.rooms.remove(&id),
            RecordKey::ChatChoice { conversation } => _ = self.choices.remove(&conversation),
            RecordKey::Settings => self.settings = None,
            RecordKey::Section { id } => self.sections.retain(|it| it.id != id),
            RecordKey::SavedView { id } => _ = self.views.remove(&id),
            RecordKey::Draft { place } => _ = self.drafts.remove(&place),
            RecordKey::Scheduled { message } => _ = self.scheduled.remove(&message),
            RecordKey::Approval { id } => _ = self.approvals.remove(&id),
            _ => {}
        }
    }

    /// What of it belongs to a scope goes. A choice goes with its conversation.
    pub fn lose(&mut self, scope: Scope) {
        match scope {
            Scope::Workspace => {
                self.teams.clear();
                self.rooms.clear();
            }
            Scope::Conversation { id } => _ = self.choices.remove(&id),
            Scope::Own => {
                self.settings = None;
                self.sections.clear();
                self.views.clear();
                self.drafts.clear();
                self.scheduled.clear();
                self.approvals.clear();
            }
            Scope::Project { .. } | Scope::Goals | Scope::Unknown => {}
        }
    }

    pub fn records(&self) -> impl Iterator<Item = Record> {
        let teams = self.teams.values().cloned().map(Record::Team);
        let rooms = self.rooms.values().cloned().map(Record::MeetingRoom);
        let choices = self.choices.values().copied().map(Record::ChatChoice);
        let settings = self.settings.iter().cloned().map(Record::Settings);
        let sections = self.sections.iter().cloned().map(Record::Section);
        let views = self.views.values().cloned().map(Record::SavedView);
        let drafts = self.drafts.values().cloned().map(Record::Draft);
        let scheduled = self.scheduled.values().cloned().map(Record::Scheduled);
        let own = settings.chain(sections).chain(views).chain(drafts);
        let approvals = self.approvals.values().cloned().map(Record::Approval);
        let own = own.chain(scheduled).chain(approvals);
        teams.chain(rooms).chain(choices).chain(own)
    }

    /// Where a message that waits will go.
    pub fn place_of(&self, id: MessageId) -> Option<(ConversationId, Option<MessageId>)> {
        let waiting = self.scheduled.get(&id)?;
        Some((waiting.conversation, waiting.thread))
    }
}
