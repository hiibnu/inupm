//! Section 3: what each command does, and to whom it is news.

use super::*;

impl Data {
    pub(super) fn note(&mut self, key: RecordKey, before: Option<Scope>, after: Option<Scope>) {
        self.note_for(None, What::Record(key), before, after);
    }

    pub(super) fn note_for(
        &mut self,
        member: Option<MemberId>,
        what: What,
        before: Option<Scope>,
        after: Option<Scope>,
    ) {
        self.events.push(Event {
            seq: self.seq,
            what,
            member,
            before,
            after,
        });
    }

    pub(super) fn run(&mut self, by: MemberId, commands: &[Command]) -> Result<(), Refusal> {
        let first = self.events.len();
        let old = self.seq;
        self.seq += 1;
        let people: Vec<_> = self.members.keys().copied().collect();
        let before: Vec<_> = people.iter().map(|it| self.scopes(*it)).collect();
        for (ix, command) in commands.iter().enumerate() {
            self.one_and_tell(by, command).map_err(|reason| Refusal {
                command: u32::try_from(ix).expect("few"),
                reason,
            })?;
        }
        for (member, before) in people.into_iter().zip(before) {
            let after = self.scopes(member);
            for scope in before.symmetric_difference(&after) {
                self.note_for(Some(member), What::Access, None, Some(*scope));
            }
        }
        if self.events.len() == first {
            self.seq = old;
        }
        Ok(())
    }

    fn one_and_tell(&mut self, by: MemberId, command: &Command) -> Outcomes {
        if !self.post.is_on {
            return self.one(by, command);
        }
        if let Some(done) = self.approve(by, command) {
            return done;
        }
        if let Some(done) = self.docs(by, command) {
            return done;
        }
        if let Some(done) = self.aim(by, command) {
            return done;
        }
        if let Some(done) = self.automate(by, command) {
            return done;
        }
        let (dates, events) = (self.dates(), self.events.len());
        match self.one(by, command) {
            Err(Unsupported) => self.talk(by, command)?,
            done => done?,
        }
        match command {
            Command::SendMessage(new) => {
                if let Some(thread) = new.thread {
                    self.put_in_thread(by, new.id, thread, new.echo)?;
                }
                self.tell_message(by, new.id, false);
            }
            Command::EditMessage { .. } | Command::EditComment { .. }
                if self.events.len() == events => {}
            Command::EditMessage { message, .. } => self.tell_message(by, *message, true),
            Command::DeleteMessage { message } | Command::RestoreMessage { message } => {
                if let Some(reply) = self.messages[message].it.reply {
                    self.note_thread(reply.thread);
                }
            }
            Command::MarkRead { conversation, .. } => self.read_mentions(by, *conversation),
            Command::AddComment(new) => self.tell_comment(by, new.id, false),
            Command::EditComment { comment, .. } => self.tell_comment(by, *comment, true),
            _ => {}
        }
        self.tell_tasks(by, command, &dates);
        Ok(())
    }

