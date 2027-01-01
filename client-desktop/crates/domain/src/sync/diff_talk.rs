//! The part of a diff that is about conversations and what is in them.

use std::collections::{HashMap, HashSet};

use inupm_protocol as wire;
use wire::{ChannelField, Command, RecordKey, files::FilePurpose, limits};

use super::{
    convert,
    diff::Diff,
    facts::Fact,
    own::{self, OwnSetting},
    talk::{self, Line},
    uploads::Upload,
};
use crate::{
    Conversation, MemberId, Message, MessageId, ProjectId, Reaction, ReactionKind, Robot, TaskId,
    Workspace, threads::ThreadMark,
};

/// A message of the screen in the one place that counts, and the thread it is
/// in.
type Said<'a> = (&'a Message, Option<MessageId>);

/// Everything in a conversation once, in the order of
/// [`Layout::in_order`](talk::Layout::in_order).
fn said(screen: &Conversation) -> Vec<Said<'_>> {
    let mut all = Vec::with_capacity(screen.messages.len() + screen.apart.len());
    for message in screen.messages.iter().chain(&screen.apart) {
        match message.said_in {
            // The second place of a reply.
            Some(said) if said.id != message.id => continue,
            Some(said) => all.push((message, said.parent)),
            None => all.push((message, None)),
        }
        let replies = message.replies.iter();
        all.extend(replies.map(|reply| (reply, Some(message.id))));
    }
    all
}

/// What the screen has to say about one conversation.
#[derive(Default)]
struct Found {
    edits: Vec<Command>,
    returned: Vec<Command>,
    gone: Vec<Command>,
    reactions: Vec<Command>,
    files: Vec<Command>,
    /// The files that those commands name.
    known_files: Vec<wire::File>,
    links: Vec<Fact>,
    /// The tasks that are not on the screen any more.
    gone_tasks: HashSet<TaskId>,
}

