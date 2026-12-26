//! Who runs the workspace, and who no longer works in it.

use crate::codec::stored;
use crate::{
    Access, AuditKind, ChatChange, ChatLine, Conversation, ConversationId, ConversationKind,
    Member, MemberId, Permission, Workspace,
    chat_changes::{Fact, Value},
    sync::wish,
};
use inupm_protocol::Command;

/// Something about a member that others decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    Access(Access),
    IsActive(bool),
}

/// One change of a member, with all it takes to take it back.
#[derive(Clone, Debug)]
pub struct StaffChange(Kind);

#[derive(Clone, Debug)]
enum Kind {
    Here {
        ticket: usize,
        chats: Vec<ChatChange>,
    },
    /// The server was asked for it, and nothing here changed.
    Asked {
        id: MemberId,
        /// The role before and after, if that is what changes.
        access: Option<(Access, Access)>,
    },
}

impl StaffChange {
    /// Whether it waits for a server.
    pub fn is_asked(&self) -> bool {
        matches!(self.0, Kind::Asked { .. })
    }

    pub fn can_undo(&self) -> bool {
        !matches!(self.0, Kind::Asked { access: None, .. })
    }
}

impl Workspace {
    /// People who no longer work here, in the order of the others.
    pub fn former_members(&self) -> &[Member] {
        &self.former_members
    }

    /// Whether someone works here now.
    pub fn is_active(&self, id: MemberId) -> bool {
        self.member_ix.contains_key(&id)
    }

    fn owners(&self) -> usize {
        let members = self.members.iter();
        members.filter(|it| it.access == Access::Owner).count()
    }

    fn is_last_owner(&self, id: MemberId) -> bool {
        self.access_of(id) == Access::Owner && self.is_active(id) && self.owners() == 1
    }

    /// Whether the current member may decide about someone. Only owners decide
    /// about owners.
    fn can_manage_member(&self, id: MemberId) -> bool {
        self.may(Permission::ManageMembers)
            && (self.access_of(id) != Access::Owner || self.may(Permission::ManageOwners))
    }

    /// Whether the current member may give someone another role. There is always
    /// an owner.
    pub fn can_set_access(&self, id: MemberId, to: Access) -> bool {
        self.is_active(id)
            && self.can_manage_member(id)
            && (to != Access::Owner || self.may(Permission::ManageOwners))
            && (to == Access::Owner || !self.is_last_owner(id))
            && !self.waits_for(id)
    }

    pub fn set_access(&mut self, id: MemberId, to: Access) -> Option<StaffChange> {
        let from = self.member(id)?.access;
        if from == to || !self.can_set_access(id, to) {
            return None;
        }
        if self.is_on_server() {
            let command = wish::set_access(id, to, None)?;
            return self.ask(command, id, Some((from, to)));
        }
        Some(self.change_standing(id, Standing::Access(from), Standing::Access(to), Vec::new()))
    }

    /// Whether the current member may end someone's work here. Nobody does that
    /// to themselves.
    pub fn can_deactivate(&self, id: MemberId) -> bool {
        id != self.me && self.is_active(id) && self.can_manage_member(id) && !self.waits_for(id)
    }

    pub fn can_restore(&self, id: MemberId) -> bool {
        !self.is_active(id)
            && self.member(id).is_some()
            && self.can_manage_member(id)
            && !self.waits_for(id)
    }

    /// Ends someone's work here. They leave every channel and group, while
    /// their messages and tasks stay.
    pub fn deactivate(&mut self, id: MemberId) -> Option<StaffChange> {
        if !self.can_deactivate(id) {
            return None;
        }
        if self.is_on_server() {
            let member = id.on_wire()?;
            return self.ask(Command::DeactivateMember { member }, id, None);
        }
        let chats: Vec<_> = self
            .conversations
            .iter()
            .filter(|chat| chat.members.contains(&id))
            .filter(|chat| !matches!(chat.kind, ConversationKind::Direct(_)))
            .map(|chat| (chat.id, self.farewell(chat, id)))
            .collect();
        let chats = chats.into_iter();
        let chats =
            chats.filter_map(|(chat, (facts, events))| self.change_chat(chat, facts, events));
        let chats = chats.collect();
        Some(self.change_standing(
            id,
            Standing::IsActive(true),
            Standing::IsActive(false),
            chats,
        ))
    }

    /// What changes about a conversation when someone goes. If nobody else
    /// looks after it, whoever has been in it longest does from now on.
    fn farewell(&self, chat: &Conversation, id: MemberId) -> (Vec<(Fact, Value)>, Vec<ChatLine>) {
        let mut facts = vec![
            (Fact::Manager(id), Value::Is(false)),
            (Fact::Member(id), Value::Is(false)),
        ];
        let mut events = Vec::new();
        let is_only_manager = self.managers(chat).eq([id]);
        let heir = chat.members.iter().copied().find(|it| *it != id);
        if let Some(heir) = heir.filter(|_| is_only_manager) {
            facts.push((Fact::Manager(heir), Value::Is(true)));
            events.push(ChatLine::Manager(heir, true));
        }
        (facts, events)
    }

