//! What this person deleted, to show it again at once if they take that back.
//! The server puts back what it has, not what is in here.

use std::collections::HashMap;

use inupm_protocol as wire;
use serde::{Deserialize, Serialize};
use wire::{File, FileId, MessageId, ProjectId, Record, RecordKey, Scope, TaskId};

/// A notice offers to take back only the last deletions.
const MOST: usize = 300;

/// Something that was deleted out of a record, with the place it had.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "gone", rename_all = "snake_case")]
pub(super) enum Gone {
    Stage {
        project: ProjectId,
        stage: wire::Stage,
        after: Option<wire::StageId>,
        into: wire::StageId,
        /// Those that had it.
        tasks: Vec<TaskId>,
    },
    Field {
        project: ProjectId,
        field: wire::Field,
        after: Option<wire::FieldId>,
        values: Vec<(TaskId, wire::FieldValue)>,
    },
    Option {
        project: ProjectId,
        field: wire::FieldId,
        option: wire::FieldOption,
    },
    Step {
        project: ProjectId,
        task: TaskId,
        step: wire::Step,
        after: Option<wire::StepId>,
    },
    /// Off a task, or out of a comment on it.
    TaskFile {
        project: ProjectId,
        task: TaskId,
        file: wire::TaskFile,
        comment: Option<wire::CommentId>,
    },
    /// What people had said about a goal, and nobody had taken back.
    CheckIns {
        goal: wire::GoalId,
        check_ins: Vec<wire::CheckIn>,
    },
}

impl Gone {
    /// All IDs of content are of one kind on a server.
    pub fn id(&self) -> u64 {
        match self {
            Self::Stage { stage, .. } => stage.id.get(),
            Self::Field { field, .. } => field.id.get(),
            Self::Option { option, .. } => option.id.get(),
            Self::Step { step, .. } => step.id.get(),
            Self::TaskFile { file, .. } => file.file.id.get(),
            Self::CheckIns { goal, .. } => goal.get(),
        }
    }

    fn scope(&self) -> Scope {
        match self {
            Self::Stage { project, .. }
            | Self::Field { project, .. }
            | Self::Option { project, .. }
            | Self::Step { project, .. }
            | Self::TaskFile { project, .. } => Scope::Project { id: *project },
            Self::CheckIns { .. } => Scope::Goals,
        }
    }

