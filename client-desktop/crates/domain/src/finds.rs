//! Looking for something on a server. A question waits here until somebody asks
//! it, and what comes back stays for as long as whoever asked looks at it. It
//! never gets into the copy of the server, because no delivery would keep it
//! right.

use inupm_protocol::{
    self as wire, Capability, limits,
    search::{FileSearch, FoundFiles, FoundMessages, MessageSearch},
};

use std::{cmp::Reverse, collections::HashSet, sync::Arc};

use crate::{
    Attachment, Connection, ConversationId, FileKind, FilePlace, FileScope, FoundFile, Has,
    MemberId, Message, MessageFilter, MessageId, MessagePath, Moment, Query, Workspace,
    sync::convert,
};

/// Who looks for something. Each has one question for messages and one for
/// files at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Finder {
    /// The page for searching.
    Page,
    /// The field that jumps anywhere.
    Palette,
    /// The search in one conversation.
    Chat(ConversationId),
    /// A list of files.
    Files(FileScope),
}

/// What the server is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    Messages(MessageSearch),
    Files(FileSearch),
}

impl Question {
    /// The same question without the pages that are here.
    fn first_page(&self) -> Self {
        let mut question = self.clone();
        match &mut question {
            Self::Messages(it) => it.before = None,
            Self::Files(it) => it.before = None,
        }
        question
    }
}

/// What it said.
#[derive(Clone, Debug)]
pub enum Findings {
    Messages(FoundMessages),
    Files(FoundFiles),
}

/// How far the answer to a question is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FindState {
    /// Nothing is here yet.
    #[default]
    Waiting,
    /// The next page is on its way.
    Loading,
    Here,
    /// Nobody could answer. What is on this computer is all there is.
    Failed,
}

/// Where results come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LooksAt {
    /// Everything is on this computer.
    Everything,
    /// A server looks for it.
    Server,
    /// There is more on the server, but nobody can ask it now.
    OnlyLoaded,
}

/// How much a list of results can be trusted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    /// Whatever fits is in it, or on its next page.
    #[default]
    Whole,
    /// The server is still looking. What is on this computer is there already.
    Looking,
    /// There may be more, but nobody can look for it now.
    OnlyLoaded,
}

/// What fits, from this computer and from a server together. The newest first.
#[derive(Clone, Debug)]
pub struct Results<T> {
    pub rows: Vec<T>,
    /// Those of further pages too.
    pub count: usize,
    pub has_more: bool,
    /// The next page is on its way.
    pub is_loading: bool,
    pub reach: Reach,
}

impl<T> Default for Results<T> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            count: 0,
            has_more: false,
            is_loading: false,
            reach: Reach::Whole,
        }
    }
}

impl<T> Results<T> {
    pub fn map<U>(self, change: impl FnMut(T) -> U) -> Results<U> {
        let (rows, rest) = self.split();
        Results {
            rows: rows.into_iter().map(change).collect(),
            count: rest.count,
            has_more: rest.has_more,
            is_loading: rest.is_loading,
            reach: rest.reach,
        }
    }

    /// The rows, and what there is to say about them.
    pub fn split(self) -> (Vec<T>, Results<()>) {
        let rest = Results {
            rows: Vec::new(),
            count: self.count,
            has_more: self.has_more,
            is_loading: self.is_loading,
            reach: self.reach,
        };
        (self.rows, rest)
    }
}

/// All of them are on this computer.
impl<T> From<Vec<T>> for Results<T> {
    fn from(rows: Vec<T>) -> Self {
        Self {
            count: rows.len(),
            rows,
            ..Self::default()
        }
    }
}

type Age = Reverse<(Moment, u64)>;

#[derive(Clone, Debug)]
struct Kept {
    path: MessagePath,
    message: Message,
}

#[derive(Clone, Debug)]
struct KeptFile {
    file: Attachment,
    path: MessagePath,
    by: MemberId,
    at: Moment,
}

#[derive(Clone, Debug)]
struct Find {
    finder: Finder,
    /// Only an answer with this number counts.
    number: u32,
    question: Question,
    state: FindState,
    messages: Vec<Kept>,
    files: Vec<KeptFile>,
    count: usize,
    has_more: bool,
}

impl Find {
    fn is_for_files(&self) -> bool {
        matches!(self.question, Question::Files(_))
    }

    fn is_waiting(&self) -> bool {
        matches!(self.state, FindState::Waiting | FindState::Loading)
    }
}