    fn one(&mut self, by: MemberId, command: &Command) -> Outcomes {
        match command {
            Command::SendMessage(wire::NewMessage {
                id,
                conversation,
                body,
                shares,
                shares_doc,
                forwards,
                files,
                ..
            }) => {
                let link = shares.map(|it| self.share(by, it)).transpose()?;
                let mut doc = shares_doc.map(|it| self.share_doc(by, it)).transpose()?;
                let passed = forwards.map(|it| self.pass_on(by, it)).transpose()?;
                let quote = passed.map(|(quote, shown)| {
                    doc = shown;
                    quote
                });
                let brings = link.is_some() || doc.is_some() || quote.is_some();
                let body = if brings && body.is_empty() {
                    String::new()
                } else {
                    text(body, limits::MESSAGE)?
                };
                let chat = self.can_write(by, *conversation)?;
                let may_post = chat.posting == Posting::Everyone || chat.managers.contains(&by);
                if !may_post || self.messages.contains_key(id) || self.is_waiting(*id) {
                    return Err(Unavailable);
                }
                let content = MessageContent::Text {
                    body,
                    is_edited: false,
                };
                let files = self.take_uploads(by, files)?;
                self.say(by, *id, *conversation, content);
                let message = &mut self.messages.get_mut(id).expect("it").it;
                message.files = files;
                (message.shares_task, message.task) = (link.is_some(), link);
                (message.shares_doc, message.doc) = (doc.is_some(), doc);
                message.quote = quote;
                if let Some(task) = shares {
                    self.touch(*task);
                }
                Ok(())
            }
            Command::EditMessage { message, body } => {
                let body = text(body, limits::MESSAGE)?;
                let kept = self.own_message(by, *message)?;
                if kept.is_deleted {
                    return Err(Unavailable);
                }
                if matches!(&kept.it.content, MessageContent::Text { body: old, .. } if *old == body)
                {
                    return Ok(());
                }
                kept.it.content = MessageContent::Text {
                    body,
                    is_edited: true,
                };
                let scope = Some(Scope::Conversation {
                    id: kept.it.conversation,
                });
                self.note(RecordKey::Message { id: *message }, scope, scope);
                Ok(())
            }
            Command::DeleteMessage { message } => self.set_message(by, *message, true),
            Command::RestoreMessage { message } => self.set_message(by, *message, false),
            Command::MarkRead { conversation, seen } => {
                let last = self.last_positions.get(conversation).copied();
                let known = self.seen.get_mut(&(*conversation, by)).ok_or(Unavailable)?;
                let seen = seen.0.min(last.unwrap_or(0));
                if seen > *known {
                    *known = seen;
                    self.note_seen(by, *conversation);
                }
                Ok(())
            }
            Command::CreateTask(new) => self.create(by, new),
            Command::ChangeTask { task, to, only_if } => {
                self.change(by, *task, to, only_if.as_ref())
            }
            Command::PlaceTask { task, after } => self.place(by, *task, *after),
            Command::DeleteTask { task } => self.set_task(by, *task, true),
            Command::RestoreTask { task } => self.set_task(by, *task, false),
            Command::AddToChannel {
                conversation,
                members,
            } => self.add(by, *conversation, members),
            Command::RemoveFromChannel {
                conversation,
                member,
            } => self.remove(by, *conversation, *member),
            // The server of step 1. Those after it are tested in backend/.
            command if self.own.is_on => match self.own(by, command) {
                Err(Unsupported) => self.work(by, command),
                done => done,
            },
            command if self.work.is_on => self.work(by, command),
            _ => Err(Unsupported),
        }
    }

    // Messages

    /// What goes on of a message without files. Of one that shows a document,
    /// that too if they see it.
    fn pass_on(
        &self,
        by: MemberId,
        id: MessageId,
    ) -> Outcomes<(wire::Quote, Option<wire::DocLink>)> {
        let kept = self.messages.get(&id).filter(|it| !it.is_deleted);
        let it = &kept.ok_or(Unavailable)?.it;
        let place = it.conversation;
        if !self.sees(by, Scope::Conversation { id: place }) {
            return Err(Unavailable);
        }
        let MessageContent::Text { body, .. } = &it.content else {
            return Err(Unavailable);
        };
        let doc = it.doc.as_ref();
        let doc = doc.and_then(|it| self.share_doc(by, it.doc).ok());
        let quote = it.quote.clone().unwrap_or_else(|| wire::Quote {
            author: it.author,
            at: it.at,
            body: body.clone(),
            files: Vec::new(),
            rule: it.rule.as_ref().map(|it| self.by_rule(it.id)),
            source: Some(wire::MessagePlace {
                conversation: place,
                message: id,
                thread: it.reply.map(|it| it.thread),
            }),
        });
        if quote.body.is_empty() && doc.is_none() {
            return Err(Unavailable);
        }
        Ok((quote, doc))
    }

    pub(super) fn say(
        &mut self,
        by: MemberId,
        id: MessageId,
        conversation: ConversationId,
        content: MessageContent,
    ) -> u64 {
        let last = self.last_positions.entry(conversation).or_insert(0);
        *last += 1;
        let position = *last;
        let at = real_time();
        let it = Message::new(id, conversation, Position(position), by, at, content);
        let is_deleted = false;
        self.messages.insert(id, Kept { it, is_deleted });
        let scope = Scope::Conversation { id: conversation };
        self.note(RecordKey::Message { id }, None, Some(scope));
        position
    }

    /// A line about the conversation.
    fn tell(&mut self, by: MemberId, chat: ConversationId, line: ChatLine) -> u64 {
        // Far from what the devices make in the time of a test.
        let next = (1 << 53) + self.messages.len() as u64;
        let id = MessageId::new(next).expect("below the limit");
        self.say(by, id, chat, MessageContent::Line { line })
    }