    /// Lets someone work here again. They return to no channel by themselves,
    /// because others may have changed who belongs there.
    pub fn restore_member(&mut self, id: MemberId) -> Option<StaffChange> {
        if !self.can_restore(id) {
            return None;
        }
        if self.is_on_server() {
            let member = id.on_wire()?;
            return self.ask(Command::RestoreMember { member }, id, None);
        }
        let (from, to) = (Standing::IsActive(false), Standing::IsActive(true));
        Some(self.change_standing(id, from, to, Vec::new()))
    }

    fn ask(
        &mut self,
        command: Command,
        id: MemberId,
        access: Option<(Access, Access)>,
    ) -> Option<StaffChange> {
        let is_on_its_way = self.wish(command);
        is_on_its_way.then_some(StaffChange(Kind::Asked { id, access }))
    }

    fn change_standing(
        &mut self,
        id: MemberId,
        from: Standing,
        to: Standing,
        chats: Vec<ChatChange>,
    ) -> StaffChange {
        let aspect = matches!(to, Standing::IsActive(_));
        let ticket = self.staff_log.note((id, aspect), from, to);
        self.put_standing(id, to);
        StaffChange(Kind::Here { ticket, chats })
    }

    /// Changes someone and puts that on record, unless they are so already.
    fn put_standing(&mut self, id: MemberId, to: Standing) -> bool {
        let what = match to {
            Standing::Access(to) => {
                let Some(member) = self.member_mut(id).filter(|it| it.access != to) else {
                    return false;
                };
                let from = std::mem::replace(&mut member.access, to);
                AuditKind::Access { who: id, from, to }
            }
            Standing::IsActive(is_active) => {
                if self.is_active(id) == is_active {
                    return false;
                }
                if !is_active {
                    self.drop_from_calls(id);
                }
                let (from, into) = if is_active {
                    (&mut self.former_members, &mut self.members)
                } else {
                    (&mut self.members, &mut self.former_members)
                };
                let Some(ix) = from.iter().position(|it| it.id == id) else {
                    return false;
                };
                let member = from.remove(ix);
                let place = into.partition_point(|it| it.id < id);
                into.insert(place, member);
                self.index_members();
                if is_active {
                    AuditKind::Restored(id)
                } else {
                    if let Some(chat) = self.direct_with(id) {
                        self.clear_calls_in(chat);
                    }
                    AuditKind::Deactivated(id)
                }
            }
        };
        self.note_audit(what);
        true
    }

    pub(crate) fn index_members(&mut self) {
        let members = self.members.iter().enumerate();
        self.member_ix = members.map(|(ix, member)| (member.id, ix)).collect();
    }

    /// Takes a change of a member back, once and in any order. The last owner
    /// stays one.
    pub fn undo_staff_change(&mut self, change: &StaffChange) -> bool {
        let (ticket, chats) = match &change.0 {
            Kind::Here { ticket, chats } => (*ticket, chats),
            // Only if nobody decided something else since.
            Kind::Asked {
                id,
                access: Some((from, to)),
            } => {
                let back = wish::set_access(*id, *from, Some(*to));
                return back.is_some_and(|back| self.wish(back));
            }
            Kind::Asked { access: None, .. } => return false,
        };
        let Some(of) = self.staff_log.undo(ticket) else {
            return false;
        };
        let Some(to) = self.staff_log.outcome(of) else {
            return false;
        };
        let ends_owner = !matches!(
            to,
            Standing::Access(Access::Owner) | Standing::IsActive(true)
        );
        if ends_owner && self.is_last_owner(of.0) {
            return false;
        }
        let is_changed = self.put_standing(of.0, to);
        if self.is_active(of.0) {
            for chat in chats {
                self.undo_chat_change(chat);
            }
        }
        is_changed
    }

    /// The channels that someone is in and the current member may know about.
    pub fn channels_with(&self, id: MemberId) -> impl Iterator<Item = ConversationId> {
        let chats = self.visible_conversations();
        chats
            .filter(move |chat| chat.is_channel() && !chat.is_archived)
            .filter(move |chat| chat.members.contains(&id))
            .map(|chat| chat.id)
    }
}

