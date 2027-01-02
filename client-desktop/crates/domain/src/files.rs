//! Files that people send with a message or keep on a task. Without a server they
//! stay on this computer: a file is known by its path, or by its bytes if it
//! never had one. A server has the files that others sent.

use crate::codec::stored;
use std::{borrow::Cow, cmp::Reverse, collections::HashSet, path::Path, sync::Arc};

use crate::{
    ApprovalId, CommentId, ConversationId, DraftPlace, FileId, MemberId, Message, MessagePath,
    Moment, ProjectId, Query, Task, TaskId, Workspace,
};

/// What one file may weigh.
pub const LARGEST_FILE: u64 = 500 * 1024 * 1024;
/// How many files one message holds.
pub const MOST_FILES: usize = 10;

/// What a file is, as far as its name tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileKind {
    Picture,
    Document,
    Sheet,
    Slides,
    /// Sound or film.
    Media,
    Archive,
    Other,
}

impl FileKind {
    pub const ALL: [Self; 7] = [
        Self::Picture,
        Self::Document,
        Self::Sheet,
        Self::Slides,
        Self::Media,
        Self::Archive,
        Self::Other,
    ];

    pub fn of(name: &str) -> Self {
        let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
        match ending.to_lowercase().as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "tif" | "tiff" => {
                Self::Picture
            }
            "pdf" | "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "pages" => Self::Document,
            "xls" | "xlsx" | "ods" | "csv" | "tsv" | "numbers" => Self::Sheet,
            "ppt" | "pptx" | "odp" | "key" => Self::Slides,
            "mp3" | "m4a" | "wav" | "ogg" | "flac" | "mp4" | "mov" | "webm" | "mkv" | "avi" => {
                Self::Media
            }
            "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" => Self::Archive,
            _ => Self::Other,
        }
    }
}

/// Where the bytes of a file are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileSource {
    Path(Arc<Path>),
    /// For what was pasted, which has no place on the disk.
    Bytes(Arc<[u8]>),
    /// Only a server has it.
    Server {
        /// Width and height, if it is one that can be shown.
        picture: Option<(u32, u32)>,
    },
}

/// A file that was read but belongs nowhere yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFile {
    pub name: Arc<str>,
    pub size: u64,
    pub source: FileSource,
}

impl NewFile {
    pub fn from_bytes(name: impl Into<Arc<str>>, bytes: impl Into<Arc<[u8]>>) -> Self {
        let bytes = bytes.into();
        Self {
            name: name.into(),
            size: bytes.len() as u64,
            source: FileSource::Bytes(bytes),
        }
    }
}

/// Why a file cannot be sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileProblem {
    Missing,
    Unreadable,
    Folder,
    Empty,
    TooLarge,
    /// The message holds as many as it can.
    TooMany,
    /// It is on a server that does not answer now.
    Offline,
    /// It is on a server, and not there or not for this person any more.
    Gone,
}

impl FileProblem {
    /// Whether a file of this size can be sent.
    pub fn check_size(size: u64) -> Result<(), Self> {
        match size {
            0 => Err(Self::Empty),
            _ if size > LARGEST_FILE => Err(Self::TooLarge),
            _ => Ok(()),
        }
    }
}

/// A file that belongs to a message, a comment, a task, a request, or a draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub id: FileId,
    pub name: Arc<str>,
    pub size: u64,
    pub source: FileSource,
}

impl Attachment {
    pub fn kind(&self) -> FileKind {
        FileKind::of(&self.name)
    }
}

/// A file that stands on the task itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskFile {
    pub file: Attachment,
    pub by: MemberId,
    pub at: Moment,
}

/// What a file belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilePlace {
    Message(MessagePath),
    Comment(TaskId, CommentId),
    Task(TaskId),
    Approval(ApprovalId),
    /// Not sent yet.
    Draft(DraftPlace),
}

/// Which files a list shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileScope {
    Everywhere,
    Chat(ConversationId),
    Project(ProjectId),
    Task(TaskId),
}

/// A file with who sent it and when.
#[derive(Clone, Copy, Debug)]
pub struct FoundFile<'a> {
    pub file: &'a Attachment,
    pub place: FilePlace,
    pub by: MemberId,
    pub at: Moment,
}

/// Everything needed to put a file back.
#[derive(Clone, Debug)]
pub struct RemovedFile {
    place: FilePlace,
    file: TaskFile,
}

