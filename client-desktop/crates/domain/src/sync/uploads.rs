//! Files that a change needs, on their way to the server. An entry of the queue
//! goes out only once the server has all of its files. See
//! `backend/docs/ARCHITECTURE.md`, section 24.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

use inupm_protocol as wire;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use wire::{
    Command, FileId, ProfileField, RefusalReason,
    files::{FilePurpose, FileState, NewFile, part_size},
};

use super::{
    Replica, Step, convert,
    drafts::words_below,
    queue::{self, Entry, Progress, Refused, Unsent, UnsentPlace},
};
use crate::{
    Attachment, DraftPlace, FileSource, MessageId, Picture, Workspace,
    saving::{is_kept_name, kept_name},
    uploads::{Offered, UploadChoice, UploadProblem, Uploading},
};

/// All pictures of people and emoji together that stay in memory.
const MOST_PICTURE_BYTES: usize = 128 * 1024 * 1024;

/// One file, until the server took what it belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upload {
    pub id: FileId,
    pub name: String,
    pub size: u64,
    pub purpose: FilePurpose,
    #[serde(with = "place")]
    pub source: FileSource,
    /// When the file was changed last, in milliseconds. Unknown before somebody
    /// looked at it, and nothing of it is sent before that is on the disk.
    #[serde(default)]
    pub stamp: Option<u64>,
    /// Whether it may have any size when somebody looks at it.
    #[serde(default)]
    pub is_as_it_is: bool,
    #[serde(default)]
    pub is_whole: bool,
    #[serde(default)]
    pub problem: Option<UploadProblem>,
    /// How many bytes the server has, as far as this run knows.
    #[serde(skip)]
    pub sent: u64,
}

pub(crate) fn files_with(message: &wire::Message) -> impl Iterator<Item = FileId> {
    let quoted = message.quote.iter().flat_map(|quote| &quote.files);
    message.files.iter().chain(quoted).map(|it| it.id)
}

impl From<Offered> for Upload {
    fn from(of: Offered) -> Self {
        Self {
            id: of.id,
            name: of.name.to_string(),
            size: of.size,
            purpose: of.purpose,
            source: of.source,
            stamp: None,
            is_as_it_is: false,
            is_whole: false,
            problem: None,
            sent: 0,
        }
    }
}

impl Upload {
    pub(super) fn of(file: &Attachment, purpose: FilePurpose) -> Option<Self> {
        if matches!(file.source, FileSource::Server { .. }) {
            return None;
        }
        Some(Self::from(Offered {
            id: file.id.on_wire()?,
            name: file.name.clone(),
            size: file.size,
            purpose,
            source: file.source.clone(),
        }))
    }

    /// What the server hears about it first.
    pub fn announced(&self) -> NewFile {
        NewFile {
            id: self.id,
            name: self.name.clone(),
            size: self.size,
            purpose: self.purpose,
        }
    }

    /// What it will be on the server.
    pub(super) fn record(&self) -> wire::File {
        wire::File {
            id: self.id,
            name: self.name.clone(),
            size: self.size,
            picture: None,
        }
    }

    fn picture(&self) -> Option<Picture> {
        match (&self.source, self.purpose) {
            (FileSource::Bytes(bytes), FilePurpose::Photo | FilePurpose::Emoji) => {
                Picture::read(bytes.clone()).ok()
            }
            _ => None,
        }
    }

    fn begin_anew(&mut self) {
        (self.is_whole, self.problem, self.sent) = (false, None, 0);
    }

    fn to_new_file(&self) -> crate::NewFile {
        crate::NewFile {
            name: self.name.as_str().into(),
            size: self.size,
            source: self.source.clone(),
        }
    }
}

/// What was pasted is in the folder with such files, and only its name is here.
mod place {
    use super::{
        Arc, Deserialize, Deserializer, FileSource, Path, Serialize, Serializer, kept_name,
    };

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Place {
        Path(String),
        Kept(String),
    }

