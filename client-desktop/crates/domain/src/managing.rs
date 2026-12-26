//! Who is in a conversation, who looks after a channel, and what they set.

use crate::{
    Capability, ChatChange, ChatLine, Conversation, ConversationId, ConversationKind, MemberId,
    NameProblem, Permission, Posting, ProjectId, Workspace,
    chat_changes::{Fact, Value},
};

/// What the managers of a channel can set about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelSettings {
    pub name: String,
    pub purpose: String,
    pub is_private: bool,
    pub posting: Posting,
}

impl Workspace {
    pub fn is_manager(&self, chat: &Conversation, member: MemberId) -> bool {
        chat.managers.contains(&member) && chat.members.contains(&member)
    }

    /// Everyone who looks after a channel, in the order they got to.
    pub fn managers<'a>(&self, chat: &'a Conversation) -> impl Iterator<Item = MemberId> + 'a {
        let managers = chat.managers.iter().copied();
        managers.filter(|id| chat.members.contains(id))
    }

    /// Whether the current member looks after a channel, archived or not.
    pub fn can_manage(&self, chat: &Conversation) -> bool {
        chat.is_channel() && self.is_manager(chat, self.me)
    }

    fn can_change(&self, chat: &Conversation) -> bool {
        self.can_manage(chat) && !chat.is_archived
    }

    /// Whether the current member may bring others along. Everyone can come
    /// into an open channel anyway, so there it takes no manager. Guests cannot,
    /// so they bring nobody.
    pub fn can_add_people(&self, chat: &Conversation) -> bool {
        let is_free = !chat.is_channel() || !chat.is_private;
        let may_bring = self.may(Permission::SeeOpenPlaces);
        may_bring && self.is_in(chat) && !chat.is_archived && (is_free || self.can_manage(chat))
    }

    /// Whether the current member may take someone else out. A group keeps at
    /// least two people.
    pub fn can_remove(&self, chat: &Conversation, member: MemberId) -> bool {
        let is_free = match chat.kind {
            ConversationKind::Channel => self.can_change(chat),
            ConversationKind::Group => self.is_in(chat) && chat.members.len() > 2,
            ConversationKind::Direct(_) => false,
        };
        is_free && member != self.me && chat.members.contains(&member)
    }

    /// Whether the current member may make someone a manager, or an ordinary
    /// member again. A channel always keeps a manager.
    pub fn can_set_manager(&self, chat: &Conversation, member: MemberId) -> bool {
        self.offers(Capability::Channels)
            && self.can_change(chat)
            && chat.members.contains(&member)
            && (!self.is_manager(chat, member) || self.managers(chat).count() > 1)
    }

    pub fn channel_settings(&self, id: ConversationId) -> Option<ChannelSettings> {
        let chat = self.conversation(id).filter(|chat| chat.is_channel())?;
        Some(ChannelSettings {
            name: chat.name.to_string(),
            purpose: chat.description.to_string(),
            is_private: chat.is_private,
            posting: chat.posting,
        })
    }

    /// Changes what its managers set about a channel. Nothing comes back if
    /// all of it was so already.
    pub fn edit_channel(
        &mut self,
        id: ConversationId,
        settings: &ChannelSettings,
    ) -> Result<Option<ChatChange>, NameProblem> {
        let Some(chat) = self.conversation(id).filter(|chat| self.can_change(chat)) else {
            return Ok(None);
        };
        let name = self.check_channel_name(&settings.name, Some(id))?;
        let purpose = settings.purpose.trim();
        let mut events = Vec::new();
        if *chat.name != *name {
            events.push(ChatLine::Renamed {
                from: chat.name.clone(),
                to: name.as_str().into(),
            });
        }
        if *chat.description != *purpose {
            events.push(ChatLine::Described(purpose.into()));
        }
        if chat.is_private != settings.is_private {
            events.push(ChatLine::Closed(settings.is_private));
        }
        if chat.posting != settings.posting {
            events.push(ChatLine::Posting(settings.posting));
        }
        let facts = vec![
            (Fact::Name, Value::Text(name.into())),
            (Fact::Purpose, Value::Text(purpose.into())),
            (Fact::IsPrivate, Value::Is(settings.is_private)),
            (Fact::Posting, Value::Posting(settings.posting)),
        ];
        Ok(self.change_chat(id, facts, events))
    }

    /// Makes someone a manager, or an ordinary member again.
    pub fn set_manager(
        &mut self,
        id: ConversationId,
        member: MemberId,
        is_manager: bool,
    ) -> Option<ChatChange> {
        if !self.can_set_manager(self.conversation(id)?, member) {
            return None;
        }
        let facts = vec![(Fact::Manager(member), Value::Is(is_manager))];
        self.change_chat(id, facts, vec![ChatLine::Manager(member, is_manager)])
    }

    /// Links a channel to a project that others see too, or to none.
    pub fn set_channel_project(
        &mut self,
        id: ConversationId,
        project: Option<ProjectId>,
    ) -> Option<ChatChange> {
        let is_open = project.is_none_or(|it| self.is_project_open(it) && !self.is_private(it));
        if !is_open || !self.can_change(self.conversation(id)?) {
            return None;
        }
        let facts = vec![(Fact::Project, Value::Project(project))];
        self.change_chat(id, facts, vec![ChatLine::Project(project)])
    }

    /// Closes a channel for new messages, or opens it again.
    pub fn set_archived(&mut self, id: ConversationId, is_archived: bool) -> Option<ChatChange> {
        if !self.can_manage(self.conversation(id)?) {
            return None;
        }
        if is_archived {
            self.leave_call_in(id);
        }
        let facts = vec![(Fact::IsArchived, Value::Is(is_archived))];
        self.change_chat(id, facts, vec![ChatLine::Archived(is_archived)])
    }

    /// Joins an open channel. Someone has to be asked into a private one. The
    /// first in an empty one looks after it.
    pub fn join_channel(&mut self, id: ConversationId) -> Option<ChatChange> {
        let chat = self.conversation(id)?;
        if !chat.is_channel()
            || chat.is_private
            || chat.is_archived
            || self.is_in(chat)
            || !self.can_see(chat)
        {
            return None;
        }
        let mut facts = vec![(Fact::Member(self.me), Value::Is(true))];
        if self.managers(chat).next().is_none() {
            facts.push((Fact::Manager(self.me), Value::Is(true)));
        }
        self.change_chat(id, facts, vec![ChatLine::Joined])
    }

    /// Whether the current member can leave. Without its last member a private
    /// conversation would be out of reach for everyone.
    pub fn can_leave(&self, chat: &Conversation) -> bool {
        let is_shared = !matches!(chat.kind, ConversationKind::Direct(_));
        let is_last = match chat.kind {
            // Its server lets nobody be alone in one.
            ConversationKind::Group if self.is_on_server() => chat.members.len() <= 2,
            _ => chat.is_private && chat.members.len() == 1,
        };
        is_shared && !chat.is_archived && self.is_in(chat) && !is_last
    }

    /// Leaves a channel or a group. If nobody else looks after the channel,
    /// whoever has been in it longest does from now on.
    pub fn leave_chat(&mut self, id: ConversationId) -> Option<ChatChange> {
        let chat = self.conversation(id)?;
        if !self.can_leave(chat) {
            return None;
        }
        let me = self.me;
        let mut others = chat.members.iter().copied().filter(|it| *it != me);
        let has_manager = self.managers(chat).any(|it| it != me);
        let heir = others.next().filter(|_| chat.is_channel() && !has_manager);
        let mut facts = vec![
            (Fact::Manager(me), Value::Is(false)),
            (Fact::Member(me), Value::Is(false)),
        ];
        let mut events = Vec::new();
        if let Some(heir) = heir {
            facts.push((Fact::Manager(heir), Value::Is(true)));
            events.push(ChatLine::Manager(heir, true));
        }
        events.push(ChatLine::Left);
        self.leave_call_in(id);
        self.change_chat(id, facts, events)
    }

    /// Adds people to a channel or a group. Whoever is there already is passed
    /// over.
    pub fn add_people(&mut self, id: ConversationId, people: &[MemberId]) -> Option<ChatChange> {
        let mut people = self.others(people);
        let chat = self.conversation(id)?;
        if matches!(chat.kind, ConversationKind::Direct(_)) || !self.can_add_people(chat) {
            return None;
        }
        people.retain(|member| !chat.members.contains(member));
        let facts = people.iter();
        let facts = facts.map(|member| (Fact::Member(*member), Value::Is(true)));
        self.change_chat(id, facts.collect(), vec![ChatLine::Added(people)])
    }

    pub fn remove_person(&mut self, id: ConversationId, member: MemberId) -> Option<ChatChange> {
        if !self.can_remove(self.conversation(id)?, member) {
            return None;
        }
        let facts = vec![
            (Fact::Manager(member), Value::Is(false)),
            (Fact::Member(member), Value::Is(false)),
        ];
        self.change_chat(id, facts, vec![ChatLine::Removed(member)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Delivery, MessagePath, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const FINANCE: ConversationId = ConversationId(4);
    /// Only its managers write there, and the current member is none.
    const NEWS: ConversationId = ConversationId(5);
    const SPORT: ConversationId = ConversationId(6);
    const RANI_CHAT: ConversationId = ConversationId(102);
    const GROUP: ConversationId = ConversationId(120);
    const RANI: MemberId = MemberId(2);
    const DEWI: MemberId = MemberId(3);

    fn chat(data: &Workspace, id: ConversationId) -> &Conversation {
        data.conversation(id).expect("it exists")
    }

    fn last_event(data: &Workspace, id: ConversationId) -> Option<ChatLine> {
        let last = chat(data, id).messages.last()?;
        last.event.as_deref().cloned()
    }

    fn renamed(data: &mut Workspace, name: &str) -> ChatChange {
        let mut settings = data.channel_settings(LAUNCH).expect("a channel");
        settings.name = name.into();
        let change = data.edit_channel(LAUNCH, &settings).expect("a free name");
        change.expect("another name")
    }

    #[test]
    fn settings_change_together_and_every_one_leaves_a_line() {
        let mut data = mock::workspace();
        let before = data.channel_settings(LAUNCH).expect("a channel");
        let count = chat(&data, LAUNCH).messages.len();
        assert!(data.edit_channel(LAUNCH, &before).expect("free").is_none());
        let after = ChannelSettings {
            name: "Peluncuran Q2".into(),
            purpose: " Versi berikutnya ".into(),
            is_private: true,
            posting: Posting::Managers,
        };
        let change = data.edit_channel(LAUNCH, &after).expect("a free name");
        assert_eq!(&*chat(&data, LAUNCH).name, "peluncuran-q2");
        assert_eq!(&*chat(&data, LAUNCH).description, "Versi berikutnya");
        assert_eq!(chat(&data, LAUNCH).messages.len(), count + 4);
        assert_eq!(
            last_event(&data, LAUNCH),
            Some(ChatLine::Posting(Posting::Managers))
        );
        assert!(data.undo_chat_change(&change.expect("a change")));
        assert_eq!(data.channel_settings(LAUNCH), Some(before));
        assert_eq!(chat(&data, LAUNCH).messages.len(), count);
    }

    #[test]
    fn a_name_that_another_channel_has_is_refused() {
        let mut data = mock::workspace();
        let mut settings = data.channel_settings(LAUNCH).expect("a channel");
        settings.name = "desain".into();
        let refused = data.edit_channel(LAUNCH, &settings);
        assert_eq!(refused.err(), Some(NameProblem::Taken));
        // Its own name in other letters is no conflict.
        settings.name = "Peluncuran Q1".into();
        assert!(matches!(data.edit_channel(LAUNCH, &settings), Ok(None)));
    }

    #[test]
    fn names_go_back_in_any_order() {
        for newest_first in [true, false] {
            let mut data = mock::workspace();
            let count = chat(&data, LAUNCH).messages.len();
            let mut changes = [renamed(&mut data, "satu"), renamed(&mut data, "dua")];
            if newest_first {
                changes.reverse();
            }
            for change in &changes {
                data.undo_chat_change(change);
                assert!(!data.undo_chat_change(change));
            }
            assert_eq!(&*chat(&data, LAUNCH).name, "peluncuran-q1");
            assert_eq!(chat(&data, LAUNCH).messages.len(), count);
        }
    }

    #[test]
    fn a_name_that_was_taken_meanwhile_does_not_come_back() {
        let mut data = mock::workspace();
        let change = renamed(&mut data, "satu");
        let draft = crate::ChannelDraft {
            name: "peluncuran-q1".into(),
            ..Default::default()
        };
        data.create_channel(&draft).expect("free again");
        assert!(!data.undo_chat_change(&change));
        assert_eq!(&*chat(&data, LAUNCH).name, "satu");
    }

    #[test]
    fn only_managers_change_a_channel() {
        let mut data = mock::workspace();
        let settings = ChannelSettings {
            name: "kabar".into(),
            ..data.channel_settings(NEWS).expect("a channel")
        };
        assert!(data.edit_channel(NEWS, &settings).expect("free").is_none());
        assert!(data.set_archived(NEWS, true).is_none());
        assert!(data.remove_person(NEWS, RANI).is_none());
        assert!(data.set_manager(NEWS, RANI, true).is_none());
        // Anyone can come into an open channel, so anyone can bring others.
        assert!(data.add_people(NEWS, &[RANI]).is_none());
        let change = data.join_channel(SPORT);
        assert!(change.is_some() && data.add_people(SPORT, &[RANI]).is_some());
    }

    #[test]
    fn where_only_managers_write_others_answer_in_threads() {
        let mut data = mock::workspace();
        assert!(data.can_write(NEWS) && !data.can_post(NEWS));
        assert!(data.post(NEWS, "Halo").is_none());
        let place = crate::Destination::Conversation(NEWS);
        assert!(data.destinations().all(|to| to != place));

        let id = chat(&data, NEWS).messages.iter().find(|it| it.is_said());
        let id = id.expect("an announcement").id;
        let count = chat(&data, NEWS).messages.len();
        let reply = data.reply_also_in_chat(NEWS, id, "Siap");
        assert!(reply.is_some());
        // It stays in the thread, whatever was wished for.
        assert_eq!(chat(&data, NEWS).messages.len(), count);
        assert!(data.toggle_reaction(MessagePath::in_chat(NEWS, id), &crate::ReactionKind::Agree));
        let at = data.now().plus_minutes(30);
        let later = data.schedule(crate::SendPlace::chat(NEWS), "Halo", at);
        assert!(later.is_none());
    }

    #[test]
    fn someone_taken_out_returns_to_their_place_as_manager() {
        let mut data = mock::workspace();
        data.set_manager(LAUNCH, DEWI, true).expect("a manager");
        let members = chat(&data, LAUNCH).members.clone();
        let change = data.remove_person(LAUNCH, DEWI).expect("taken out");
        assert_eq!(last_event(&data, LAUNCH), Some(ChatLine::Removed(DEWI)));
        assert!(!data.is_manager(chat(&data, LAUNCH), DEWI));
        assert!(data.remove_person(LAUNCH, DEWI).is_none());
        assert!(data.undo_chat_change(&change));
        assert_eq!(chat(&data, LAUNCH).members, members);
        assert!(data.is_manager(chat(&data, LAUNCH), DEWI));
        assert!(data.remove_person(LAUNCH, data.me()).is_none());
    }

    #[test]
    fn a_channel_always_keeps_a_manager() {
        let mut data = mock::workspace();
        let me = data.me();
        let others: Vec<_> = data.managers(chat(&data, LAUNCH)).collect();
        for other in others.into_iter().filter(|it| *it != me) {
            data.set_manager(LAUNCH, other, false).expect("one is left");
        }
        assert!(data.set_manager(LAUNCH, me, false).is_none());
        let change = data.leave_chat(LAUNCH).expect("left");
        let heir: Vec<_> = data.managers(chat(&data, LAUNCH)).collect();
        assert_eq!(heir, [chat(&data, LAUNCH).members[0]]);
        assert!(data.undo_chat_change(&change));
        let managers: Vec<_> = data.managers(chat(&data, LAUNCH)).collect();
        assert_eq!(managers, [me]);
    }

    #[test]
    fn whoever_enters_an_empty_channel_looks_after_it() {
        let mut data = mock::workspace();
        let draft = crate::ChannelDraft {
            name: "sepi".into(),
            ..Default::default()
        };
        let id = data.create_channel(&draft).expect("a free name");
        assert!(data.can_manage(chat(&data, id)));
        data.leave_chat(id).expect("left");
        assert!(!data.can_manage(chat(&data, id)));
        data.join_channel(id).expect("back");
        assert!(data.can_manage(chat(&data, id)));
    }

    #[test]
    fn a_group_grows_shrinks_and_takes_another_name() {
        let mut data = mock::workspace();
        let me = data.me();
        assert!(data.add_people(RANI_CHAT, &[DEWI]).is_none());
        let added = data.add_people(GROUP, &[DEWI]).expect("one more");
        assert_eq!(&*chat(&data, GROUP).name, "Rani, Agus, Dewi");
        let removed = data.remove_person(GROUP, RANI).expect("one less");
        assert_eq!(&*chat(&data, GROUP).name, "Agus, Dewi");
        data.undo_chat_change(&added);
        assert_eq!(chat(&data, GROUP).members, [me, MemberId(6)]);
        // Two people are the least.
        assert!(data.remove_person(GROUP, MemberId(6)).is_none());
        data.undo_chat_change(&removed);
        assert_eq!(chat(&data, GROUP).members, [me, RANI, MemberId(6)]);
        assert_eq!(&*chat(&data, GROUP).name, "Rani, Agus");

        let left = data.leave_chat(GROUP).expect("left");
        assert!(!data.is_visible(GROUP));
        assert!(data.undo_chat_change(&left) && data.is_visible(GROUP));
    }

    #[test]
    fn lines_are_no_messages() {
        let mut data = mock::workspace();
        let unread = chat(&data, FINANCE).first_unread;
        data.add_people(FINANCE, &[RANI]).expect("one more");
        let line = chat(&data, FINANCE).messages.last().expect("the line");
        let path = MessagePath::in_chat(FINANCE, line.id);
        assert_eq!(line.delivery, Delivery::Sent);
        assert!(data.readable(path).is_none() && !data.is_mine(line));
        assert!(data.delete_message(path).is_none());
        assert!(!data.mark_unread_from(FINANCE, path.id));
        assert_eq!(chat(&data, FINANCE).first_unread, unread);
        let filter = crate::MessageFilter {
            author: Some(data.me()),
            place: Some(FINANCE),
            ..crate::MessageFilter::default()
        };
        let found = data.find_messages(&crate::Query::default(), filter);
        assert_eq!(found, []);

        // Nobody wrote anything yet, so it has no place in a list.
        let new = data.start_chat(&[MemberId(9), MemberId(11)]).expect("it");
        data.add_people(new, &[RANI]).expect("one more");
        assert!(!chat(&data, new).is_started());
    }

    #[test]
    fn a_link_to_a_project_goes_back() {
        let mut data = mock::workspace();
        let before = data.channel_project(FINANCE);
        let first = data.set_channel_project(FINANCE, Some(ProjectId(1)));
        let second = data.set_channel_project(FINANCE, Some(ProjectId(2)));
        assert!(data.undo_chat_change(&second.expect("another")));
        assert_eq!(data.channel_project(FINANCE), Some(ProjectId(1)));
        assert!(data.undo_chat_change(&first.expect("another")));
        assert_eq!(data.channel_project(FINANCE), before);
    }
}