impl Diff<'_> {
    pub(super) fn talk(&mut self, screen: &Workspace) {
        for chat in &screen.conversations {
            self.new_chat(chat);
        }
        for chat in &screen.conversations {
            self.settings(chat);
        }
        self.docs(screen);
        let gone = self.view.tasks.keys();
        let gone = gone.filter(|id| !screen.tasks.contains_key(id));
        let gone: HashSet<_> = gone.copied().collect();
        for chat in &screen.conversations {
            self.messages(chat, &gone);
        }
        for chat in &screen.conversations {
            self.pins(chat);
        }
        self.saved(screen);
        for mark in &screen.thread_marks {
            self.thread_mark(mark);
        }
        for chat in &screen.conversations {
            self.read_mark(chat);
        }
        for chat in &screen.conversations {
            self.members(chat);
            self.managers(chat);
        }
    }

    fn new_chat(&mut self, screen: &Conversation) {
        let is_known = self.view.chats.contains_key(&screen.id);
        let me = self.view.me;
        let Some(id) = screen.id.on_wire().filter(|_| !is_known) else {
            return;
        };
        if !screen.members.contains(&me) {
            return;
        }
        let others = screen.members.iter().filter(|it| **it != me);
        let members: Vec<_> = others.filter_map(|it| it.on_wire()).collect();
        self.push(if screen.is_channel() {
            Command::CreateChannel(wire::NewChannel {
                id,
                name: screen.name.to_string(),
                description: screen.description.to_string(),
                is_private: screen.is_private,
                members,
            })
        } else {
            Command::StartChat { id, members }
        });
    }

    fn settings(&mut self, screen: &Conversation) {
        let Some(chat) = self.view.chats.get(&screen.id) else {
            return;
        };
        if !chat.is_channel() {
            return;
        }
        let about = &chat.about;
        let mut found = Vec::new();
        if *screen.name != *about.name && !screen.name.is_empty() {
            let value = screen.name.to_string();
            found.push(ChannelField::Name { value });
        }
        if *screen.description != *about.description {
            let value = screen.description.to_string();
            found.push(ChannelField::Description { value });
        }
        if screen.is_private != about.is_private {
            let is_private = screen.is_private;
            found.push(ChannelField::Privacy { is_private });
        }
        if screen.posting != convert::posting(about.posting) {
            let value = convert::wire_posting(screen.posting);
            found.push(ChannelField::Posting { value });
        }
        if screen.project != about.project.map(Into::into) {
            let value = screen.project.and_then(ProjectId::on_wire);
            found.push(ChannelField::Project { value });
        }
        if screen.is_archived != about.is_archived {
            let is_archived = screen.is_archived;
            found.push(ChannelField::Archived { is_archived });
        }
        // Nobody can set anything while it is archived.
        found.sort_by_key(|to| *to != ChannelField::Archived { is_archived: false });
        let id = about.id;
        for to in found {
            self.set(id, to);
        }
    }

    fn set(&mut self, id: wire::ConversationId, to: ChannelField) {
        let chat = self.view.chats.get(&id.into());
        let Some(before) = chat.and_then(|chat| talk::channel_field(&chat.about, &to)) else {
            return;
        };
        let change = OwnSetting {
            conversation: id,
            before: before.clone(),
            after: to,
        };
        let Some((to, goes_back)) = own::note(self.settings, change) else {
            return;
        };
        self.push(Command::ChangeChannel {
            conversation: id,
            to,
            only_if: goes_back.then_some(before),
        });
    }

    fn messages(&mut self, screen: &Conversation, gone_tasks: &HashSet<TaskId>) {
        let Some(chat) = self.view.chats.get(&screen.id) else {
            return;
        };
        let layout = chat.layout();
        let mut known = layout.in_order().into_iter().peekable();
        let there = said(screen);
        let mut there = there.into_iter().peekable();
        let mut found = Found {
            gone_tasks: gone_tasks.clone(),
            ..Found::default()
        };
        // Nearly always both are the same, except for something at the end.
        while let (Some(line), Some((message, _))) = (known.peek(), there.peek()) {
            if line.id != message.id {
                break;
            }
            self.compare(line, message, &mut found);
            known.next();
            there.next();
        }
        let mut rest: HashMap<MessageId, Said<'_>> = HashMap::new();
        let mut new = Vec::new();
        for said in there.filter(|(it, _)| !it.is_deleted) {
            rest.insert(said.0.id, said);
            new.push(said);
        }
        let me = self.view.me;
        let mut kept = HashSet::new();
        for line in known {
            if let Some((message, _)) = rest.get(&line.id) {
                kept.insert(line.id);
                self.compare(line, message, &mut found);
            } else if line.body().is_some() && (line.is_by(me) || line.record.rule.is_some()) {
                let message = line.record.id;
                found.gone.push(Command::DeleteMessage { message });
            }
        }
        new.retain(|(message, _)| !kept.contains(&message.id));

        let conversation = chat.about.id;
        let mut commands = Vec::new();
        for (message, thread) in new {
            commands.extend(self.new_message(screen, conversation, message, thread));
        }
        for file in found.known_files {
            self.bin.put_file(file);
        }
        // A new message says its own by itself, once it is there.
        let mut links = found.links;
        let sent = commands.iter().filter_map(|command| match command {
            Command::SendMessage(new) if new.shares.is_none() => Some(new.id),
            _ => None,
        });
        let sent: Vec<_> = sent.collect();
        if !sent.is_empty() {
            links.extend(said(screen).into_iter().filter_map(|(message, _)| {
                let id = message.id.on_wire().filter(|id| sent.contains(id))?;
                let task = message.task.and_then(TaskId::on_wire)?;
                Some(Fact::Link {
                    message: id,
                    task: Some(task),
                })
            }));
        }
        let found = [
            found.returned,
            found.files,
            found.edits,
            found.gone,
            found.reactions,
        ];
        for command in commands.into_iter().chain(found.into_iter().flatten()) {
            self.push(command);
        }
        for link in links {
            self.set_fact(link);
        }
    }

    fn new_message(
        &mut self,
        screen: &Conversation,
        conversation: wire::ConversationId,
        message: &Message,
        thread: Option<MessageId>,
    ) -> Option<Command> {
        let id = message.id.on_wire()?;
        let is_own = message.author == self.view.me;
        if !is_own && !is_rule(message) || message.event.is_some() {
            return None;
        }
        let is_known = self.bin.holds(RecordKey::Message { id });
        if is_known || self.view.lost_message(message.id) {
            return Some(Command::RestoreMessage { message: id });
        }
        if !is_own {
            return None;
        }
        let forwards = message.quote.as_ref().and_then(|quote| {
            let from = quote.through.or(quote.source())?;
            from.id.on_wire()
        });
        let shares_doc = message.doc.as_ref().and_then(|it| it.id.on_wire());
        let shares = message.task.filter(|_| message.shared.is_some());
        let shares = shares.and_then(TaskId::on_wire);
        let says_nothing = message.body.is_empty()
            && message.files.is_empty()
            && forwards.is_none()
            && shares.is_none()
            && shares_doc.is_none();
        // A card goes with its request.
        if message.asked.is_some() || says_nothing {
            return None;
        }
        let mut echoes = screen.messages.iter().rev();
        let echo = thread.and_then(|_| {
            let is_echo = |it: &&Message| {
                it.id != message.id && it.said_in.is_some_and(|said| said.id == message.id)
            };
            echoes.find(is_echo)?.id.on_wire()
        });
        let thread = match thread {
            Some(thread) => Some(thread.on_wire()?),
            None => None,
        };
        let mut files = Vec::with_capacity(message.files.len());
        for file in &message.files {
            let id = file.id.on_wire()?;
            files.push(id);
            self.bin.put_file(convert::wire_file(file, id));
            if let Some(upload) = Upload::of(file, FilePurpose::Message) {
                self.files.insert(id, upload);
            }
        }
        Some(Command::SendMessage(wire::NewMessage {
            files,
            thread,
            echo,
            forwards,
            shares,
            shares_doc,
            ..wire::NewMessage::text(id, conversation, &*message.body)
        }))
    }

    /// The same message on both sides.
    fn compare(&self, line: &Line, message: &Message, found: &mut Found) {
        let me = self.view.me;
        let id = line.record.id;
        let is_own = message.author == me && line.is_by(me);
        let can_delete = is_own || is_rule(message);
        let Some(body) = line.body() else {
            let is_back = can_delete && message.is_said() && line.record.replies.is_some();
            if is_back && line.record.content == wire::MessageContent::Deleted {
                found.returned.push(Command::RestoreMessage { message: id });
            }
            return;
        };
        if message.event.is_some() {
            return;
        }
        if message.is_deleted {
            if can_delete {
                found.gone.push(Command::DeleteMessage { message: id });
            }
            return;
        }
        if is_own {
            self.compare_files(line, message, found);
        }
        let is_empty = message.body.is_empty()
            && line.record.quote.is_none()
            && !line.record.asks_approval
            && !line.record.shares_task
            && !line.record.shares_doc
            && message.files.is_empty();
        if is_own && *message.body != **body && !is_empty {
            let body = message.body.to_string();
            found.edits.push(Command::EditMessage { message: id, body });
        }
        self.compare_link(line, message, found);
        for (emoji, is_on) in changed_reactions(&message.reactions, &line.record.reactions, me) {
            found.reactions.push(Command::React {
                message: id,
                emoji,
                is_on,
            });
        }
    }

    /// Which task it is about. One that is about to be deleted lets go by
    /// itself, and so does one that the message only shows.
    fn compare_link(&self, line: &Line, message: &Message, found: &mut Found) {
        if line.record.shares_task || message.shared.is_some() {
            return;
        }
        let is_there = |id: wire::TaskId| self.view.tasks.contains_key(&id.into());
        let shown = message.task.and_then(TaskId::on_wire);
        let shown = shown.filter(|id| is_there(*id));
        let known = self.view.task_of(&line.record);
        let known = known.filter(|id| !found.gone_tasks.contains(&(*id).into()));
        if shown != known {
            found.links.push(Fact::Link {
                message: line.record.id,
                task: shown,
            });
        }
    }

    fn compare_files(&self, line: &Line, message: &Message, found: &mut Found) {
        let known = &line.record.files;
        if known.is_empty() && message.files.is_empty() {
            return;
        }
        let id = line.record.id;
        for file in known {
            if message.files.iter().all(|it| it.id.0 != file.id.get()) {
                found.known_files.push(file.clone());
                found.files.push(Command::RemoveFile {
                    message: id,
                    file: file.id,
                });
            }
        }
        for shown in &message.files {
            let Some(file) = shown.id.on_wire() else {
                continue;
            };
            if known.iter().all(|it| it.id != file) {
                if self.bin.file(file).is_none() {
                    found.known_files.push(convert::wire_file(shown, file));
                }
                found.files.push(Command::RestoreFile { message: id, file });
            }
        }
    }

    // Marks

    fn pins(&mut self, screen: &Conversation) {
        let Some(chat) = self.view.chats.get(&screen.id) else {
            return;
        };
        let shown = screen.pins.iter().map(|pin| pin.path.id);
        let known = chat.pins.iter().map(|pin| pin.message.into());
        let (new, gone) = differences(shown, known);
        for message in new {
            self.push(Command::PinMessage { message });
        }
        for message in gone {
            self.push(Command::UnpinMessage { message });
        }
    }

    fn saved(&mut self, screen: &Workspace) {
        let shown = screen.saved.iter().map(|saved| saved.path.id);
        let known = self.view.saved.iter().map(|saved| saved.message.into());
        let (new, gone) = differences(shown, known);
        for message in new {
            self.push(Command::SaveMessage { message });
        }
        for message in gone {
            self.push(Command::UnsaveMessage { message });
        }
    }

    fn thread_mark(&mut self, screen: &ThreadMark) {
        let (Some(chat), Some(thread)) =
            (self.view.chats.get(&screen.chat), screen.parent.on_wire())
        else {
            return;
        };
        let known = chat.marks.get(&thread);
        let choice = known.and_then(|mark| mark.choice);
        let mut commands = Vec::new();
        if let Some(is_followed) = screen.is_followed.filter(|it| Some(*it) != choice) {
            commands.push(Command::FollowThread {
                thread,
                is_followed,
            });
        }
        if let (Some(known), Some(told)) = (known, screen.told)
            && told.unread == 0
            && chat.thread_news(known, self.view.me).count > 0
            && let Some(seen) = chat.last_reply(thread)
        {
            let seen = wire::Position(seen);
            commands.push(Command::MarkThreadRead { thread, seen });
        }
        for command in commands {
            self.push(command);
        }
    }

    /// The person saw everything that is here now. An older part says nothing
    /// about the end.
    fn read_mark(&mut self, screen: &Conversation) {
        if screen.is_unread() || screen.mine.is_kept_unread {
            return;
        }
        let me = self.view.me;
        let chat = self.view.chats.get(&screen.id);
        let chat = chat.filter(|it| it.timeline.island.is_none() && it.news(me).count > 0);
        let Some((chat, seen)) = chat.and_then(|chat| Some((chat, chat.last_line()?))) else {
            return;
        };
        let command = Command::MarkRead {
            conversation: chat.about.id,
            seen: wire::Position(seen),
        };
        self.push(command);
    }

    // People

    fn members(&mut self, screen: &Conversation) {
        let Some(chat) = self.view.chats.get(&screen.id) else {
            return;
        };
        if convert::are_same(&screen.members, &chat.about.members) {
            return;
        }
        let me = self.view.me;
        let conversation = chat.about.id;
        let new = screen.members.iter().filter(|id| !chat.has(**id));
        let (own, others): (Vec<_>, Vec<_>) = new
            .filter_map(|id| id.on_wire())
            .partition(|id| id.get() == me.0);
        let gone = chat.about.members.iter().copied();
        let gone = gone.filter(|id| !screen.members.contains(&(*id).into()));
        let mut gone: Vec<_> = gone.collect();
        // Whoever left can take nobody else out.
        gone.sort_by_key(|id| id.get() == me.0);
        let own = own.chunks(limits::ADDED_MEMBERS);
        for members in own.chain(others.chunks(limits::ADDED_MEMBERS)) {
            self.push(Command::AddToChannel {
                conversation,
                members: members.to_vec(),
            });
        }
        for member in gone {
            self.push(Command::RemoveFromChannel {
                conversation,
                member,
            });
        }
    }

    /// Only what a manager says. Whoever joins an empty channel or leaves one
    /// gets or gives that by itself.
    fn managers(&mut self, screen: &Conversation) {
        let me = self.view.me;
        let Some(chat) = self.view.chats.get(&screen.id) else {
            return;
        };
        let conversation = chat.about.id;
        let known = &chat.about.managers;
        let is_mine = chat.is_channel() && chat.has(me) && known.iter().any(|it| it.get() == me.0);
        if !is_mine || convert::are_same(&screen.managers, known) {
            return;
        }
        let is_known = |id: &wire::MemberId| known.contains(id);
        let shown = screen.managers.iter().filter(|it| chat.has(**it));
        let new = shown.filter_map(|id| id.on_wire());
        let new: Vec<_> = new.filter(|id| !is_known(id)).collect();
        let gone = known.iter().copied().filter(|id| {
            let id = (*id).into();
            screen.members.contains(&id) && !screen.managers.contains(&id)
        });
        let mut gone: Vec<_> = gone.collect();
        gone.sort_by_key(|id| id.get() == me.0);
        let new = new.into_iter().map(|id| (id, true));
        for (member, is_manager) in new.chain(gone.into_iter().map(|id| (id, false))) {
            self.push(Command::SetManager {
                conversation,
                member,
                is_manager,
            });
        }
    }
}