    pub fn serialize<S: Serializer>(source: &FileSource, to: S) -> Result<S::Ok, S::Error> {
        let place = match source {
            FileSource::Path(path) => Place::Path(path.to_string_lossy().into_owned()),
            FileSource::Bytes(bytes) => Place::Kept(kept_name("", bytes).to_string()),
            // Nothing that is there already is sent there.
            FileSource::Server { .. } => Place::Path(String::new()),
        };
        place.serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<FileSource, D::Error> {
        let path = match Place::deserialize(from)? {
            Place::Path(path) | Place::Kept(path) => path,
        };
        Ok(FileSource::Path(Arc::from(Path::new(&path))))
    }
}

/// By then the first ones are so old that nothing keeps them anyway.
const MOST_PASTED: usize = 4096;

/// The files that a command names.
pub(super) fn files_of(command: &Command) -> Vec<FileId> {
    match command {
        Command::SendMessage(message) => message.files.clone(),
        Command::Schedule(new) => new.message.files.clone(),
        Command::AddEmoji { file, .. }
        | Command::ChangeProfile {
            to: ProfileField::Photo { file: Some(file) },
        } => vec![*file],
        Command::AddComment(comment) => comment.files.clone(),
        Command::AskApproval(new) => new.files.clone(),
        Command::AddTaskFiles { files, .. } => files.clone(),
        Command::CreateTask(task) => task.details.files.clone(),
        Command::CreateTasks { tasks } => {
            let files = tasks.iter().flat_map(|it| &it.details.files);
            files.copied().collect()
        }
        _ => Vec::new(),
    }
}

/// Every command with files goes alone, so that it holds up nothing else.
pub(super) fn apart(
    commands: Vec<Command>,
    offered: &HashMap<FileId, Upload>,
) -> Vec<(Vec<Command>, Vec<Upload>)> {
    let mut all: Vec<(Vec<Command>, Vec<Upload>)> = Vec::new();
    for command in commands {
        let files = files_of(&command);
        let files: Vec<_> = files.iter().filter_map(|id| offered.get(id)).collect();
        let files: Vec<_> = files.into_iter().cloned().collect();
        match all.last_mut() {
            // The words of a message leave their place together with it.
            Some((row, _)) if queue::is_draft(&command) => row.push(command),
            Some((row, uploads)) if uploads.is_empty() && files.is_empty() => row.push(command),
            _ => all.push((vec![command], files)),
        }
    }
    all
}

pub(super) fn message_of(entry: &Entry) -> Option<&wire::NewMessage> {
    entry.batch.commands.iter().find_map(|command| {
        let Command::SendMessage(message) = command else {
            return None;
        };
        Some(message)
    })
}

impl Replica {
    // What to send

    fn uploads_mut(&mut self, id: FileId) -> Option<&mut Upload> {
        let mut files = self.queue.iter_mut().flat_map(|it| &mut it.files);
        files.find(|it| it.id == id)
    }

    /// The files that wait, in order. Those of a message with a problem do not
    /// go on before somebody decided about it.
    fn waiting_files(&self) -> impl Iterator<Item = (&Entry, &Upload)> {
        let entries = self.queue.iter().filter(|it| {
            it.progress == Progress::Waiting && it.files.iter().all(|it| it.problem.is_none())
        });
        entries.flat_map(|entry| entry.files.iter().map(move |file| (entry, file)))
    }

    /// Files that nobody looked at yet. What came of it goes to
    /// [`Self::note_stamp`].
    pub fn unseen_files(&self) -> Vec<Upload> {
        let files = self
            .waiting_files()
            .filter(|(_, file)| file.stamp.is_none());
        files.map(|(_, file)| file.clone()).collect()
    }

    /// Files whose parts can go now, because everything about them is on the
    /// disk.
    pub fn uploads(&self) -> Vec<Upload> {
        if self.needs_snapshot() {
            return Vec::new();
        }
        let files = self.waiting_files().filter(|(entry, file)| {
            entry.since <= self.saved && file.stamp.is_some() && !file.is_whole
        });
        files.map(|(_, file)| file.clone()).collect()
    }