/// Belongs to the screen of this run, so it is never stored.
#[derive(Clone, Debug, Default)]
pub(crate) struct Finds {
    all: Vec<Find>,
    last: u32,
}

impl Finds {
    fn get(&self, finder: Finder, for_files: bool) -> Option<&Find> {
        let mut all = self.all.iter();
        all.find(|it| it.finder == finder && it.is_for_files() == for_files)
    }

    fn next(&mut self) -> u32 {
        self.last = self.last.wrapping_add(1);
        self.last
    }

    /// Without its first page nothing of the same question changes.
    fn ask(&mut self, finder: Finder, question: Question) -> bool {
        let is_same = |it: &Find| it.question.first_page() == question;
        let for_files = matches!(question, Question::Files(_));
        if self.get(finder, for_files).is_some_and(is_same) {
            return false;
        }
        self.drop(finder, for_files);
        let number = self.next();
        self.all.push(Find {
            finder,
            number,
            question,
            state: FindState::Waiting,
            messages: Vec::new(),
            files: Vec::new(),
            count: 0,
            has_more: false,
        });
        true
    }

    fn drop(&mut self, finder: Finder, for_files: bool) -> bool {
        let count = self.all.len();
        self.all
            .retain(|it| it.finder != finder || it.is_for_files() != for_files);
        self.all.len() < count
    }

    /// Nobody looks at anything any more. The numbers go on, because an answer
    /// can still be on its way.
    pub fn clear(&mut self) {
        self.all.clear();
    }

    fn retain(
        &mut self,
        is_message_kept: impl Fn(&Kept) -> bool,
        is_file_kept: impl Fn(&KeptFile) -> bool,
    ) -> bool {
        let mut is_changed = false;
        for find in &mut self.all {
            let before = find.messages.len() + find.files.len();
            find.messages.retain(&is_message_kept);
            find.files.retain(&is_file_kept);
            let gone = before - find.messages.len() - find.files.len();
            find.count = find.count.saturating_sub(gone);
            is_changed |= gone > 0;
        }
        is_changed
    }

    /// Lets go of what was found in conversations that are out of sight, and of
    /// the way back to them.
    pub fn keep_only(&mut self, is_in_sight: impl Fn(ConversationId) -> bool) -> bool {
        let mut is_changed = self.retain(
            |it| is_in_sight(it.path.chat),
            |it| is_in_sight(it.path.chat),
        );
        for kept in self.all.iter_mut().flat_map(|it| &mut it.messages) {
            if let Some(quote) = &mut kept.message.quote
                && quote.source().is_some_and(|it| !is_in_sight(it.chat))
            {
                Arc::make_mut(quote).lose_source();
                is_changed = true;
            }
        }
        is_changed
    }

    /// Lets go of messages that are gone.
    pub fn forget(&mut self, gone: &HashSet<MessageId>) -> bool {
        if gone.is_empty() {
            return false;
        }
        self.retain(
            |it| !gone.contains(&it.path.id) && !gone.contains(&it.message.id),
            |it| !gone.contains(&it.path.id),
        )
    }

    /// A message is another one now, or only its place is left.
    pub fn learn(&mut self, new: &wire::Message, utc_offset: i64) -> bool {
        let id = MessageId::from(new.id);
        if new.content == wire::MessageContent::Deleted {
            return self.forget(&HashSet::from([id]));
        }
        let quoted = new.quote.iter().flat_map(|it| &it.files);
        let files: Vec<_> = new.files.iter().chain(quoted).map(|it| it.id).collect();
        let is_there = |it: &KeptFile| files.iter().any(|id| it.file.id == (*id).into());
        let mut is_changed = self.retain(|_| true, |it| it.path.id != id || is_there(it));
        for kept in self.all.iter_mut().flat_map(|it| &mut it.messages) {
            if kept.message.id == id {
                kept.message = convert::found(new, utc_offset);
                is_changed = true;
            }
        }
        is_changed
    }

    /// Asks everything from its first page on, because nobody knows what became
    /// of the results.
    pub fn begin_again(&mut self) -> bool {
        for find in &mut self.all {
            self.last = self.last.wrapping_add(1);
            *find = Find {
                finder: find.finder,
                number: self.last,
                question: find.question.first_page(),
                state: FindState::Waiting,
                messages: Vec::new(),
                files: Vec::new(),
                count: 0,
                has_more: false,
            };
        }
        !self.all.is_empty()
    }