    fn own_message(&mut self, by: MemberId, id: MessageId) -> Outcomes<&mut Kept<Message>> {
        let kept = self.messages.get(&id).ok_or(Unavailable)?;
        self.can_write(by, kept.it.conversation)?;
        let is_own = kept.it.author == by
            && kept.it.rule.is_none()
            && matches!(kept.it.content, MessageContent::Text { .. });
        let kept = self.messages.get_mut(&id);
        kept.filter(|_| is_own).ok_or(Unavailable)
    }

    fn set_message(&mut self, by: MemberId, id: MessageId, is_deleted: bool) -> Outcomes {
        let conversation = self.messages.get(&id).ok_or(Unavailable)?.it.conversation;
        let is_open = self.can_write(by, conversation).is_ok() && !self.is_guest(by);
        let kept = self.messages.get_mut(&id).expect("it");
        let kept = if kept.it.rule.is_some() && is_open {
            kept
        } else {
            self.own_message(by, id)?
        };
        if kept.is_deleted == is_deleted {
            return Ok(());
        }
        kept.is_deleted = is_deleted;
        let link = kept.it.task.clone();
        let scope = Some(Scope::Conversation {
            id: kept.it.conversation,
        });
        if let Some(link) = link {
            self.touch(link.task);
        }
        let (before, after) = if is_deleted {
            (scope, None)
        } else {
            (None, scope)
        };
        self.note(RecordKey::Message { id }, before, after);
        Ok(())
    }

    fn note_seen(&mut self, by: MemberId, conversation: ConversationId) {
        let scope = Some(Scope::Conversation { id: conversation });
        let key = RecordKey::ReadMark { conversation };
        self.note_for(Some(by), What::Record(key), scope, scope);
    }

    // Tasks

    fn fits(&self, id: ProjectId, field: &TaskField) -> Outcomes<TaskField> {
        let (project, keeper) = &self.projects[&id];
        Ok(match field {
            TaskField::Title { value } => {
                let value = limits::clean_title(value);
                if value.is_empty() || !limits::fits(&value, limits::TASK_TITLE) {
                    return Err(Invalid);
                }
                TaskField::Title { value }
            }
            TaskField::Description { value } => {
                let value = limits::clean_text(value).to_owned();
                if !limits::fits(&value, limits::TASK_DESCRIPTION) {
                    return Err(Invalid);
                }
                TaskField::Description { value }
            }
            TaskField::Stage { value } => {
                let is_there = project.stages.iter().any(|stage| stage.id == *value);
                is_there.then(|| field.clone()).ok_or(Unavailable)?
            }
            TaskField::Owner { value } => {
                let is_active = self.members.get(value).is_some_and(|it| it.is_active);
                let is_fitting = is_active && keeper.is_none_or(|keeper| keeper == *value);
                is_fitting.then(|| field.clone()).ok_or(Unavailable)?
            }
            TaskField::Priority {
                value: Priority::Unknown,
            }
            | TaskField::Whole { .. }
            | TaskField::Value { .. }
            | TaskField::Repeat { .. }
            | TaskField::Unknown => return Err(Unsupported),
            TaskField::Dates { value } => {
                let Dates { start, due } = value;
                if matches!((start, due), (Some(start), Some(due)) if *start > due.day) {
                    return Err(Invalid);
                }
                field.clone()
            }
            TaskField::Priority { .. } => field.clone(),
        })
    }

    pub(super) fn create(&mut self, by: MemberId, new: &NewTask) -> Outcomes {
        self.can_work(by, new.project)?;
        if self.tasks.contains_key(&new.id) {
            return Err(Unavailable);
        }
        let fields = [
            TaskField::Title {
                value: new.title.clone(),
            },
            TaskField::Description {
                value: new.description.clone(),
            },
            TaskField::Stage { value: new.stage },
            TaskField::Priority {
                value: new.priority,
            },
            TaskField::Owner { value: new.owner },
            TaskField::Dates { value: new.dates },
        ];
        let fields: Vec<_> = fields
            .iter()
            .map(|field| self.fits(new.project, field))
            .collect::<Outcomes<_>>()?;
        if new.after == Some(new.id) {
            return Err(Invalid);
        }
        let rank = self.rank_after(by, new.after)?;
        let number = self.last_numbers.entry(new.project).or_insert(0);
        *number += 1;
        let mut task = Task {
            id: new.id,
            project: new.project,
            number: *number,
            title: String::new(),
            description: String::new(),
            stage: new.stage,
            priority: Priority::Normal,
            owner: new.owner,
            dates: Dates::default(),
            rank,
            created_by: by,
            created_at: real_time(),
            details: wire::TaskDetails::default(),
        };
        for field in fields {
            set(&mut task, field);
        }
        let is_deleted = false;
        self.tasks.insert(
            new.id,
            Kept {
                it: task,
                is_deleted,
            },
        );
        let scope = Scope::Project { id: new.project };
        self.note(RecordKey::Task { id: new.id }, None, Some(scope));
        if self.said.is_on {
            let task = self.tasks[&new.id].it.clone();
            self.begin_task(by, &task, new.details.origin);
        }
        if new.details.is_empty() {
            Ok(())
        } else if self.work.is_on {
            self.fill(by, new)
        } else {
            Err(Unsupported)
        }
    }