    /// The files of a batch.
    pub fn files_of(&self, id: wire::CommandId) -> Vec<Upload> {
        let entry = self.queue.iter().find(|it| it.batch.id == id);
        entry.map_or_default(|it| it.files.clone())
    }

    pub fn has_upload(&self, id: FileId) -> bool {
        let mut files = self.queue.iter().flat_map(|it| &it.files);
        files.any(|it| it.id == id)
    }

    /// Uploads that nobody needs any more, once.
    pub fn take_dropped(&mut self) -> Vec<FileId> {
        std::mem::take(&mut self.dropped)
    }

    // What came of it

    /// Somebody looked at a file: when it was changed, and how large it is.
    pub fn note_stamp(&mut self, root: &mut Workspace, id: FileId, stamp: u64, size: u64) -> Step {
        let Some(upload) = self
            .uploads_mut(id)
            .filter(|it| it.stamp.is_none() && it.problem.is_none())
        else {
            return Step::default();
        };
        if upload.size != size && !upload.is_as_it_is {
            return self.note_problem(root, id, UploadProblem::Changed);
        }
        (upload.stamp, upload.size, upload.is_as_it_is) = (Some(stamp), size, false);
        self.step(root, |this| {
            this.revision += 1;
            let revision = this.revision;
            let has_it = |it: &&mut Entry| it.files.iter().any(|it| it.id == id);
            if let Some(entry) = this.queue.iter_mut().find(has_it) {
                entry.since = revision;
            }
            this.rebuild();
            Vec::new()
        })
    }

    /// The server said which parts it does not have.
    pub fn note_state(&mut self, root: &mut Workspace, state: &FileState) -> Step {
        let Some(upload) = self.uploads_mut(state.id) else {
            return Step::default();
        };
        let missing = state.missing.iter();
        let missing = missing.filter_map(|number| part_size(upload.size, *number));
        let sent = upload.size.saturating_sub(missing.sum());
        let is_whole = state.missing.is_empty();
        if (upload.sent, upload.is_whole) == (sent, is_whole) {
            return Step::default();
        }
        let is_other = upload.is_whole != is_whole;
        (upload.sent, upload.is_whole) = (sent, is_whole);
        self.revision += u64::from(is_other);
        self.step(root, |_| Vec::new())
    }

    /// More of a file left this computer. Only for the person who waits.
    pub fn note_sent(&mut self, root: &mut Workspace, id: FileId, sent: u64) -> bool {
        let Some(upload) = self.uploads_mut(id) else {
            return false;
        };
        upload.sent = sent.min(upload.size);
        let mut screen = self.screen(root);
        screen.as_mut().is_some_and(|it| self.show_uploads(it))
    }

    /// Nothing more of a file goes out by itself. A message waits for whoever
    /// sent it, and everything else is taken back at once.
    pub fn note_problem(
        &mut self,
        root: &mut Workspace,
        id: FileId,
        problem: UploadProblem,
    ) -> Step {
        self.step(root, |this| {
            let has_it = |it: &Entry| it.files.iter().any(|it| it.id == id);
            let Some(ix) = this.queue.iter().position(has_it) else {
                return Vec::new();
            };
            this.revision += 1;
            if message_of(&this.queue[ix]).is_none() {
                let reason = match problem {
                    UploadProblem::NoRoom => RefusalReason::Full,
                    _ => RefusalReason::Unavailable,
                };
                return vec![this.take_out(ix, reason)];
            }
            for file in this.queue[ix].files.iter_mut().filter(|it| it.id == id) {
                file.begin_anew();
                file.problem = Some(problem);
            }
            Vec::new()
        })
    }