/// The names of files, for a place that shows only text.
pub(crate) fn names(files: &[Attachment]) -> String {
    let names = files.iter().map(|file| &*file.name);
    names.collect::<Vec<_>>().join("\n")
}

/// What a line says about a text with files.
pub(crate) fn words_or_names<'a>(words: &'a str, files: &[Attachment]) -> Cow<'a, str> {
    if words.trim().is_empty() {
        Cow::Owned(names(files))
    } else {
        Cow::Borrowed(words)
    }
}

fn insert(files: &mut Vec<Attachment>, file: &Attachment) -> bool {
    // New files get higher IDs, so this is the order they came in.
    let ix = files.partition_point(|other| other.id < file.id);
    if files.get(ix).is_some_and(|other| other.id == file.id) {
        return false;
    }
    files.insert(ix, file.clone());
    true
}

fn take(files: &mut Vec<Attachment>, id: FileId) -> Option<Attachment> {
    let ix = files.iter().position(|file| file.id == id)?;
    Some(files.remove(ix))
}

impl Message {
    /// Its own files and those of the message it passes on.
    pub fn all_files(&self) -> impl Iterator<Item = &Attachment> {
        let quoted = self.quote.iter().flat_map(|quote| &quote.files);
        self.files.iter().chain(quoted)
    }
}

impl Workspace {
    /// Gives files a number each, so that a message can hold them.
    pub fn name_files(&mut self, files: Vec<NewFile>) -> Vec<Attachment> {
        let named = files.into_iter().map(|file| Attachment {
            id: self.next_file_id(),
            name: self.file_name(file.name),
            size: file.size,
            source: file.source,
        });
        named.collect()
    }

    // Tasks

    /// Keeps files on a task.
    pub fn attach_to_task(&mut self, task: TaskId, files: Vec<NewFile>) -> bool {
        if files.is_empty() || self.task(task).is_none() || !self.can_change_task(task) {
            return false;
        }
        let (by, at) = (self.me, self.now());
        let files = self.name_files(files);
        let files = files.into_iter().map(|file| TaskFile { file, by, at });
        if let Some(task) = self.tasks.get_mut(task) {
            task.files.extend(files);
        }
        true
    }

    // Taking away

    /// Whether the current member may take a file away. A message or a comment
    /// must still say something without it.
    pub fn can_remove_file(&self, place: FilePlace, id: FileId) -> bool {
        match place {
            FilePlace::Message(path) => self.message_at(path).is_some_and(|message| {
                let has_more = !message.body.is_empty()
                    || message.quote.is_some()
                    || message.brings_card()
                    || message.files.len() > 1;
                self.is_mine(message)
                    && self.can_write(path.chat)
                    && has_more
                    && message.files.iter().any(|file| file.id == id)
            }),
            FilePlace::Comment(task, comment) => {
                let comment = self.task(task).and_then(|task| task.comment(comment));
                comment.is_some_and(|it| {
                    it.author == self.me
                        && self.can_comment_on(task)
                        && (!it.body.is_empty() || it.files.len() > 1)
                        && it.files.iter().any(|file| file.id == id)
                })
            }
            FilePlace::Task(task) => {
                self.can_change_task(task) && self.file_at(place, id).is_some()
            }
            // People agreed to the request as it was.
            FilePlace::Approval(_) => false,
            FilePlace::Draft(_) => self.file_at(place, id).is_some(),
        }
    }

    pub fn remove_file(&mut self, place: FilePlace, id: FileId) -> Option<RemovedFile> {
        if !self.can_remove_file(place, id) {
            return None;
        }
        let plain = |file: Attachment, data: &Self| TaskFile {
            file,
            by: data.me,
            at: data.now(),
        };
        let file = match place {
            FilePlace::Message(path) => {
                // A reply that is also in the conversation shows the same files.
                let twin = self.twin(path);
                if let Some(twin) = twin.and_then(|twin| self.message_mut(twin)) {
                    take(&mut twin.files, id);
                }
                let file = take(&mut self.message_mut(path)?.files, id)?;
                plain(file, self)
            }
            FilePlace::Comment(task, comment) => {
                let file = take(self.comment_files(task, comment)?, id)?;
                plain(file, self)
            }
            FilePlace::Draft(draft) => {
                let file = self.detach(draft, id)?;
                plain(file, self)
            }
            FilePlace::Task(task) => {
                let files = &mut self.tasks.get_mut(task)?.files;
                let ix = files.iter().position(|it| it.file.id == id)?;
                files.remove(ix)
            }
            FilePlace::Approval(_) => return None,
        };
        Some(RemovedFile { place, file })
    }