/// What is only in the first list, and what is only in the second.
fn differences(
    shown: impl Iterator<Item = MessageId>,
    known: impl Iterator<Item = MessageId>,
) -> (Vec<wire::MessageId>, Vec<wire::MessageId>) {
    let shown: Vec<_> = shown.collect();
    let known: Vec<_> = known.collect();
    if shown == known {
        return (Vec::new(), Vec::new());
    }
    let only = |list: &[MessageId], other: &[MessageId]| {
        let other: HashSet<_> = other.iter().collect();
        let only = list.iter().filter(|it| !other.contains(it));
        only.filter_map(|it| it.on_wire()).collect()
    };
    (only(&shown, &known), only(&known, &shown))
}

/// Anyone who may write there can delete what a rule said, and bring it back.
fn is_rule(message: &Message) -> bool {
    matches!(message.author.robot(), Some(Robot::Rule(_)))
}

/// What one person has to say about the reactions to something.
pub(super) fn changed_reactions(
    shown: &[Reaction],
    known: &[wire::Reaction],
    me: MemberId,
) -> Vec<(wire::Emoji, bool)> {
    if shown.is_empty() && known.is_empty() {
        return Vec::new();
    }
    let shown = shown.iter().filter(|it| it.by.contains(&me));
    let shown: Vec<&ReactionKind> = shown.map(|it| &it.kind).collect();
    let known = known
        .iter()
        .filter(|it| it.by.iter().any(|by| by.get() == me.0));
    let known: Vec<_> = known
        .filter_map(|it| Some((convert::reaction(&it.emoji)?, &it.emoji)))
        .collect();
    let new = shown
        .iter()
        .filter(|kind| known.iter().all(|(it, _)| it != **kind));
    let new = new.filter_map(|kind| Some((convert::wire_reaction(kind)?, true)));
    let gone = known.iter().filter(|(it, _)| !shown.contains(&it));
    new.chain(gone.map(|(_, emoji)| ((*emoji).clone(), false)))
        .collect()
}