    /// Takes an entry out with everything that makes no sense without it.
    pub(super) fn take_out(&mut self, ix: usize, reason: RefusalReason) -> Refused {
        let removed = queue::take_out(&mut self.queue, ix, self.revision);
        self.unsent.extend(self.words_of(&removed));
        self.keep_drafts(&removed, ix);
        for entry in &removed {
            self.dropped.extend(entry.files.iter().map(|it| it.id));
        }
        let needed = self.needed();
        self.base.drop_loose(&needed);
        // One that went out of sight while this person deleted it, or before
        // they wanted it back.
        let commands = removed.iter().flat_map(|it| &it.batch.commands);
        let lost = commands.filter_map(|it| match it {
            Command::DeleteTask { task } | Command::RestoreTask { task } => Some(*task),
            _ => None,
        });
        let lost = lost.filter(|id| !self.base.tasks.contains_key(id));
        let lost: Vec<_> = lost.collect();
        self.forget_tasks(&lost);
        self.forget_meetings(&removed);
        self.rebuild();
        Refused {
            reason,
            batches: removed.into_iter().map(|entry| entry.batch).collect(),
        }
    }

    /// Other words for a message that was sent already belong into the next one
    /// there.
    fn words_of(&self, removed: &[Entry]) -> Vec<Unsent> {
        let mut words: Vec<_> = removed.iter().flat_map(Entry::texts).collect();
        let commands = removed.iter().flat_map(|it| &it.batch.commands);
        words.extend(words_below(removed));
        words.extend(self.words_about_meetings(removed));
        words.extend(self.words_about_approvals(removed));
        words.extend(self.words_about_docs(removed));
        words.extend(self.words_about_goals(removed));
        words.extend(self.words_about_rules(removed));
        for command in commands {
            let Command::EditScheduled { message, .. } = command else {
                continue;
            };
            let place = self.place_of_waiting(*message);
            let edits = words.iter_mut();
            for edit in edits.filter(|it| it.place == UnsentPlace::Edit { message: *message }) {
                edit.place = place.unwrap_or(edit.place);
            }
        }
        words
    }

    /// Where a message goes that waits, or was sent from there.
    fn place_of_waiting(&self, id: wire::MessageId) -> Option<UnsentPlace> {
        let waiting = self.base.personal.place_of(id);
        let sent = || {
            let sent = self.base.message(id)?;
            Some((sent.conversation, sent.reply.map(|it| it.thread)))
        };
        let shown = || self.view.personal.place_of(id);
        let (conversation, thread) = waiting.or_else(sent).or_else(shown)?;
        Some(match thread {
            Some(thread) => UnsentPlace::Reply {
                conversation,
                thread,
            },
            None => UnsentPlace::Message { conversation },
        })
    }

    // What the person decides

    pub(super) fn follow_choices(&mut self, screen: &mut Workspace) -> bool {
        let choices = std::mem::take(&mut screen.uploads.choices);
        let mut is_changed = false;
        for (message, choice) in choices {
            let ix = self.queue.iter().position(|entry| {
                let sent = message_of(entry).map(|it| MessageId::from(it.id));
                let is_free =
                    entry.progress == Progress::Waiting && Some(entry.batch.id) != self.leaving;
                sent == Some(message) && is_free && !entry.files.is_empty()
            });
            if let Some(ix) = ix {
                self.revision += 1;
                self.follow_choice(screen, ix, choice);
                is_changed = true;
            }
        }
        is_changed
    }