    /// Takes back [`Self::remove_file`], in any order.
    pub fn restore_file(&mut self, removed: &RemovedFile) -> bool {
        let TaskFile { file, .. } = &removed.file;
        match removed.place {
            FilePlace::Message(path) => {
                let twin = self.twin(path);
                if let Some(twin) = twin.and_then(|twin| self.message_mut(twin)) {
                    insert(&mut twin.files, file);
                }
                let message = self.message_mut(path).filter(|it| !it.is_deleted);
                message.is_some_and(|message| insert(&mut message.files, file))
            }
            FilePlace::Comment(task, comment) => self
                .comment_files(task, comment)
                .is_some_and(|files| insert(files, file)),
            FilePlace::Draft(draft) => self.put_in_draft(draft, vec![file.clone()]),
            FilePlace::Approval(_) => false,
            FilePlace::Task(task) => {
                let Some(task) = self.tasks.get_mut(task) else {
                    return false;
                };
                let ix = task.files.partition_point(|it| it.file.id < file.id);
                if task.files.get(ix).is_some_and(|it| it.file.id == file.id) {
                    return false;
                }
                task.files.insert(ix, removed.file.clone());
                true
            }
        }
    }

    fn comment_files(&mut self, task: TaskId, id: CommentId) -> Option<&mut Vec<Attachment>> {
        let comments = &mut self.tasks.get_mut(task)?.comments;
        let comment = comments.iter_mut().find(|comment| comment.id == id)?;
        Some(&mut comment.files)
    }

    // Finding

    /// Every file in one place, in the order it shows them.
    pub fn files_at(&self, place: FilePlace) -> Vec<&Attachment> {
        match place {
            FilePlace::Message(path) => {
                if !self.is_visible(path.chat) {
                    return Vec::new();
                }
                match self.message_at(path) {
                    Some(message) => message.all_files().collect(),
                    None => self.kept_files(place).iter().map(|it| it.file).collect(),
                }
            }
            FilePlace::Comment(task, comment) => {
                let comment = self.task(task).and_then(|task| task.comment(comment));
                match comment {
                    Some(comment) => comment.files.iter().collect(),
                    None => self.kept_files(place).iter().map(|it| it.file).collect(),
                }
            }
            FilePlace::Task(task) => {
                let files = self.task(task).map(|task| task.files.iter());
                files.map_or_default(|files| files.map(|it| &it.file).collect())
            }
            FilePlace::Approval(approval) => {
                let approval = self.approval(approval);
                approval.map_or_default(|approval| approval.files.iter().collect())
            }
            FilePlace::Draft(draft) => {
                let draft = self.draft(draft);
                draft.map_or_default(|draft| draft.files.iter().collect())
            }
        }
    }

    pub fn file_at(&self, place: FilePlace, id: FileId) -> Option<&Attachment> {
        self.files_at(place).into_iter().find(|file| file.id == id)
    }