    /// What nobody could answer is asked again.
    fn try_again(&mut self) -> bool {
        let last = &mut self.last;
        let mut is_changed = false;
        for find in self
            .all
            .iter_mut()
            .filter(|it| it.state == FindState::Failed)
        {
            *last = last.wrapping_add(1);
            find.number = *last;
            find.state = FindState::Waiting;
            is_changed = true;
        }
        is_changed
    }
}

/// What was found, the newest first.
#[derive(Clone, Copy, Debug)]
pub struct Findable<'a>(&'a Find);

impl<'a> Findable<'a> {
    pub fn state(self) -> FindState {
        self.0.state
    }

    /// Of all pages. Beyond [`limits::COUNTED`] nobody counted on.
    pub fn count(self) -> usize {
        self.0.count
    }

    pub fn is_counted_whole(self) -> bool {
        self.0.count < usize::try_from(limits::COUNTED).unwrap_or(usize::MAX)
    }

    pub fn has_more(self) -> bool {
        self.0.has_more
    }

    pub fn messages(self) -> impl ExactSizeIterator<Item = (MessagePath, &'a Message)> {
        self.0.messages.iter().map(|it| (it.path, &it.message))
    }

    pub fn files(self) -> impl ExactSizeIterator<Item = FoundFile<'a>> {
        self.0.files.iter().map(|it| FoundFile {
            file: &it.file,
            place: FilePlace::Message(it.path),
            by: it.by,
            at: it.at,
        })
    }
}

fn path_of(place: wire::MessagePlace) -> MessagePath {
    MessagePath {
        chat: place.conversation.into(),
        parent: place.thread.map(Into::into),
        id: place.message.into(),
    }
}

fn wire_kind(of: FileKind) -> wire::files::FileKind {
    match of {
        FileKind::Picture => wire::files::FileKind::Picture,
        FileKind::Document => wire::files::FileKind::Document,
        FileKind::Sheet => wire::files::FileKind::Sheet,
        FileKind::Slides => wire::files::FileKind::Slides,
        FileKind::Media => wire::files::FileKind::Media,
        FileKind::Archive => wire::files::FileKind::Archive,
        FileKind::Other => wire::files::FileKind::Other,
    }
}

fn short(words: &str) -> String {
    words.trim().chars().take(limits::SEARCH).collect()
}

impl Workspace {
    /// Where the results of a search come from now.
    pub fn looks_at(&self) -> LooksAt {
        if !self.is_on_server() {
            LooksAt::Everything
        } else if self.offers(Capability::Search) && self.connection() == Connection::Online {
            LooksAt::Server
        } else {
            LooksAt::OnlyLoaded
        }
    }

    fn span(&self, filter: MessageFilter) -> [Option<wire::Timestamp>; 2] {
        let span = filter.days.map(|days| days.span(self.now().day()));
        let midnight = |day: u32| Moment::new(day, 0, 0).real(self.utc_offset);
        let from = span.map(|(from, _)| from).filter(|from| *from > 0);
        let until = span.and_then(|(_, to)| to.checked_add(1));
        [from.map(midnight), until.map(midnight)]
    }

    /// Looks for messages on the server, or lets go of an older question if
    /// there is nothing to ask. Tells whether something else is asked now.
    pub fn look_for_messages(
        &mut self,
        finder: Finder,
        words: &str,
        filter: MessageFilter,
        is_timeline_only: bool,
    ) -> bool {
        let query = Query::new(words);
        let has_question = !query.is_empty() || query.is_blank() && filter.is_active();
        let is_lost = filter.author.is_some_and(|it| it.on_wire().is_none())
            || filter.place.is_some_and(|it| it.on_wire().is_none());
        if self.looks_at() != LooksAt::Server || !has_question || is_lost {
            return self.finds.drop(finder, false);
        }
        let [from, until] = self.span(filter);
        let question = MessageSearch {
            words: if query.is_blank() {
                String::new()
            } else {
                short(words)
            },
            author: filter.author.and_then(MemberId::on_wire),
            place: filter.place.and_then(ConversationId::on_wire),
            from,
            until,
            has: filter.has.map(|has| match has {
                Has::File => wire::search::Has::File,
                Has::Link => wire::search::Has::Link,
            }),
            is_timeline_only,
            before: None,
        };
        self.finds.ask(finder, Question::Messages(question))
    }