    fn follow_choice(&mut self, screen: &mut Workspace, ix: usize, choice: UploadChoice) {
        let revision = self.revision;
        let entry = &mut self.queue[ix];
        match choice {
            UploadChoice::Again => {
                entry.files.iter_mut().for_each(Upload::begin_anew);
                entry.since = revision;
            }
            UploadChoice::AsItIs => {
                entry.since = revision;
                let changed = entry
                    .files
                    .iter_mut()
                    .filter(|it| it.problem == Some(UploadProblem::Changed));
                for file in changed {
                    let new = screen.mint_id().and_then(FileId::new);
                    let Some(new) = new else {
                        continue;
                    };
                    // The server may have a part of what it was before.
                    self.dropped.push(file.id);
                    for command in &mut entry.batch.commands {
                        if let Command::SendMessage(message) = command {
                            let named = message.files.iter_mut();
                            named.filter(|it| **it == file.id).for_each(|it| *it = new);
                        }
                    }
                    file.id = new;
                    file.begin_anew();
                    (file.stamp, file.is_as_it_is) = (None, true);
                }
                if let Some(link) = &screen.link {
                    self.mint = link.mint;
                }
            }
            UploadChoice::Without => {
                entry.since = revision;
                let (gone, left) = std::mem::take(&mut entry.files)
                    .into_iter()
                    .partition::<Vec<_>, _>(|it| it.problem.is_some());
                entry.files = left;
                self.dropped.extend(gone.iter().map(|it| it.id));
                let mut is_empty = false;
                for command in &mut entry.batch.commands {
                    if let Command::SendMessage(message) = command {
                        message
                            .files
                            .retain(|id| gone.iter().all(|it| it.id != *id));
                        is_empty = message.files.is_empty()
                            && message.body.is_empty()
                            && message.forwards.is_none();
                    }
                }
                if is_empty {
                    self.cancel(screen, ix, false);
                }
            }
            UploadChoice::Cancel => self.cancel(screen, ix, false),
            UploadChoice::ToDraft => self.cancel(screen, ix, true),
        }
    }

    /// A message whose files are still on their way never left this computer, so
    /// deleting it leaves nothing to tell anybody. One that others in the queue
    /// need stays. Returns whether something was taken out.
    pub(super) fn withdraw(&mut self, commands: &mut Vec<Command>) -> bool {
        let gone = commands.iter().filter_map(|command| match command {
            Command::DeleteMessage { message } => Some(*message),
            _ => None,
        });
        let mut is_any = false;
        for id in gone.collect::<Vec<_>>() {
            let is_it = |entry: &Entry| message_of(entry).is_some_and(|it| it.id == id);
            let Some(ix) = self.queue.iter().position(is_it) else {
                continue;
            };
            let entry = &self.queue[ix];
            let is_on_its_way =
                entry.progress == Progress::Waiting && entry.files.iter().any(|it| !it.is_whole);
            let others = self.queue.iter().flat_map(|it| &it.batch.commands);
            // What only marks the message can go with it, but no words.
            let mut others = others.filter(|it| {
                matches!(
                    it,
                    Command::SendMessage(_) | Command::Schedule(_) | Command::AskApproval(_)
                )
            });
            if !is_on_its_way || others.any(|it| queue::messages_of(it).contains(&Some(id))) {
                continue;
            }
            let removed = queue::take_out(&mut self.queue, ix, self.revision);
            let files = removed.iter().flat_map(|it| &it.files);
            self.dropped.extend(files.map(|it| it.id));
            commands.retain(|it| !queue::messages_of(it).contains(&Some(id)));
            self.bin.forget(wire::RecordKey::Message { id });
            is_any = true;
        }
        is_any |= self.withdraw_from_tasks(commands);
        self.withdraw_approvals(commands) || is_any
    }

    /// The same for comments, and for files of tasks.
    fn withdraw_from_tasks(&mut self, commands: &mut Vec<Command>) -> bool {
        let count = commands.len();
        commands.retain(|command| match command {
            Command::DeleteComment { comment } => !self.withdraw_comment(*comment),
            Command::RemoveTaskFile { task, file } => !self.withdraw_file(*task, *file),
            _ => true,
        });
        commands.len() < count
    }

    pub(super) fn is_on_its_way(&self, entry: &Entry) -> bool {
        let is_free = entry.progress == Progress::Waiting && Some(entry.batch.id) != self.leaving;
        is_free && entry.files.iter().any(|it| !it.is_whole)
    }