    /// The task, if someone may change it.
    pub(super) fn open_task(&self, by: MemberId, id: TaskId) -> Outcomes<&Kept<Task>> {
        let kept = self.tasks.get(&id).ok_or(Unavailable)?;
        self.can_work(by, kept.it.project)?;
        Ok(kept)
    }

    fn change(
        &mut self,
        by: MemberId,
        id: TaskId,
        to: &TaskField,
        only_if: Option<&TaskField>,
    ) -> Outcomes {
        if only_if.is_some_and(|only_if| !only_if.is_same_field(to)) {
            return Err(Invalid);
        }
        if self.work.is_on
            && matches!(
                to,
                TaskField::Whole { .. } | TaskField::Value { .. } | TaskField::Repeat { .. }
            )
        {
            return self.change_part(by, id, to, only_if);
        }
        let kept = self.open_task(by, id)?;
        if kept.is_deleted {
            return Err(Unavailable);
        }
        let project = kept.it.project;
        let mut task = kept.it.clone();
        let to = self.fits(project, to)?;
        if let Some(only_if) = only_if {
            let mut same = task.clone();
            set(&mut same, only_if.clone());
            if same != task {
                return Ok(());
            }
        }
        let is_moved = matches!(to, TaskField::Stage { .. });
        set(&mut task, to);
        if task != kept.it {
            let old = kept.it.clone();
            self.put_task(task);
            self.follow(by, &old);
            if is_moved {
                self.work.leavers.retain(|it| it.task != id);
            }
        }
        Ok(())
    }

    pub(super) fn put_task(&mut self, task: Task) {
        let id = task.id;
        let scope = Some(Scope::Project { id: task.project });
        self.tasks.get_mut(&id).expect("it").it = task;
        self.note(RecordKey::Task { id }, scope, scope);
    }

    fn set_task(&mut self, by: MemberId, id: TaskId, is_deleted: bool) -> Outcomes {
        let kept = self.open_task(by, id)?;
        if kept.is_deleted == is_deleted {
            return Ok(());
        }
        let scope = Some(Scope::Project {
            id: kept.it.project,
        });
        self.tasks.get_mut(&id).expect("it").is_deleted = is_deleted;
        let (before, after) = if is_deleted {
            (scope, None)
        } else {
            (None, scope)
        };
        self.note(RecordKey::Task { id }, before, after);
        if self.work.is_on && !is_deleted {
            self.part_circles(id);
            self.is_back(id);
        }
        Ok(())
    }

    fn ranks(&self) -> Vec<(Rank, TaskId)> {
        let mut ranks: Vec<_> = self
            .tasks
            .values()
            .map(|kept| (kept.it.rank, kept.it.id))
            .collect();
        ranks.sort();
        ranks
    }

    /// The place of `after` among all tasks and the one below it.
    fn below(&self, by: MemberId, after: Option<TaskId>) -> Outcomes<usize> {
        let Some(after) = after else {
            return Ok(0);
        };
        let kept = self.tasks.get(&after).ok_or(Unavailable)?;
        let id = kept.it.project;
        if !self.sees(by, Scope::Project { id }) {
            return Err(Unavailable);
        }
        let place = self.ranks().iter().position(|(_, id)| *id == after);
        Ok(place.expect("it") + 1)
    }

    fn rank_after(&mut self, by: MemberId, after: Option<TaskId>) -> Outcomes<Rank> {
        let ix = self.below(by, after)?;
        for _ in 0..2 {
            let ranks = self.ranks();
            let before = ix.checked_sub(1).map(|ix| ranks[ix].0);
            if let Some(rank) = Rank::between(before, ranks.get(ix).map(|it| it.0)) {
                return Ok(rank);
            }
            for (place, (_, id)) in (1..).zip(ranks) {
                let kept = self.tasks.get_mut(&id).expect("it");
                kept.it.rank = Rank(place * Rank::GAP);
                let task = kept.it.clone();
                if !kept.is_deleted {
                    self.put_task(task);
                }
            }
        }
        panic!("there is room now")
    }

