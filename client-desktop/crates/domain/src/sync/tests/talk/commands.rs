//! What each command does to the server of the tests, after sections 3, 21, and
//! 22 of the contract.

use std::collections::BTreeSet;

use inupm_protocol as wire;
use wire::{
    ChannelField, ChatLine, Command, Conversation, ConversationId, ConversationKind, MemberId,
    Message, MessageContent, MessageId, Pin, Position, Posting, ProfileField, Quote, Reaction,
    RefusalReason, Replaced, ReplyPlace, Saved, limits,
};

use super::server::{Data, Follow, Kept};
use crate::called;

type Outcomes<T = ()> = Result<T, RefusalReason>;
use RefusalReason::{Full, Invalid, Taken, Unavailable, Unsupported};

/// One command. After an error nothing of it counts.
pub struct Change<'a> {
    pub data: &'a mut Data,
    pub by: MemberId,
    /// Who came into a conversation or left it.
    pub access: Vec<(MemberId, ConversationId)>,
    /// Of the whole batch.
    pub replaced: &'a mut Vec<Replaced>,
    pub is_changed: bool,
}

impl Change<'_> {
    pub fn run(&mut self, command: &Command) -> Outcomes {
        match command {
            Command::SendMessage(new) => self.send(new, false),
            Command::EditMessage { message, body } => self.edit(*message, body),
            Command::DeleteMessage { message } => self.set_deleted(*message, true),
            Command::RestoreMessage { message } => self.set_deleted(*message, false),
            Command::MarkRead { conversation, seen } => {
                let id = self.name(*conversation);
                let last = self.last_position(id);
                let mark = self.data.seen.get_mut(&(id, self.by)).ok_or(Unavailable)?;
                let seen = seen.0.min(last).max(*mark);
                self.is_changed = seen != *mark;
                *mark = seen;
                Ok(())
            }
            Command::MarkUnread { conversation, from } => {
                let id = self.name(*conversation);
                let last = self.last_position(id);
                let mark = self.data.seen.get_mut(&(id, self.by)).ok_or(Unavailable)?;
                let seen = from.0.clamp(1, last.max(1)) - 1;
                self.is_changed = seen != *mark;
                *mark = seen;
                Ok(())
            }
            Command::MarkThreadRead { thread, seen } => {
                let chat = self.root(*thread)?;
                let last = self.last_position(chat);
                if let Some(follow) = self.data.follows.get_mut(&(*thread, self.by)) {
                    let seen = seen.0.min(last).max(follow.seen);
                    self.is_changed = seen != follow.seen;
                    follow.seen = seen;
                }
                Ok(())
            }
            Command::FollowThread {
                thread,
                is_followed,
            } => {
                let chat = self.root(*thread)?;
                let new = Follow {
                    choice: None,
                    is_involved: false,
                    seen: self.last_position(chat),
                };
                let key = (*thread, self.by);
                let follow = self.data.follows.entry(key).or_insert(new);
                self.is_changed = follow.choice != Some(*is_followed);
                follow.choice = Some(*is_followed);
                Ok(())
            }
            Command::React {
                message,
                emoji,
                is_on,
            } => self.react(*message, emoji, *is_on),
            Command::ChangeProfile { to } => {
                let member = self.data.members.get_mut(&self.by).ok_or(Unavailable)?;
                match to {
                    ProfileField::Availability { value } => member.profile.availability = *value,
                    ProfileField::Status { value } => member.profile.status.clone_from(value),
                    ProfileField::Contact { value } => {
                        member.profile.contact = Some(value.clone());
                    }
                    _ => return Err(Unsupported),
                }
                self.is_changed = true;
                Ok(())
            }
            _ => self.run_for_shelf(command),
        }
    }

    fn run_for_shelf(&mut self, command: &Command) -> Outcomes {
        match command {
            Command::PinMessage { message } => {
                let conversation = self.living(*message)?;
                self.writes(conversation)?;
                if !self.data.pins.contains_key(message) {
                    let pin = Pin {
                        conversation,
                        message: *message,
                        by: self.by,
                        at: self.data.tick(),
                    };
                    self.data.pins.insert(*message, pin);
                    self.is_changed = true;
                }
                Ok(())
            }
            Command::UnpinMessage { message } => {
                let kept = self.data.messages.get(message).ok_or(Unavailable)?;
                self.writes(kept.it.conversation)?;
                self.is_changed = self.data.pins.remove(message).is_some();
                Ok(())
            }
            Command::SaveMessage { message } => {
                let conversation = self.living(*message)?;
                let key = (self.by, *message);
                if !self.data.saved.contains_key(&key) {
                    let at = self.data.tick();
                    let message = *message;
                    let saved = Saved {
                        conversation,
                        message,
                        at,
                    };
                    self.data.saved.insert(key, saved);
                    self.is_changed = true;
                }
                Ok(())
            }
            Command::UnsaveMessage { message } => {
                let known = self.data.saved.remove(&(self.by, *message));
                self.is_changed = known.is_some();
                Ok(())
            }
            _ => self.run_for_chat(command),
        }
    }

    fn run_for_chat(&mut self, command: &Command) -> Outcomes {
        match command {
            Command::CreateChannel(new) => self.create_channel(new),
            Command::ChangeChannel {
                conversation,
                to,
                only_if,
            } => self.change_channel(*conversation, to, only_if.as_ref()),
            Command::SetManager {
                conversation,
                member,
                is_manager,
            } => {
                let chat = self.manages(*conversation, false)?;
                let is_known = chat.managers.contains(member);
                if !chat.members.contains(member)
                    || is_known && !is_manager && chat.managers.len() == 1
                {
                    return Err(Unavailable);
                }
                if is_known != *is_manager {
                    let id = chat.id;
                    self.set_manager(id, *member, *is_manager);
                }
                Ok(())
            }
            Command::AddToChannel {
                conversation,
                members,
            } => self.add(self.name(*conversation), members),
            Command::RemoveFromChannel {
                conversation,
                member,
            } => self.remove(self.name(*conversation), *member),
            Command::StartChat { id, members } => self.start_chat(*id, members),
            _ => self.run_for_meeting(command),
        }
    }

    // Helpers

    pub fn name(&self, id: ConversationId) -> ConversationId {
        let known = self.replaced.iter().find(|it| it.from == id);
        known.map_or(id, |it| it.to)
    }

    fn last_position(&self, id: ConversationId) -> u64 {
        self.data.last_positions.get(&id).copied().unwrap_or(0)
    }

    pub fn next_position(&mut self, id: ConversationId) -> Position {
        let last = self.data.last_positions.entry(id).or_insert(0);
        *last += 1;
        Position(*last)
    }

    pub fn writes(&self, id: ConversationId) -> Outcomes<&Conversation> {
        let chat = self.data.chats.get(&id).ok_or(Unavailable)?;
        let can = chat.members.contains(&self.by) && !chat.is_archived;
        can.then_some(chat).ok_or(Unavailable)
    }

    pub fn posts(&self, id: ConversationId) -> Outcomes {
        let chat = self.writes(id)?;
        let can = chat.posting == Posting::Everyone || chat.managers.contains(&self.by);
        can.then_some(()).ok_or(Unavailable)
    }

    fn manages(&self, id: ConversationId, also_archived: bool) -> Outcomes<&Conversation> {
        let chat = self.data.chats.get(&self.name(id)).ok_or(Unavailable)?;
        let can = chat.kind == ConversationKind::Channel
            && chat.managers.contains(&self.by)
            && chat.members.contains(&self.by)
            && (also_archived || !chat.is_archived);
        can.then_some(chat).ok_or(Unavailable)
    }

    /// A text that is there and in sight.
    fn living(&self, id: MessageId) -> Outcomes<ConversationId> {
        let message = self.data.message(id).ok_or(Unavailable)?;
        let is_text = matches!(message.content, MessageContent::Text { .. });
        let is_there = is_text && self.data.sees_chat(self.by, message.conversation);
        is_there.then_some(message.conversation).ok_or(Unavailable)
    }

    /// A message with a thread, or one that can have one.
    fn root(&self, id: MessageId) -> Outcomes<ConversationId> {
        let kept = self.data.messages.get(&id).ok_or(Unavailable)?;
        let is_text = matches!(kept.it.content, MessageContent::Text { .. });
        let is_there = !kept.is_deleted || kept.it.replies.is_some();
        let is_root = is_text && is_there && kept.it.reply.is_none();
        let chat = self
            .data
            .chats
            .get(&kept.it.conversation)
            .ok_or(Unavailable)?;
        let is_in = chat.members.contains(&self.by);
        (is_root && is_in).then_some(chat.id).ok_or(Unavailable)
    }

    pub fn is_free(&self, id: MessageId) -> bool {
        let messages = &self.data.messages;
        let is_echo = |id| {
            let mut all = messages.values().filter_map(|it| it.it.reply?.echo);
            all.any(|echo| echo == id)
        };
        !messages.contains_key(&id) && !is_echo(id)
    }

    fn tell(&mut self, id: ConversationId, line: ChatLine) -> Position {
        let position = self.next_position(id);
        let at = self.data.tick();
        let known = self.data.messages.len() as u64;
        // Far away from what any device makes.
        let line_id = MessageId::new((1 << 52) + known).expect("an ID");
        let content = MessageContent::Line { line };
        let message = Message::new(line_id, id, position, self.by, at, content);
        let is_deleted = false;
        let kept = Kept {
            it: message,
            is_deleted,
        };
        self.data.messages.insert(line_id, kept);
        self.is_changed = true;
        position
    }

    // Messages

    /// Section 86. The card has the rights of a message.
    pub fn run_for_approval(&mut self, command: &Command) -> Outcomes {
        let at = self.data.tick();
        let Command::AskApproval(new) = command else {
            self.is_changed = self.data.asked.run(self.by, at, command)?;
            return Ok(());
        };
        let members = &self.data.members;
        let is_active = |id| members.get(id).is_some_and(|it| it.is_active);
        // This server has no tasks.
        if !new.approvers.iter().all(is_active) || new.task.is_some() {
            return Err(Unavailable);
        }
        self.data.asked.ask(self.by, at, new)?;
        if let Some(card) = new.card {
            let message = wire::NewMessage {
                thread: card.thread,
                ..wire::NewMessage::text(card.id, card.conversation, "")
            };
            self.send(&message, true)?;
        }
        self.is_changed = true;
        Ok(())
    }

    fn send(&mut self, new: &wire::NewMessage, is_card: bool) -> Outcomes {
        let chat = self.name(new.conversation);
        let is_blank = new.body.trim().is_empty() && new.forwards.is_none() && !is_card;
        if new.echo.is_some() && new.thread.is_none() || is_blank || new.echo == Some(new.id) {
            return Err(Invalid);
        }
        self.writes(chat)?;
        if new.thread.is_none() || new.echo.is_some() {
            self.posts(chat)?;
        }
        if !self.is_free(new.id) || new.echo.is_some_and(|echo| !self.is_free(echo)) {
            return Err(Unavailable);
        }
        if let Some(thread) = new.thread
            && self.root(thread)? != chat
        {
            return Err(Unavailable);
        }
        let quote = match new.forwards {
            Some(id) => {
                self.living(id)?;
                let quote = self.quote(id);
                if quote.body.is_empty() {
                    return Err(Unavailable);
                }
                Some(quote)
            }
            None => None,
        };
        let position = self.next_position(chat);
        let content = MessageContent::Text {
            body: new.body.clone(),
            is_edited: false,
        };
        let at = self.data.tick();
        let mut message = Message::new(new.id, chat, position, self.by, at, content);
        message.quote = quote;
        message.asks_approval = is_card;
        message.reply = new.thread.map(|thread| ReplyPlace {
            thread,
            echo: new.echo,
        });
        let is_deleted = false;
        let kept = Kept {
            it: message,
            is_deleted,
        };
        self.data.messages.insert(new.id, kept);
        if let Some(thread) = new.thread {
            self.data.derive(thread);
            self.involve(thread, &new.body, position.0);
        }
        self.is_changed = true;
        Ok(())
    }

    fn quote(&self, id: MessageId) -> Quote {
        let message = &self.data.messages[&id].it;
        if let Some(quote) = &message.quote {
            return quote.clone();
        }
        let MessageContent::Text { body, .. } = &message.content else {
            unreachable!("only texts are passed on");
        };
        Quote {
            author: message.author,
            at: message.at,
            body: body.clone(),
            files: Vec::new(),
            rule: None,
            source: Some(wire::MessagePlace {
                conversation: message.conversation,
                message: id,
                thread: message.reply.map(|it| it.thread),
            }),
        }
    }

    fn involve(&mut self, thread: MessageId, body: &str, position: u64) {
        let root = self.data.messages[&thread].it.clone();
        let members = self.data.chats[&root.conversation].members.clone();
        let names = self.data.members.values();
        let names: Vec<_> = names.map(|it| (it.id, it.name.as_str())).collect();
        let mut people = BTreeSet::from([root.author]);
        let of_root = match &root.content {
            MessageContent::Text { body, .. } => body.as_str(),
            _ => "",
        };
        for text in [of_root, body] {
            let (some, is_everyone) = called(text, &names);
            people.extend(some);
            if is_everyone {
                people.extend(&members);
            }
        }
        people.remove(&self.by);
        let people = people.into_iter().map(|id| (id, position - 1));
        for (id, seen) in people.chain([(self.by, position)]) {
            if !members.contains(&id) {
                continue;
            }
            let new = Follow {
                choice: None,
                is_involved: true,
                seen,
            };
            let follow = self.data.follows.entry((thread, id)).or_insert(new);
            follow.is_involved = true;
            if id == self.by {
                follow.seen = follow.seen.max(seen);
            }
        }
    }

    fn edit(&mut self, id: MessageId, body: &str) -> Outcomes {
        let kept = self.data.messages.get(&id).ok_or(Unavailable)?;
        self.writes(kept.it.conversation)?;
        if kept.it.author != self.by || kept.is_deleted {
            return Err(Unavailable);
        }
        if body.trim().is_empty() && kept.it.quote.is_none() && !kept.it.asks_approval {
            return Err(Invalid);
        }
        let kept = self.data.messages.get_mut(&id).ok_or(Unavailable)?;
        let MessageContent::Text {
            body: known,
            is_edited,
        } = &mut kept.it.content
        else {
            return Err(Unavailable);
        };
        if known != body {
            body.clone_into(known);
            *is_edited = true;
            self.is_changed = true;
        }
        Ok(())
    }

    fn set_deleted(&mut self, id: MessageId, is_deleted: bool) -> Outcomes {
        let kept = self.data.messages.get(&id).ok_or(Unavailable)?;
        self.writes(kept.it.conversation)?;
        let is_text = matches!(kept.it.content, MessageContent::Text { .. });
        if kept.it.author != self.by || !is_text {
            return Err(Unavailable);
        }
        let kept = self.data.messages.get_mut(&id).ok_or(Unavailable)?;
        self.is_changed = kept.is_deleted != is_deleted;
        kept.is_deleted = is_deleted;
        if let Some(reply) = kept.it.reply {
            self.data.derive(reply.thread);
        }
        Ok(())
    }

    fn react(&mut self, id: MessageId, emoji: &wire::Emoji, is_on: bool) -> Outcomes {
        let chat = self.living(id)?;
        self.writes(chat)?;
        let me = self.by;
        let kept = self.data.messages.get_mut(&id).ok_or(Unavailable)?;
        let reactions = &mut kept.it.reactions;
        let ix = reactions.iter().position(|it| it.emoji == *emoji);
        match (ix, is_on) {
            (Some(ix), true) if !reactions[ix].by.contains(&me) => reactions[ix].by.push(me),
            (Some(ix), false) if reactions[ix].by.contains(&me) => {
                reactions[ix].by.retain(|it| *it != me);
                if reactions[ix].by.is_empty() {
                    reactions.remove(ix);
                }
            }
            (None, true) => {
                if reactions.len() >= limits::REACTIONS {
                    return Err(Full);
                }
                reactions.push(Reaction {
                    emoji: emoji.clone(),
                    by: vec![me],
                });
            }
            _ => return Ok(()),
        }
        self.is_changed = true;
        Ok(())
    }

    // Conversations

    fn is_name_free(&self, name: &str, except: ConversationId, only_open: bool) -> bool {
        let mut chats = self.data.chats.values();
        !chats.any(|chat| {
            chat.id != except
                && chat.kind == ConversationKind::Channel
                && chat.name == name
                && (!chat.is_private || !only_open && chat.members.contains(&self.by))
        })
    }

    fn create_channel(&mut self, new: &wire::NewChannel) -> Outcomes {
        if new.name.is_empty() || new.name != crate::channel_name(&new.name) {
            return Err(Invalid);
        }
        let is_known = |id| self.data.members.contains_key(id);
        if self.data.chats.contains_key(&new.id) || !new.members.iter().all(is_known) {
            return Err(Unavailable);
        }
        if !self.is_name_free(&new.name, new.id, false) {
            return Err(Taken);
        }
        let mut members = vec![self.by];
        members.extend(&new.members);
        let about = Conversation {
            id: new.id,
            kind: ConversationKind::Channel,
            name: new.name.clone(),
            description: new.description.clone(),
            members: members.clone(),
            managers: vec![self.by],
            posting: Posting::Everyone,
            project: None,
            is_private: new.is_private,
            is_archived: false,
        };
        self.data.chats.insert(new.id, about);
        self.tell(new.id, ChatLine::Joined);
        if !new.members.is_empty() {
            let members = new.members.clone();
            self.tell(new.id, ChatLine::Added { members });
        }
        self.let_in(new.id, &members);
        Ok(())
    }

    fn let_in(&mut self, id: ConversationId, members: &[MemberId]) {
        let last = self.last_position(id);
        for member in members {
            self.data.seen.insert((id, *member), last);
            self.access.push((*member, id));
        }
    }

    fn start_chat(&mut self, id: ConversationId, others: &[MemberId]) -> Outcomes {
        let mut wanted: BTreeSet<_> = others.iter().copied().collect();
        let is_known = |id: &MemberId| self.data.members.contains_key(id);
        if others.is_empty() || wanted.len() != others.len() || !wanted.insert(self.by) {
            return Err(Invalid);
        }
        if !others.iter().all(is_known) {
            return Err(Unavailable);
        }
        if let Some(to) = self.data.found(&wanted) {
            if to != id {
                self.replaced.push(Replaced { from: id, to });
            }
            return Ok(());
        }
        if self.data.chats.contains_key(&id) {
            return Err(Unavailable);
        }
        let mut members = vec![self.by];
        members.extend(others);
        let about = Conversation {
            id,
            kind: if others.len() == 1 {
                ConversationKind::Direct
            } else {
                ConversationKind::Group
            },
            name: String::new(),
            description: String::new(),
            members: members.clone(),
            managers: Vec::new(),
            posting: Posting::Everyone,
            project: None,
            is_private: true,
            is_archived: false,
        };
        self.data.chats.insert(id, about);
        self.data.last_positions.insert(id, 0);
        self.let_in(id, &members);
        self.is_changed = true;
        Ok(())
    }

    fn change_channel(
        &mut self,
        id: ConversationId,
        to: &ChannelField,
        only_if: Option<&ChannelField>,
    ) -> Outcomes {
        let id = self.name(id);
        let is_archive = matches!(to, ChannelField::Archived { .. });
        let mut chat = self.manages(id, is_archive)?.clone();
        let now = match to {
            ChannelField::Name { .. } => ChannelField::Name {
                value: chat.name.clone(),
            },
            ChannelField::Description { .. } => ChannelField::Description {
                value: chat.description.clone(),
            },
            ChannelField::Privacy { .. } => ChannelField::Privacy {
                is_private: chat.is_private,
            },
            ChannelField::Posting { .. } => ChannelField::Posting {
                value: chat.posting,
            },
            ChannelField::Archived { .. } => ChannelField::Archived {
                is_archived: chat.is_archived,
            },
            ChannelField::Project { .. } | ChannelField::Unknown => return Err(Unsupported),
        };
        if now == *to || only_if.is_some_and(|it| *it != now) {
            return Ok(());
        }
        let line = match to {
            ChannelField::Name { value } => {
                if !self.is_name_free(value, id, false) {
                    return Err(Taken);
                }
                let from = std::mem::replace(&mut chat.name, value.clone());
                ChatLine::Renamed {
                    from,
                    to: value.clone(),
                }
            }
            ChannelField::Description { value } => {
                chat.description.clone_from(value);
                ChatLine::Described
            }
            ChannelField::Privacy { is_private } => {
                if !is_private && !self.is_name_free(&chat.name, id, true) {
                    return Err(Taken);
                }
                chat.is_private = *is_private;
                ChatLine::Privacy {
                    is_private: *is_private,
                }
            }
            ChannelField::Posting { value } => {
                chat.posting = *value;
                ChatLine::Posting { posting: *value }
            }
            ChannelField::Archived { is_archived } => {
                chat.is_archived = *is_archived;
                ChatLine::Archived {
                    is_archived: *is_archived,
                }
            }
            ChannelField::Project { .. } | ChannelField::Unknown => return Err(Unsupported),
        };
        self.data.chats.insert(id, chat);
        self.tell(id, line);
        Ok(())
    }

    fn set_manager(&mut self, id: ConversationId, member: MemberId, is_manager: bool) {
        if let Some(chat) = self.data.chats.get_mut(&id) {
            chat.managers.retain(|it| *it != member);
            if is_manager {
                chat.managers.push(member);
            }
        }
        self.tell(id, ChatLine::Manager { member, is_manager });
    }

    fn add(&mut self, id: ConversationId, members: &[MemberId]) -> Outcomes {
        if members.is_empty() {
            return Err(Invalid);
        }
        let chat = self.data.chats.get(&id).ok_or(Unavailable)?;
        let is_in = chat.members.contains(&self.by);
        let is_open = !chat.is_private && !chat.is_archived;
        let may = match chat.kind {
            ConversationKind::Direct | ConversationKind::Unknown => false,
            ConversationKind::Group => is_in,
            ConversationKind::Channel if is_in => {
                !chat.is_archived && (is_open || chat.managers.contains(&self.by))
            }
            ConversationKind::Channel => is_open && members == [self.by],
        };
        if !may {
            return Err(Unavailable);
        }
        let new = members.iter().filter(|it| !chat.members.contains(it));
        let new: Vec<_> = new.copied().collect();
        if new.is_empty() {
            return Ok(());
        }
        let leads = !is_in && chat.managers.is_empty();
        if let Some(chat) = self.data.chats.get_mut(&id) {
            chat.members.extend(&new);
            if leads {
                chat.managers.push(self.by);
            }
        }
        let members = new.clone();
        self.tell(
            id,
            if is_in {
                ChatLine::Added { members }
            } else {
                ChatLine::Joined
            },
        );
        self.let_in(id, &new);
        Ok(())
    }

    fn remove(&mut self, id: ConversationId, member: MemberId) -> Outcomes {
        let chat = self.data.chats.get(&id).ok_or(Unavailable)?;
        let has = |id: &MemberId| chat.members.contains(id);
        let may = has(&self.by)
            && has(&member)
            && !chat.is_archived
            && match chat.kind {
                ConversationKind::Direct | ConversationKind::Unknown => false,
                ConversationKind::Group => chat.members.len() > 2,
                ConversationKind::Channel if member == self.by => {
                    !chat.is_private || chat.members.len() > 1
                }
                ConversationKind::Channel => chat.managers.contains(&self.by),
            };
        if !may {
            return Err(Unavailable);
        }
        let mut managers = chat.managers.clone();
        managers.retain(|it| *it != member);
        let heir = chat.members.iter().copied().find(|it| *it != member);
        let is_channel = chat.kind == ConversationKind::Channel;
        let heir = heir.filter(|_| managers.is_empty() && is_channel);
        if let Some(heir) = heir {
            self.set_manager(id, heir, true);
        }
        if let Some(chat) = self.data.chats.get_mut(&id) {
            chat.managers.retain(|it| *it != member);
            chat.members.retain(|it| *it != member);
        }
        self.data.seen.remove(&(id, member));
        self.access.push((member, id));
        self.tell(
            id,
            if member == self.by {
                ChatLine::Left
            } else {
                ChatLine::Removed { member }
            },
        );
        Ok(())
    }
}