    fn withdraw_comment(&mut self, id: wire::CommentId) -> bool {
        let is_it = |command: &Command| matches!(command, Command::AddComment(it) if it.id == id);
        let mut entries = self.queue.iter();
        let ix = entries.position(|it| it.batch.commands.iter().any(is_it));
        let ix = ix.filter(|ix| self.is_on_its_way(&self.queue[*ix]));
        let Some(ix) = ix else {
            return false;
        };
        // An answer to it goes on without saying what it answers.
        for entry in queue::take_out(&mut self.queue, ix, self.revision) {
            for file in entry.files {
                self.bin.forget_file(file.id);
                self.dropped.push(file.id);
            }
        }
        self.bin.forget(wire::RecordKey::Comment { id });
        true
    }

    fn withdraw_file(&mut self, task: wire::TaskId, id: FileId) -> bool {
        let names_it = |command: &Command| files_of(command).contains(&id);
        let mut entries = self.queue.iter().enumerate();
        let mut naming = entries
            .by_ref()
            .filter(|(_, it)| it.batch.commands.iter().any(names_it))
            .map(|(ix, _)| ix);
        // A copy of the task may have it too.
        let (Some(ix), None) = (naming.next(), naming.next()) else {
            return false;
        };
        let entry = &self.queue[ix];
        let is_it =
            |it: &Command| matches!(it, Command::AddTaskFiles { task: of, .. } if *of == task);
        if !self.is_on_its_way(entry) || !entry.batch.commands.iter().all(is_it) {
            return false;
        }
        let entry = &mut self.queue[ix];
        entry.since = self.revision;
        entry.files.retain(|it| it.id != id);
        for command in &mut entry.batch.commands {
            if let Command::AddTaskFiles { files, .. } = command {
                files.retain(|it| *it != id);
            }
        }
        if entry.files.is_empty() {
            self.queue.remove(ix);
        }
        self.bin.forget_file(id);
        self.dropped.push(id);
        true
    }

    /// Takes a message back before it left. Words that depended on it stay with
    /// the person, like those that a server refuses.
    fn cancel(&mut self, screen: &mut Workspace, ix: usize, to_draft: bool) {
        let mut removed = queue::take_out(&mut self.queue, ix, self.revision).into_iter();
        let first = removed.next();
        for entry in removed {
            self.unsent.extend(entry.texts());
            self.dropped.extend(entry.files.iter().map(|it| it.id));
        }
        let Some(first) = first else {
            return;
        };
        self.dropped.extend(first.files.iter().map(|it| it.id));
        for words in first.texts().into_iter().filter(|_| to_draft) {
            if !screen.go_on_with(&words) {
                self.unsent.push(words);
            }
        }
    }

    // The screen

    /// Where the files are that did not arrive yet, also those of words that
    /// were not taken.
    pub(super) fn sources(&self) -> convert::Sources {
        let files = self.queue.iter().flat_map(|it| &it.files);
        files.map(|it| (it.id, it.source.clone())).collect()
    }

    pub(super) fn note_pasted(&mut self, uploads: &[Upload]) {
        let sums = uploads.iter().filter_map(|it| match &it.source {
            FileSource::Bytes(bytes) => Some(crate::saving::sum(bytes)),
            // One of ours, from an earlier start.
            FileSource::Path(path) => crate::saving::sum_in(path),
            FileSource::Server { .. } => None,
        });
        for sum in sums {
            if !self.pasted.contains(&sum) {
                self.pasted.push(sum);
            }
        }
        let extra = self.pasted.len().saturating_sub(MOST_PASTED);
        self.pasted.drain(..extra);
    }

    /// Notes the files of new entries.
    pub(super) fn keep_pictures(&mut self, uploads: &[Upload]) {
        let new: Vec<_> = uploads
            .iter()
            .filter_map(|it| Some((it.id, it.picture()?)))
            .collect();
        if !new.is_empty() {
            Arc::make_mut(&mut self.pictures).extend(new);
        }
    }