    fn place(&mut self, by: MemberId, id: TaskId, after: Option<TaskId>) -> Outcomes {
        if after == Some(id) {
            return Err(Invalid);
        }
        if self.open_task(by, id)?.is_deleted {
            return Err(Unavailable);
        }
        let ix = self.below(by, after)?;
        if self.ranks().get(ix).is_some_and(|it| it.1 == id) {
            return Ok(());
        }
        let rank = self.rank_after(by, after)?;
        let mut task = self.tasks[&id].it.clone();
        task.rank = rank;
        self.put_task(task);
        Ok(())
    }

    // Members

    fn chat_mut(&mut self, id: ConversationId) -> &mut Conversation {
        self.chats.get_mut(&id).expect("it was checked")
    }

    pub(super) fn note_chat(&mut self, id: ConversationId) {
        let scope = Some(Scope::Conversation { id });
        self.note(RecordKey::Conversation { id }, scope, scope);
    }

    fn add(&mut self, by: MemberId, id: ConversationId, members: &[MemberId]) -> Outcomes {
        if members.is_empty() || members.len() > limits::ADDED_MEMBERS {
            return Err(Invalid);
        }
        let chat = self.chats.get(&id).ok_or(Unavailable)?;
        let is_in = chat.members.contains(&by);
        let may = if is_in {
            !chat.is_private || chat.managers.contains(&by)
        } else {
            members == [by] && !chat.is_private
        };
        let are_active = members
            .iter()
            .all(|id| self.members.get(id).is_some_and(|it| it.is_active));
        if !may || chat.is_archived || self.is_guest(by) || !are_active {
            return Err(Unavailable);
        }
        let mut new = Vec::new();
        for member in members {
            if !chat.members.contains(member) && !new.contains(member) {
                new.push(*member);
            }
        }
        if new.is_empty() {
            return Ok(());
        }
        let chat = self.chat_mut(id);
        chat.members.extend(&new);
        if !is_in && chat.managers.is_empty() {
            chat.managers.push(by);
        }
        let line = if is_in {
            ChatLine::Added {
                members: new.clone(),
            }
        } else {
            ChatLine::Joined
        };
        let position = self.tell(by, id, line);
        for member in new {
            self.seen.insert((id, member), position);
            self.note_seen(member, id);
        }
        self.note_chat(id);
        Ok(())
    }

    fn remove(&mut self, by: MemberId, id: ConversationId, member: MemberId) -> Outcomes {
        let chat = self.can_write(by, id)?;
        if !chat.members.contains(&member) {
            return Err(Unavailable);
        }
        if member == by {
            if chat.is_private && chat.members.len() == 1 {
                return Err(Unavailable);
            }
            let has_other = chat.managers.iter().any(|other| *other != by);
            let heir = chat.members.iter().copied().find(|other| *other != by);
            if let Some(heir) = heir.filter(|_| !has_other) {
                self.chat_mut(id).managers.push(heir);
                let member = heir;
                self.tell(
                    by,
                    id,
                    ChatLine::Manager {
                        member,
                        is_manager: true,
                    },
                );
            }
            self.tell(by, id, ChatLine::Left);
        } else {
            if !chat.managers.contains(&by) {
                return Err(Unavailable);
            }
            self.tell(by, id, ChatLine::Removed { member });
        }
        let chat = self.chat_mut(id);
        chat.members.retain(|other| *other != member);
        chat.managers.retain(|other| *other != member);
        self.seen.remove(&(id, member));
        self.note_seen(member, id);
        self.note_chat(id);
        Ok(())
    }
}

pub(super) fn text(typed: &str, most: usize) -> Outcomes<String> {
    let clean = limits::clean_text(typed);
    let is_fitting = !clean.is_empty() && limits::fits(clean, most);
    is_fitting.then(|| clean.to_owned()).ok_or(Invalid)
}

fn set(task: &mut Task, field: TaskField) {
    match field {
        TaskField::Title { value } => task.title = value,
        TaskField::Description { value } => task.description = value,
        TaskField::Stage { value } => task.stage = value,
        TaskField::Priority { value } => task.priority = value,
        TaskField::Owner { value } => task.owner = value,
        TaskField::Dates { value } => task.dates = value,
        TaskField::Whole { .. }
        | TaskField::Value { .. }
        | TaskField::Repeat { .. }
        | TaskField::Unknown => {}
    }
}