    /// A file with who added it and when. A draft has neither yet.
    pub fn found_file(&self, place: FilePlace, id: FileId) -> Option<FoundFile<'_>> {
        let (by, at) = match place {
            FilePlace::Message(path) => {
                let Some(message) = self.message_at(path) else {
                    let mut kept = self.kept_files(place).into_iter();
                    return kept.find(|it| it.file.id == id && self.is_visible(path.chat));
                };
                (message.author, message.at)
            }
            FilePlace::Comment(task, comment) => {
                let Some(comment) = self.task(task)?.comment(comment) else {
                    let mut kept = self.kept_files(place).into_iter();
                    return kept.find(|it| it.file.id == id);
                };
                (comment.author, comment.at)
            }
            FilePlace::Task(task) => {
                let mut files = self.task(task)?.files.iter();
                let file = files.find(|it| it.file.id == id)?;
                (file.by, file.at)
            }
            FilePlace::Approval(approval) => {
                let approval = self.approval(approval)?;
                (approval.by, approval.at)
            }
            FilePlace::Draft(_) => return None,
        };
        let file = self.file_at(place, id)?;
        Some(FoundFile {
            file,
            place,
            by,
            at,
        })
    }

    /// The files that the current member may see, newest first.
    pub fn files(&self, scope: FileScope) -> Vec<FoundFile<'_>> {
        let mut found = Vec::new();
        match scope {
            FileScope::Everywhere => {
                for chat in self.visible_conversations() {
                    self.files_in(chat.id, false, &mut found);
                }
                self.tasks().for_each(|task| files_on(task, &mut found));
            }
            FileScope::Chat(chat) if self.is_visible(chat) => {
                self.files_in(chat, true, &mut found);
            }
            FileScope::Chat(_) => {}
            FileScope::Project(project) => {
                let tasks = self.tasks().filter(|task| task.project == project);
                tasks.for_each(|task| files_on(task, &mut found));
                for chat in self.channels_of(project) {
                    self.files_in(chat.id, false, &mut found);
                }
            }
            FileScope::Task(task) => {
                if let Some(task) = self.task(task) {
                    files_on(task, &mut found);
                }
            }
        }
        found.sort_by_key(|it| Reverse((it.at, it.file.id)));
        // Something passed on several times is still one file.
        let mut seen = HashSet::new();
        found.retain(|it| seen.insert(it.file.id));
        found
    }

    /// What was passed on belongs to the conversation too, but not a second
    /// time to everything there is.
    fn files_in<'a>(&'a self, id: ConversationId, quoted: bool, found: &mut Vec<FoundFile<'a>>) {
        let chat = self.conversation(id);
        for (message, parent) in chat.into_iter().flat_map(|chat| {
            chat.messages.iter().flat_map(|message| {
                let replies = message.replies.iter();
                let replies = replies.map(|reply| (reply, Some(message.id)));
                std::iter::once((message, None)).chain(replies)
            })
        }) {
            // A reply that is also here has its files where it was said.
            if message.said_in.is_some() || message.is_deleted {
                continue;
            }
            let place = FilePlace::Message(MessagePath {
                chat: id,
                parent,
                id: message.id,
            });
            let passed_on = message.quote.iter().filter(|_| quoted);
            let passed_on = passed_on.flat_map(|quote| &quote.files);
            let files = message.files.iter().chain(passed_on);
            found.extend(files.map(|file| FoundFile {
                file,
                place,
                by: message.author,
                at: message.at,
            }));
        }
    }

    /// The files whose name or sender fits. An empty query lets all through.
    pub fn find_files(
        &self,
        scope: FileScope,
        query: &Query,
        kind: Option<FileKind>,
    ) -> Vec<FoundFile<'_>> {
        if query.is_empty() && !query.is_blank() {
            return Vec::new();
        }
        let mut files = self.files(scope);
        files.retain(|it| {
            let sender = || self.member(it.by).map_or("", |member| &member.name);
            kind.is_none_or(|kind| it.file.kind() == kind)
                && (query.is_blank()
                    || query
                        .score(&format!("{} {}", it.file.name, sender()))
                        .is_some())
        });
        files
    }
}

fn files_on<'a>(task: &'a Task, found: &mut Vec<FoundFile<'a>>) {
    found.extend(task.files.iter().map(|it| FoundFile {
        file: &it.file,
        place: FilePlace::Task(task.id),
        by: it.by,
        at: it.at,
    }));
    for comment in &task.comments {
        found.extend(comment.files.iter().map(|file| FoundFile {
            file,
            place: FilePlace::Comment(task.id, comment.id),
            by: comment.author,
            at: comment.at,
        }));
    }
}