    pub(super) fn show_uploads(&self, screen: &mut Workspace) -> bool {
        let entries = self.queue.iter().filter(|it| {
            it.progress == Progress::Waiting && !it.is_ready() && !it.files.is_empty()
        });
        let shown = entries.filter_map(|entry| {
            let problem = entry
                .files
                .iter()
                .find_map(|it| Some((it.name.as_str().into(), it.problem?)));
            Some(Uploading {
                message: message_of(entry)?.id.into(),
                sent: entry.files.iter().map(|it| it.sent).sum(),
                size: entry.files.iter().map(|it| it.size).sum(),
                problem,
            })
        });
        let shown: Vec<_> = shown.collect();
        let is_other = screen.uploads.shown != shown;
        screen.uploads.shown = shown;
        is_other
    }

    // Pictures of people and emoji

    /// Pictures that the screen shows and that are not here, with their place
    /// on this computer if they did not leave it yet.
    pub fn missing_pictures(&self) -> Vec<(FileId, Option<Arc<Path>>)> {
        let bytes: usize = self.pictures.values().map(|it| it.bytes.len()).sum();
        if bytes > MOST_PICTURE_BYTES {
            return Vec::new();
        }
        let files = self.queue.iter().flat_map(|it| &it.files);
        let here: HashMap<_, _> = files
            .filter_map(|it| match &it.source {
                FileSource::Path(path) => Some((it.id, path.clone())),
                _ => None,
            })
            .collect();
        let wanted = self
            .pictures_of_view()
            .filter(|id| !self.pictures.contains_key(id));
        let mut seen = HashSet::new();
        let wanted = wanted.filter(|id| seen.insert(*id));
        wanted.map(|id| (id, here.get(&id).cloned())).collect()
    }

    fn pictures_of_view(&self) -> impl Iterator<Item = FileId> {
        let photos = self.view.members.iter().filter_map(|it| it.profile.photo);
        photos.chain(self.view.emoji.iter().map(|it| it.file))
    }

    pub fn take_picture(&mut self, root: &mut Workspace, id: FileId, picture: Picture) -> Step {
        Arc::make_mut(&mut self.pictures).insert(id, picture);
        self.step(root, |this| {
            let wanted: HashSet<_> = this.pictures_of_view().collect();
            if this.pictures.keys().any(|id| !wanted.contains(id)) {
                Arc::make_mut(&mut this.pictures).retain(|id, _| wanted.contains(id));
            }
            Vec::new()
        })
    }

    /// Whether something in `news` names fewer files than what was here in this
    /// run, held by the copy or found on the server.
    pub fn loses_files(&self, root: &Workspace, news: &wire::Delivery) -> bool {
        let found = [root].into_iter().chain(&root.parked);
        let found = found.filter(|it| self.is_shown_by(it)).map(|it| &it.finds);
        let found: Vec<_> = found.collect();
        news.records.iter().any(|record| match record {
            wire::Record::Message(new) => {
                let kept: Vec<_> = files_with(new).collect();
                let found = found.iter().flat_map(|it| it.files_of(new.id.into()));
                let known = self.base.files_of(new.id).chain(found);
                known.into_iter().any(|id| !kept.contains(&id))
            }
            wire::Record::Member(new) => {
                let mut all = self.view.members.iter();
                let old = all.find(|it| it.id == new.id);
                let photo = old.and_then(|it| it.profile.photo);
                photo.is_some() && photo != new.profile.photo
            }
            wire::Record::Task(new) => {
                let known = self.base.tasks.get(&new.id);
                let mut known = known.into_iter().flat_map(|it| &it.details.files);
                let is_kept = |id| new.details.files.iter().any(|it| it.file.id == id);
                known.any(|it| !is_kept(it.file.id))
            }
            wire::Record::Comment(new) => {
                let known = self.base.comments.find(new.id);
                let known = known.into_iter().flat_map(|it| &it.files).map(|it| it.id);
                let found = found
                    .iter()
                    .flat_map(|it| it.files_of_comment(new.id.into()));
                let mut known = known.chain(found);
                known.any(|id| new.files.iter().all(|kept| kept.id != id))
            }
            _ => false,
        })
    }