    /// Several tasks can have the same file.
    fn is_same_thing(&self, other: &Self) -> bool {
        let is_same_task = match (self, other) {
            (Self::TaskFile { task, .. }, Self::TaskFile { task: other, .. }) => task == other,
            _ => true,
        };
        self.id() == other.id() && is_same_task
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Bin {
    /// The oldest first. The content goes when its scope goes out of sight, but
    /// that it was deleted here is still worth knowing: whatever returns with
    /// the same ID is no new thing.
    items: Vec<(RecordKey, Option<Record>)>,
    /// What this person sent along or took away in this run. The words of a
    /// command name only the ID.
    files: HashMap<FileId, File>,
    /// The oldest first.
    pub parts: Vec<Gone>,
}

impl Bin {
    pub fn put(&mut self, record: Record) {
        let key = record.key();
        self.items.retain(|(other, _)| *other != key);
        self.items.push((key, Some(record)));
        let extra = self.items.len().saturating_sub(MOST);
        self.items.drain(..extra);
    }

    pub fn holds(&self, key: RecordKey) -> bool {
        self.items.iter().any(|(other, _)| *other == key)
    }

    pub fn forget(&mut self, key: RecordKey) {
        self.items.retain(|(other, _)| *other != key);
    }

    pub fn get(&self, key: RecordKey) -> Option<&Record> {
        let (_, record) = self.items.iter().find(|(other, _)| *other == key)?;
        record.as_ref()
    }

    pub fn put_part(&mut self, part: Gone) {
        self.parts.retain(|other| !other.is_same_thing(&part));
        self.parts.push(part);
        let extra = self.parts.len().saturating_sub(MOST);
        self.parts.drain(..extra);
    }

    pub fn part(&self, id: u64) -> Option<&Gone> {
        self.parts.iter().find(|it| it.id() == id)
    }

    pub fn task_file(&self, of: TaskId, id: FileId) -> Option<&Gone> {
        self.parts.iter().find(|it| {
            matches!(it, Gone::TaskFile { task, file, .. } if *task == of && file.file.id == id)
        })
    }

    /// The server never got it.
    pub fn forget_file(&mut self, id: FileId) {
        self.files.remove(&id);
        self.parts.retain(|it| it.id() != id.get());
    }

    pub fn put_file(&mut self, file: File) {
        self.files.insert(file.id, file);
    }

    pub fn file(&self, id: FileId) -> Option<&File> {
        self.files.get(&id)
    }

    pub fn message(&self, id: MessageId) -> Option<&wire::Message> {
        match self.get(RecordKey::Message { id })? {
            Record::Message(message) => Some(message),
            _ => None,
        }
    }

    pub fn task(&self, id: TaskId) -> Option<&wire::Task> {
        match self.get(RecordKey::Task { id })? {
            Record::Task(task) => Some(task),
            _ => None,
        }
    }

    pub fn comment(&self, id: wire::CommentId) -> Option<&wire::Comment> {
        match self.get(RecordKey::Comment { id })? {
            Record::Comment(comment) => Some(comment),
            _ => None,
        }
    }

    pub fn template(&self, id: wire::TemplateId) -> Option<&wire::Template> {
        match self.get(RecordKey::Template { id })? {
            Record::Template(template) => Some(template),
            _ => None,
        }
    }

    pub fn doc(&self, id: wire::DocId) -> Option<&wire::Doc> {
        match self.get(RecordKey::Doc { id })? {
            Record::Doc(doc) => Some(doc),
            _ => None,
        }
    }

    pub fn doc_comment(&self, id: wire::DocCommentId) -> Option<&wire::DocComment> {
        match self.get(RecordKey::DocComment { id })? {
            Record::DocComment(comment) => Some(comment),
            _ => None,
        }
    }

    pub fn goal(&self, id: wire::GoalId) -> Option<&wire::Goal> {
        match self.get(RecordKey::Goal { id })? {
            Record::Goal(goal) => Some(goal),
            _ => None,
        }
    }

    pub fn rule(&self, id: wire::RuleId) -> Option<&wire::Rule> {
        match self.get(RecordKey::Rule { id })? {
            Record::Rule(rule) => Some(rule),
            _ => None,
        }
    }

    pub fn check_in(&self, id: wire::CheckInId) -> Option<&wire::CheckIn> {
        match self.get(RecordKey::CheckIn { id })? {
            Record::CheckIn(news) => Some(news),
            _ => None,
        }
    }

    /// Meetings that were cancelled here. Their lines may be too far up to be
    /// held.
    pub fn meetings(&self) -> impl Iterator<Item = &wire::Meeting> {
        self.items.iter().filter_map(|(_, record)| match record {
            Some(Record::Meeting(meeting)) => Some(meeting),
            _ => None,
        })
    }

    /// Forgets the content of everything that is no longer in sight, and where
    /// something came from that was passed on or is about.
    pub fn keep_only(&mut self, is_in_sight: impl Fn(Scope) -> bool) {
        self.parts.retain(|it| is_in_sight(it.scope()));
        for (_, record) in &mut self.items {
            record.take_if(|record| !is_in_sight(record.scope()));
            let is_hidden = |id: ProjectId| !is_in_sight(Scope::Project { id });
            match record {
                Some(Record::Message(message)) => {
                    message.task.take_if(|it| is_hidden(it.project));
                    message.doc.take_if(|it| !is_in_sight(it.home.scope()));
                    if let Some(quote) = &mut message.quote {
                        quote.source.take_if(|it| {
                            let id = it.conversation;
                            !is_in_sight(Scope::Conversation { id })
                        });
                    }
                }
                Some(Record::Task(task)) => {
                    let details = &mut task.details;
                    details.former.retain(|it| !is_hidden(it.project));
                    details.relations.retain(|it| !is_hidden(it.project));
                }
                _ => {}
            }
        }
    }

    /// Forgets the words of tasks that are out of sight, and of what was said
    /// about them. That something was deleted here stays known, as above.
    pub fn forget_tasks(&mut self, lost: &[TaskId]) {
        if lost.is_empty() {
            return;
        }
        for (_, record) in &mut self.items {
            record.take_if(|record| match record {
                Record::Task(task) => lost.contains(&task.id),
                Record::Comment(comment) => lost.contains(&comment.task),
                _ => false,
            });
            if let Some(Record::Message(message)) = record {
                message.task.take_if(|it| lost.contains(&it.task));
            }
        }
        for part in &mut self.parts {
            match part {
                Gone::Step { task, step, .. } if lost.contains(task) => step.text.clear(),
                Gone::TaskFile { task, file, .. } if lost.contains(task) => {
                    self.files.remove(&file.file.id);
                    file.file.name.clear();
                }
                Gone::Field { values, .. } => values.retain(|(task, _)| !lost.contains(task)),
                _ => {}
            }
        }
    }

    pub fn keys(&self) -> Vec<RecordKey> {
        self.items.iter().map(|(key, _)| *key).collect()
    }

    pub fn records(&self) -> Vec<Record> {
        let records = self.items.iter();
        records.filter_map(|(_, record)| record.clone()).collect()
    }

    pub fn from_parts(keys: Vec<RecordKey>, records: Vec<Record>, parts: Vec<Gone>) -> Self {
        let mut items: Vec<_> = keys.into_iter().map(|key| (key, None)).collect();
        for record in records {
            let key = record.key();
            if let Some(item) = items.iter_mut().find(|(other, _)| *other == key) {
                item.1 = Some(record);
            }
        }
        Self {
            items,
            files: HashMap::new(),
            parts,
        }
    }
}