stored! {
    enum Standing { Access(it), IsActive(it) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TaskDraft, TaskId, mock};

    const RANI: MemberId = MemberId(2);
    const HENDRA: MemberId = MemberId(16);
    const LAUNCH: ConversationId = ConversationId(1);

    fn members_of(data: &Workspace, id: ConversationId) -> Vec<MemberId> {
        data.conversation(id).expect("it exists").members.clone()
    }

    #[test]
    fn someone_who_goes_leaves_channels_but_not_their_work() {
        let mut data = mock::workspace();
        let before = members_of(&data, LAUNCH);
        let order: Vec<_> = data.members().iter().map(|it| it.id).collect();
        let owned = data.tasks().filter(|task| task.owner == RANI).count();
        let change = data.deactivate(RANI).expect("an ordinary member");
        assert!(data.deactivate(RANI).is_none());
        assert!(!data.is_active(RANI) && data.member(RANI).is_some());
        assert!(!members_of(&data, LAUNCH).contains(&RANI));
        assert_eq!(data.tasks().filter(|it| it.owner == RANI).count(), owned);
        assert!(!data.can_work_on(TaskId(214), RANI));
        assert!(data.start_chat(&[RANI]).is_none());
        let direct = data.direct_with(RANI).expect("a chat");
        assert!(!data.can_write(direct) && data.is_visible(direct));

        assert!(data.undo_staff_change(&change));
        assert!(!data.undo_staff_change(&change));
        assert_eq!(members_of(&data, LAUNCH), before);
        let now: Vec<_> = data.members().iter().map(|it| it.id).collect();
        assert_eq!(now, order);
        assert!(data.can_write(direct));
    }

    #[test]
    fn a_channel_whose_manager_goes_gets_another_one() {
        let mut data = mock::workspace();
        let sport = ConversationId(6);
        let chat = data.conversation(sport).expect("it exists");
        let manager = data.managers(chat).next().expect("one");
        let change = data.deactivate(manager).expect("an ordinary member");
        let chat = data.conversation(sport).expect("it exists");
        assert_eq!(data.managers(chat).count(), 1);
        assert!(data.undo_staff_change(&change));
        let chat = data.conversation(sport).expect("it exists");
        assert_eq!(data.managers(chat).collect::<Vec<_>>(), [manager]);
    }

    #[test]
    fn restoring_someone_works_long_after_the_undo_is_gone() {
        let mut data = mock::workspace();
        data.deactivate(RANI).expect("an ordinary member");
        assert!(data.former_members().iter().any(|it| it.id == RANI));
        let back = data.restore_member(RANI).expect("she left");
        assert!(data.is_active(RANI) && !members_of(&data, LAUNCH).contains(&RANI));
        assert!(data.undo_staff_change(&back) && !data.is_active(RANI));
    }

    #[test]
    fn there_is_always_an_owner() {
        let mut data = mock::workspace();
        let me = data.me();
        let demoted = data.set_access(HENDRA, Access::Admin).expect("another one");
        assert!(data.set_access(me, Access::Member).is_none());
        assert!(!data.can_set_access(me, Access::Admin));
        assert!(!data.can_deactivate(me));
        assert!(data.undo_staff_change(&demoted));
        let promoted = data.set_access(RANI, Access::Owner).expect("may do so");
        data.set_access(HENDRA, Access::Member).expect("two others");
        data.set_access(me, Access::Member).expect("one other");
        assert!(!data.undo_staff_change(&promoted));
        assert_eq!(data.access_of(RANI), Access::Owner);
        // Without a say, nothing more can be changed.
        assert!(data.set_access(HENDRA, Access::Guest).is_none());
        assert!(data.deactivate(HENDRA).is_none());
    }

    #[test]
    fn roles_go_back_in_any_order_and_every_step_is_on_record() {
        for newest_first in [true, false] {
            let mut data = mock::workspace();
            let before = data.audit().count();
            let role = data.access_of(RANI);
            let mut changes = [
                data.set_access(RANI, Access::Guest).expect("another role"),
                data.set_access(RANI, Access::Owner).expect("another role"),
            ];
            if newest_first {
                changes.reverse();
            }
            for change in &changes {
                data.undo_staff_change(change);
            }
            assert_eq!(data.access_of(RANI), role);
            let after = data.audit().count();
            assert_eq!(after, before + if newest_first { 4 } else { 3 });
        }
    }

    #[test]
    fn nobody_gives_new_work_to_someone_who_left() {
        let mut data = mock::workspace();
        data.deactivate(RANI).expect("an ordinary member");
        let draft = TaskDraft {
            title: "Baru".into(),
            ..TaskDraft::blank(crate::ProjectId(1), data.me())
        };
        let id = data.create_task(&draft).expect("a title");
        assert!(!data.set_task_owner(id, RANI) && !data.set_helpers(id, &[RANI]));
        assert!(data.add_people(LAUNCH, &[RANI]).is_none());
    }
}
