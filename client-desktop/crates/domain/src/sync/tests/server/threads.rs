//! As much of sections 21 and 22 as the inbox needs: replies, who follows them,
//! and reactions.

use inupm_protocol::{Emoji, Reaction, Replies, ReplyPlace, ThreadMark, Unread};

use super::{inbox::About, *};
use crate::called;

#[derive(Clone, Copy, Debug)]
pub(super) struct Mark {
    pub choice: Option<bool>,
    pub is_involved: bool,
    pub seen: u64,
}

impl Data {
    pub(super) fn replies_to(&self, root: MessageId) -> impl Iterator<Item = &Message> {
        let living = self.messages.values().filter(|it| !it.is_deleted);
        let all = living.map(|it| &it.it);
        all.filter(move |it| it.reply.is_some_and(|it| it.thread == root))
    }

    pub(super) fn replies(&self, root: MessageId) -> Option<Replies> {
        let mut all: Vec<_> = self.replies_to(root).collect();
        all.sort_by_key(|it| it.position);
        let last = all.last()?;
        let mut authors = Vec::new();
        for reply in all.iter().rev() {
            if !authors.contains(&reply.author) && authors.len() < limits::REPLY_AUTHORS {
                authors.push(reply.author);
            }
        }
        Some(Replies {
            count: u32::try_from(all.len()).expect("few"),
            last: last.position,
            last_at: last.at,
            authors,
        })
    }

    pub(super) fn thread_record(&self, me: MemberId, thread: MessageId) -> Option<ThreadMark> {
        let mark = self.follows.get(&(thread, me))?;
        let conversation = self.messages[&thread].it.conversation;
        if !self.chats[&conversation].members.contains(&me) {
            return None;
        }
        let news = self.replies_to(thread);
        let news = news.filter(|it| it.position.0 > mark.seen && it.author != me);
        let positions: Vec<_> = news.map(|it| it.position).collect();
        let first = positions.iter().min().copied();
        Some(ThreadMark {
            conversation,
            thread,
            choice: mark.choice,
            is_involved: mark.is_involved,
            seen: Position(mark.seen),
            unread: first.map(|first| Unread {
                count: u32::try_from(positions.len()).expect("few"),
                first,
            }),
            last_at: self.replies(thread).map(|it| it.last_at),
        })
    }

    pub(super) fn thread_keys(
        &self,
        me: MemberId,
        chat: ConversationId,
    ) -> impl Iterator<Item = RecordKey> {
        let own = self.follows.keys().filter(move |it| it.1 == me);
        let own = own.filter(move |it| self.messages[&it.0].it.conversation == chat);
        own.map(|it| RecordKey::ThreadMark { thread: it.0 })
    }

    /// Everything that counts replies.
    pub(super) fn note_thread(&mut self, thread: MessageId) {
        let id = self.messages[&thread].it.conversation;
        let scope = Some(Scope::Conversation { id });
        self.note(RecordKey::Message { id: thread }, scope, scope);
        self.note(RecordKey::ThreadMark { thread }, scope, scope);
    }

    fn root(&self, by: MemberId, id: MessageId) -> Outcomes<&Message> {
        let kept = self.messages.get(&id).ok_or(Unavailable)?;
        let is_there = !kept.is_deleted || self.replies(id).is_some();
        let is_in = self.chats[&kept.it.conversation].members.contains(&by);
        (is_there && is_in && kept.it.reply.is_none())
            .then_some(&kept.it)
            .ok_or(Unavailable)
    }

    /// Makes a message that was just sent a reply.
    pub(super) fn put_in_thread(
        &mut self,
        by: MemberId,
        id: MessageId,
        thread: MessageId,
        echo: Option<MessageId>,
    ) -> Outcomes {
        let root = self.root(by, thread)?.clone();
        let message = &mut self.messages.get_mut(&id).expect("it").it;
        if root.conversation != message.conversation {
            return Err(Unavailable);
        }
        message.reply = Some(ReplyPlace { thread, echo });
        let position = message.position.0;
        let texts = [&root.content, &message.content].map(|it| match it {
            MessageContent::Text { body, .. } => body.clone(),
            _ => String::new(),
        });
        let people = self
            .members
            .values()
            .map(|it| ((0, it.id.get()), &*it.name));
        let mut names: Vec<_> = people.collect();
        let teams = self.living_teams();
        names.extend(teams.iter().map(|it| ((1, it.id.get()), &*it.name)));
        let members = self.chats[&root.conversation].members.clone();
        let mut involved = BTreeSet::from([root.author, by]);
        for text in &texts {
            let (found, is_everyone) = called(text, &names);
            let is_found = |id: &MemberId| {
                found.iter().any(|it| match it {
                    (0, member) => *member == id.get(),
                    (_, team) => teams
                        .iter()
                        .any(|it| it.id.get() == *team && it.members.contains(id)),
                })
            };
            let all = members.iter().filter(|it| is_everyone || is_found(it));
            involved.extend(all.copied());
        }
        for who in involved.into_iter().filter(|it| members.contains(it)) {
            let mark = self.follows.entry((thread, who)).or_insert(Mark {
                choice: None,
                is_involved: true,
                seen: position - 1,
            });
            mark.is_involved = true;
            if who == by {
                mark.seen = mark.seen.max(position);
            }
        }
        self.note_thread(thread);
        Ok(())
    }

    pub(super) fn talk(&mut self, by: MemberId, command: &Command) -> Outcomes {
        match command {
            Command::React {
                message,
                emoji,
                is_on,
            } => self.react(by, *message, emoji, *is_on),
            Command::MarkThreadRead { thread, seen } => {
                let chat = self.root(by, *thread)?.conversation;
                let seen = seen.0.min(self.last_positions[&chat]);
                if let Some(mark) = self.follows.get_mut(&(*thread, by))
                    && mark.seen < seen
                {
                    mark.seen = seen;
                    let scope = Some(Scope::Conversation { id: chat });
                    let key = RecordKey::ThreadMark { thread: *thread };
                    self.note_for(Some(by), What::Record(key), scope, scope);
                }
                self.read_thread_items(by, *thread, seen);
                Ok(())
            }
            command => self.sort_inbox(by, command),
        }
    }

    fn react(&mut self, by: MemberId, id: MessageId, emoji: &Emoji, is_on: bool) -> Outcomes {
        let kept = self.messages.get(&id).ok_or(Unavailable)?;
        let chat = kept.it.conversation;
        self.can_write(by, chat)?;
        let is_text = matches!(kept.it.content, MessageContent::Text { .. });
        if kept.is_deleted || !is_text {
            return Err(Unavailable);
        }
        let reactions = &mut self.messages.get_mut(&id).expect("it").it.reactions;
        let known = reactions.iter_mut().find(|it| it.emoji == *emoji);
        if known.as_ref().is_some_and(|it| it.by.contains(&by)) == is_on {
            return Ok(());
        }
        match known {
            Some(known) if is_on => known.by.push(by),
            Some(known) => known.by.retain(|it| *it != by),
            None => reactions.push(Reaction {
                emoji: emoji.clone(),
                by: vec![by],
            }),
        }
        reactions.retain(|it| !it.by.is_empty());
        let scope = Some(Scope::Conversation { id: chat });
        self.note(RecordKey::Message { id }, scope, scope);
        self.tell_reaction(by, About::Message(id), is_on);
        Ok(())
    }
}