    /// The same for files. Without words it lists all of them.
    pub fn look_for_files(
        &mut self,
        finder: Finder,
        words: &str,
        scope: FileScope,
        kind: Option<FileKind>,
        filter: MessageFilter,
    ) -> bool {
        let query = Query::new(words);
        let is_wordless = query.is_empty() && !query.is_blank();
        let (place, project) = match scope {
            FileScope::Everywhere => (filter.place, None),
            FileScope::Chat(chat) => (Some(chat), None),
            FileScope::Project(project) => (filter.place, Some(project)),
            FileScope::Task(_) => return self.finds.drop(finder, true),
        };
        // A file is what it brings, so asking for a link finds none.
        let is_lost = is_wordless || filter.has == Some(Has::Link);
        if self.looks_at() != LooksAt::Server || is_lost {
            return self.finds.drop(finder, true);
        }
        let [from, until] = self.span(filter);
        let question = FileSearch {
            words: short(words),
            kind: kind.map(wire_kind),
            by: filter.author.and_then(MemberId::on_wire),
            place: place.and_then(ConversationId::on_wire),
            project: project.and_then(crate::ProjectId::on_wire),
            from,
            until,
            before: None,
        };
        self.finds.ask(finder, Question::Files(question))
    }

    /// Nobody looks at the results any more.
    pub fn stop_looking(&mut self, finder: Finder) -> bool {
        let count = self.finds.all.len();
        self.finds.all.retain(|it| it.finder != finder);
        self.finds.all.len() < count
    }