stored! {
    struct TaskFile { file, by, at }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Destination, SendPlace, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const DESIGN: ConversationId = ConversationId(3);
    const TASK: TaskId = TaskId(214);
    const CHAT: DraftPlace = DraftPlace::Chat(LAUNCH);

    fn new(name: &str) -> NewFile {
        NewFile::from_bytes(name, *b"isi")
    }

    fn named(data: &mut Workspace, names: &[&str]) -> Vec<Attachment> {
        data.name_files(names.iter().map(|name| new(name)).collect())
    }

    fn names_at(data: &Workspace, place: FilePlace) -> Vec<String> {
        let files = data.files_at(place).into_iter();
        files.map(|file| file.name.to_string()).collect()
    }

    fn names_in(data: &Workspace, scope: FileScope) -> Vec<String> {
        let files = data.files(scope).into_iter();
        files.map(|it| it.file.name.to_string()).collect()
    }

    #[test]
    fn a_name_tells_what_a_file_is() {
        assert_eq!(FileKind::of("Denah RAK.PNG"), FileKind::Picture);
        assert_eq!(FileKind::of("stok.v2.xlsx"), FileKind::Sheet);
        assert_eq!(FileKind::of("README"), FileKind::Other);
        assert_eq!(FileKind::of("png"), FileKind::Other);
    }

    #[test]
    fn a_file_has_a_size_that_can_be_sent() {
        assert_eq!(FileProblem::check_size(0), Err(FileProblem::Empty));
        assert_eq!(FileProblem::check_size(LARGEST_FILE), Ok(()));
        let more = LARGEST_FILE + 1;
        assert_eq!(FileProblem::check_size(more), Err(FileProblem::TooLarge));
    }

    #[test]
    fn a_draft_holds_files_without_words_and_not_too_many() {
        let mut data = mock::workspace();
        assert_eq!(data.attach(CHAT, vec![new("a.png"), new("b.pdf")]), 2);
        assert!(!data.set_draft(CHAT, "Lihat"));
        assert!(!data.set_draft(CHAT, ""));
        assert_eq!(names_at(&data, FilePlace::Draft(CHAT)), ["a.png", "b.pdf"]);
        let more = (0..MOST_FILES).map(|_| new("c.txt")).collect();
        assert_eq!(data.attach(CHAT, more), MOST_FILES - 2);
        let files = data.take_draft(CHAT);
        assert_eq!(files.len(), MOST_FILES);
        assert!(data.draft(CHAT).is_none());
    }

    #[test]
    fn a_message_needs_no_words_when_it_has_a_file() {
        let mut data = mock::workspace();
        let files = named(&mut data, &["denah.svg"]);
        assert!(data.post_with(LAUNCH, " ", Vec::new()).is_none());
        let id = data.post_with(LAUNCH, " ", files).expect("sent");
        let path = MessagePath::in_chat(LAUNCH, id);
        assert_eq!(data.message_at(path).expect("sent").text(), "denah.svg");
        assert!(data.edit_message(path, "Baru"));
        assert!(data.edit_message(path, ""));
        let deleted = data.delete_message(path).expect("mine");
        assert!(!names_in(&data, FileScope::Chat(LAUNCH)).contains(&"denah.svg".into()));
        data.restore_message(&deleted);
        assert_eq!(names_at(&data, FilePlace::Message(path)), ["denah.svg"]);
    }

    #[test]
    fn files_travel_with_a_forwarded_message() {
        let mut data = mock::workspace();
        let files = named(&mut data, &["denah.svg"]);
        let id = data.post_with(LAUNCH, "Denah", files).expect("sent");
        let quote = data.quote_of(MessagePath::in_chat(LAUNCH, id));
        let quote = quote.expect("readable");
        assert_eq!(&*quote.body, "Denah");
        let to = Destination::Conversation(DESIGN);
        let path = data.forward(quote, to, "").expect("sent");
        assert_eq!(names_at(&data, FilePlace::Message(path)), ["denah.svg"]);
        assert_eq!(names_in(&data, FileScope::Chat(DESIGN))[0], "denah.svg");
        let all = names_in(&data, FileScope::Everywhere);
        assert_eq!(all.iter().filter(|name| *name == "denah.svg").count(), 1);
    }

    #[test]
    fn a_reply_in_two_places_has_its_files_in_both_and_is_listed_once() {
        let mut data = mock::workspace();
        let parent = data.post(LAUNCH, "Induk").expect("sent");
        let files = named(&mut data, &["a.png", "b.png"]);
        let id = data.reply_with(LAUNCH, parent, "Ini", files, true);
        let path = data.locate(LAUNCH, id.expect("sent")).expect("there");
        let twin = data.twin(path).expect("also in the chat");
        assert_eq!(
            names_at(&data, FilePlace::Message(twin)),
            ["a.png", "b.png"]
        );
        let listed = names_in(&data, FileScope::Chat(LAUNCH));
        assert_eq!(listed.iter().filter(|name| *name == "a.png").count(), 1);
        let first = data.files_at(FilePlace::Message(path))[0].id;
        let gone = data.remove_file(FilePlace::Message(path), first);
        assert_eq!(names_at(&data, FilePlace::Message(twin)), ["b.png"]);
        assert!(data.restore_file(&gone.expect("mine")));
        assert_eq!(
            names_at(&data, FilePlace::Message(twin)),
            ["a.png", "b.png"]
        );
    }

    #[test]
    fn removed_files_return_to_their_places_in_any_order() {
        for order in [[0, 1], [1, 0]] {
            let mut data = mock::workspace();
            data.tasks.get_mut(TASK).expect("a task").files.clear();
            let new = ["a.png", "b.png", "c.png"].map(new).to_vec();
            assert!(data.attach_to_task(TASK, new));
            let place = FilePlace::Task(TASK);
            let ids: Vec<_> = data.files_at(place).iter().map(|file| file.id).collect();
            let gone = [ids[0], ids[1]].map(|id| data.remove_file(place, id).expect("there"));
            for ix in order {
                assert!(data.restore_file(&gone[ix]));
                assert!(!data.restore_file(&gone[ix]));
            }
            assert_eq!(names_at(&data, place), ["a.png", "b.png", "c.png"]);
        }
    }

    #[test]
    fn a_message_is_not_left_empty_and_others_keep_their_files() {
        let mut data = mock::workspace();
        let files = named(&mut data, &["a.png"]);
        let (id, file) = (data.post_with(LAUNCH, "", files.clone()), files[0].id);
        let place = FilePlace::Message(MessagePath::in_chat(LAUNCH, id.expect("sent")));
        assert!(data.remove_file(place, file).is_none());
        let others = data.files(FileScope::Everywhere);
        let me = data.me();
        let other = others
            .iter()
            .find(|it| it.by != me && matches!(it.place, FilePlace::Message(_)));
        let other = other.expect("a file of someone else");
        assert!(!data.can_remove_file(other.place, other.file.id));
    }

    #[test]
    fn a_waiting_message_keeps_its_files() {
        let mut data = mock::workspace();
        data.attach(CHAT, vec![new("a.png")]);
        let at = data.now().plus_minutes(60);
        let place = SendPlace::chat(LAUNCH);
        let id = data.schedule_draft(place, at).expect("it can wait");
        assert!(data.draft(CHAT).is_none());
        assert!(data.unschedule(id));
        assert_eq!(names_at(&data, FilePlace::Draft(CHAT)), ["a.png"]);
        let id = data.schedule_draft(place, at).expect("it can wait");
        data.set_draft(CHAT, "Lain");
        assert!(!data.unschedule(id));
        let path = data.send_scheduled(id).expect("sent");
        assert_eq!(names_at(&data, FilePlace::Message(path)), ["a.png"]);
    }

    #[test]
    fn a_comment_can_be_only_a_file_and_goes_with_its_task() {
        let mut data = mock::workspace();
        let files = named(&mut data, &["bukti.pdf"]);
        assert!(data.answer_comment_with(TASK, None, "", files));
        let project = data.task(TASK).expect("a task").project;
        for scope in [FileScope::Task(TASK), FileScope::Project(project)] {
            assert_eq!(names_in(&data, scope)[0], "bukti.pdf");
        }
        let gone = data.delete_task(TASK).expect("deleted");
        assert_eq!(names_in(&data, FileScope::Task(TASK)), [""; 0]);
        data.restore_task(&gone);
        assert_eq!(names_in(&data, FileScope::Task(TASK))[0], "bukti.pdf");
    }

    #[test]
    fn files_are_found_by_name_sender_and_kind() {
        let mut data = mock::workspace();
        let files = named(&mut data, &["rencana zirkonium.pdf", "zirkonium.png"]);
        data.post_with(LAUNCH, "", files);
        let find = |words: &str, kind| {
            let found = data.find_files(FileScope::Everywhere, &Query::new(words), kind);
            found.len()
        };
        assert_eq!(find("zirkonium", None), 2);
        assert_eq!(find("zirkonium", Some(FileKind::Picture)), 1);
        assert_eq!(find("zirkonium bima", None), 2);
        assert_eq!(find("?", None), 0);
        assert_eq!(find("", None), data.files(FileScope::Everywhere).len());
    }

    #[test]
    fn files_of_a_channel_that_was_left_are_out_of_sight() {
        const FINANCE: ConversationId = ConversationId(4);
        let mut data = mock::workspace();
        let files = named(&mut data, &["rahasia.xlsx"]);
        data.post_with(FINANCE, "", files);
        let left = data.leave_chat(FINANCE).expect("it can be left");
        assert_eq!(names_in(&data, FileScope::Chat(FINANCE)), [""; 0]);
        assert!(!names_in(&data, FileScope::Everywhere).contains(&"rahasia.xlsx".into()));
        data.undo_chat_change(&left);
        assert_eq!(names_in(&data, FileScope::Chat(FINANCE))[0], "rahasia.xlsx");
    }
}