    /// Every file that something here names. The others are nobody's business
    /// on this computer any more.
    pub fn named_files(&self) -> HashSet<FileId> {
        let mut named: HashSet<_> = self.pictures_of_view().collect();
        let files = self.queue.iter().flat_map(|it| &it.files);
        named.extend(files.map(|it| it.id));
        for message in self
            .base
            .chats
            .values()
            .flat_map(|chat| chat.messages.values())
        {
            named.extend(files_with(message));
        }
        let tasks = self.base.tasks.values().flat_map(|it| &it.details.files);
        named.extend(tasks.map(|it| it.file.id));
        named.extend(self.base.comments.files());
        let asked = self.base.personal.approvals.values();
        named.extend(asked.flat_map(|it| &it.files).map(|it| it.id));
        let waiting = self.base.personal.scheduled.values();
        named.extend(waiting.flat_map(|it| &it.files).map(|it| it.id));
        named
    }

    // The disk

    fn all_files(&self) -> impl Iterator<Item = &Upload> {
        let queue = self.queue.iter().flat_map(|it| &it.files);
        queue.chain(self.unsent.iter().flat_map(|it| &it.files))
    }

    /// What was pasted, with its name in the folder for such files. It has to be
    /// there before the file of this copy.
    pub fn pasted(&self) -> Vec<(Arc<str>, Arc<[u8]>)> {
        let bytes = self.all_files().filter_map(|it| match &it.source {
            FileSource::Bytes(bytes) => Some((kept_name("", bytes), bytes.clone())),
            _ => None,
        });
        bytes.collect()
    }

    /// Says where the folder with pasted files is, after [`Self::read`].
    pub fn find_pasted(&mut self, folder: &Path) {
        let queue = self.queue.iter_mut().flat_map(|it| &mut it.files);
        let unsent = self.unsent.iter_mut().flat_map(|it| &mut it.files);
        for file in queue.chain(unsent) {
            if let FileSource::Path(path) = &file.source
                && path.to_str().is_some_and(is_kept_name)
            {
                file.source = FileSource::Path(folder.join(path).into());
            }
        }
    }

    /// Puts words that the server did not take back where they were written.
    pub fn go_on_with(&mut self, root: &mut Workspace, words: &Unsent) -> bool {
        let Some(ix) = self.unsent.iter().position(|it| it == words) else {
            return false;
        };
        let is_back = self.screen(root).is_some_and(|it| it.go_on_with(words));
        if is_back {
            self.unsent.remove(ix);
            self.revision += 1;
            // The files have new IDs now.
            if let Some(link) = self.screen(root).and_then(|it| it.link.as_ref()) {
                self.mint = link.mint;
            }
        }
        is_back
    }
}

impl Workspace {
    /// Adds words and their files to what is being written in their place.
    /// False for words of another kind, and where nobody could see them.
    fn go_on_with(&mut self, words: &Unsent) -> bool {
        let place = match words.place {
            UnsentPlace::Message { conversation } => DraftPlace::Chat(conversation.into()),
            UnsentPlace::Reply {
                conversation,
                thread,
            } => DraftPlace::Thread(conversation.into(), thread.into()),
            UnsentPlace::Comment { task } => DraftPlace::Task(task.into()),
            UnsentPlace::TaskFiles { task } => {
                let files = words.files.iter().map(Upload::to_new_file).collect();
                return self.attach_to_task(task.into(), files);
            }
            _ => return false,
        };
        if !self.is_in_reach(place) {
            return false;
        }
        let known = self.draft(place).map(|it| it.text.to_string());
        let text = match known.filter(|it| !it.trim().is_empty()) {
            // The draft from before may be back already.
            Some(known) if words.text.is_empty() || known.trim() == words.text.trim() => known,
            Some(known) => format!("{known}\n{}", words.text),
            None => words.text.clone(),
        };
        let files = words.files.iter().map(Upload::to_new_file).collect();
        self.set_draft(place, &text);
        self.leave_draft(place);
        // As new files, because the server knows the old ones otherwise.
        self.attach(place, files);
        true
    }
}