    /// What was found for the messages, if a server was asked.
    pub fn found_messages(&self, finder: Finder) -> Option<Findable<'_>> {
        self.finds.get(finder, false).map(Findable)
    }

    pub fn found_files(&self, finder: Finder) -> Option<Findable<'_>> {
        self.finds.get(finder, true).map(Findable)
    }

    /// A message that is loaded, or that stands in the results of a search.
    pub fn known_message(&self, path: MessagePath) -> Option<&Message> {
        self.message_at(path).or_else(|| {
            let mut kept = self.finds.all.iter().flat_map(|it| &it.messages);
            kept.find(|it| it.path == path).map(|it| &it.message)
        })
    }

    /// The files of results that are not loaded, with who sent them and when.
    pub(crate) fn kept_files(&self, path: MessagePath) -> Vec<FoundFile<'_>> {
        let place = FilePlace::Message(path);
        let listed = self.finds.all.iter().flat_map(|it| &it.files);
        let listed = listed.filter(|it| it.path == path).map(|it| FoundFile {
            file: &it.file,
            place,
            by: it.by,
            at: it.at,
        });
        let said = self.finds.all.iter().flat_map(|it| &it.messages);
        let said = said.filter(|it| it.path == path).flat_map(|it| {
            it.message.all_files().map(move |file| FoundFile {
                file,
                place,
                by: it.message.author,
                at: it.message.at,
            })
        });
        let mut seen = HashSet::new();
        listed
            .chain(said)
            .filter(|it| seen.insert(it.file.id))
            .collect()
    }

    /// Adds what a server found to what fits here.
    pub fn with_found_messages(
        &self,
        finder: Finder,
        here: Vec<MessagePath>,
    ) -> Results<MessagePath> {
        let find = self.finds.get(finder, false);
        let found = find.map_or_default(|it| it.messages.iter().map(|it| it.path).collect());
        let age = |path: &MessagePath| {
            let at = self.known_message(*path).map(|it| it.at);
            Reverse((at.unwrap_or(Moment::new(0, 0, 0)), path.id.0))
        };
        self.merge(find, here, found, age, |path| path.id.0)
    }

    pub fn with_found_files<'a>(
        &'a self,
        finder: Finder,
        here: Vec<FoundFile<'a>>,
    ) -> Results<FoundFile<'a>> {
        let find = self.finds.get(finder, true);
        let found = find.map_or_default(|it| Findable(it).files().collect());
        let age = |it: &FoundFile| Reverse((it.at, it.file.id.0));
        self.merge(find, here, found, age, |it| it.file.id.0)
    }

    fn merge<T>(
        &self,
        find: Option<&Find>,
        here: Vec<T>,
        found: Vec<T>,
        age: impl Fn(&T) -> Age,
        id: impl Fn(&T) -> u64,
    ) -> Results<T> {
        let state = find.map(|it| it.state);
        let reach = match state {
            Some(FindState::Waiting) if self.connection() == Connection::Online => Reach::Looking,
            Some(FindState::Waiting | FindState::Failed) => Reach::OnlyLoaded,
            None if self.looks_at() == LooksAt::OnlyLoaded => Reach::OnlyLoaded,
            Some(FindState::Loading | FindState::Here) | None => Reach::Whole,
        };
        let Some(find) = find.filter(|_| reach == Reach::Whole) else {
            return Results {
                reach,
                ..here.into()
            };
        };
        let known: HashSet<_> = found.iter().map(&id).collect();
        // What is older than the last page would hide that something is missing
        // between them.
        let end = found.last().map(&age).filter(|_| find.has_more);
        let mut new: Vec<_> = here
            .into_iter()
            .filter(|it| !known.contains(&id(it)))
            .filter(|it| end.is_none_or(|end| age(it) < end))
            .collect();
        let count = find.count.max(found.len()) + new.len();
        new.extend(found);
        new.sort_by_key(&age);
        Results {
            rows: new,
            count,
            has_more: find.has_more,
            is_loading: find.state == FindState::Loading,
            reach,
        }
    }

    /// Asks for the next page. False if there is none, or if it is on its way.
    pub fn find_more(&mut self, finder: Finder, for_files: bool) -> bool {
        let number = self.finds.next();
        let mut all = self.finds.all.iter_mut();
        let find = all.find(|it| {
            it.finder == finder
                && it.is_for_files() == for_files
                && it.has_more
                && it.state == FindState::Here
        });
        find.is_some_and(|find| {
            (find.number, find.state) = (number, FindState::Loading);
            true
        })
    }

    /// Every question without an answer, by its number.
    pub fn questions(&self) -> Vec<(u32, Question)> {
        let waiting = self.finds.all.iter().filter(|it| it.is_waiting());
        waiting.map(|it| (it.number, it.question.clone())).collect()
    }

    /// Takes in what the server said, or that it said nothing. An answer to
    /// anything but the last question is dropped.
    pub fn hear_findings(&mut self, number: u32, findings: Option<Findings>) -> bool {
        let utc_offset = self.utc_offset;
        let chats: HashSet<_> = self.conversations.iter().map(|chat| chat.id).collect();
        let mut all = self.finds.all.iter_mut();
        let Some(find) = all.find(|it| it.number == number && it.is_waiting()) else {
            return false;
        };
        let is_first = find.state == FindState::Waiting;
        let count = |count: u32| usize::try_from(count).unwrap_or(usize::MAX);
        match (findings, &mut find.question) {
            (Some(Findings::Messages(found)), Question::Messages(question)) => {
                if is_first {
                    find.count = count(found.count);
                }
                find.has_more = found.next.is_some();
                question.before = found.next;
                // Whatever is out of sight here by now stays out of sight.
                let in_timeline = question.is_timeline_only;
                let found = found.messages.iter().map(|it| {
                    // A reply stands in the conversation under another ID.
                    let echo = it.reply.and_then(|it| it.echo).filter(|_| in_timeline);
                    let parent = it.reply.filter(|_| echo.is_none());
                    Kept {
                        path: MessagePath {
                            chat: it.conversation.into(),
                            parent: parent.map(|reply| reply.thread.into()),
                            id: echo.unwrap_or(it.id).into(),
                        },
                        message: convert::found(it, utc_offset),
                    }
                });
                let found = found.filter(|it| chats.contains(&it.path.chat));
                find.messages.extend(found);
                find.state = FindState::Here;
            }
            (Some(Findings::Files(found)), Question::Files(question)) => {
                if is_first {
                    find.count = count(found.count);
                }
                find.has_more = found.next.is_some();
                question.before = found.next;
                let sources = convert::Sources::new();
                for it in &found.files {
                    let path = path_of(it.place);
                    let file = convert::files(std::slice::from_ref(&it.file), &sources).pop();
                    if let Some(file) = file.filter(|_| chats.contains(&path.chat)) {
                        find.files.push(KeptFile {
                            file,
                            path,
                            by: it.by.into(),
                            at: Moment::of(it.at, utc_offset),
                        });
                    }
                }
                find.state = FindState::Here;
            }
            // Another page that did not come can be asked for again.
            _ if !is_first => find.state = FindState::Here,
            _ => find.state = FindState::Failed,
        }
        true
    }

    /// The connection is back.
    pub fn find_again(&mut self) -> bool {
        self.finds.try_again()
    }
}
