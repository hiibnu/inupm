//! What a search can ask for beside words, and what it finds beside messages.

use std::{cmp::Reverse, sync::Arc};

use crate::clock::MOST_DAYS;
use crate::codec::stored;
use crate::{
    CommentId, Doc, DocCommentId, DocHome, DocId, FileScope, FoundFile, Goal, GoalId, MemberId,
    Message, MessageFilter, Moment, Query, TaskId, Workspace,
};

/// More than this is no help.
const RECENT: usize = 6;

/// When something was said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Days {
    Today,
    ThisWeek,
    ThisMonth,
    /// From one day to another, both included. Without one it is open there.
    Between(Option<u32>, Option<u32>),
}

impl Days {
    /// The first and the last day, as in [`Moment::day`].
    pub(crate) fn span(self, today: u32) -> (u32, u32) {
        let now = Moment::new(today, 0, 0);
        match self {
            Self::Today => (today, today),
            Self::ThisWeek => (today.saturating_sub(now.weekday()), today),
            Self::ThisMonth => (now.date().0.first_day(), today),
            Self::Between(from, to) => (from.unwrap_or(0), to.unwrap_or(u32::MAX)),
        }
    }

    /// The same with another first day. It never starts after its end.
    #[must_use]
    pub fn starting(self, day: u32) -> Self {
        let to = match self {
            Self::Between(_, to) => to,
            _ => None,
        };
        Self::Between(Some(day), to.map(|to| to.max(day)))
    }

    /// The same with another last day.
    #[must_use]
    pub fn ending(self, day: u32) -> Self {
        let from = match self {
            Self::Between(from, _) => from,
            _ => None,
        };
        Self::Between(from.map(|from| from.min(day)), Some(day))
    }
}

/// What a message brings along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Has {
    File,
    Link,
}

impl Has {
    pub(crate) fn is_in(self, message: &Message) -> bool {
        match self {
            Self::File => !message.files.is_empty(),
            Self::Link => has_link(&message.body),
        }
    }

    fn is_in_text(self, body: &str, has_files: bool) -> bool {
        match self {
            Self::File => has_files,
            Self::Link => has_link(body),
        }
    }
}

fn has_link(text: &str) -> bool {
    text.contains("https://") || text.contains("http://")
}

impl MessageFilter {
    /// Whether something from `at` belongs to the chosen days.
    pub fn accepts_day(self, at: Moment, today: u32) -> bool {
        self.days.is_none_or(|days| {
            let (from, to) = days.span(today);
            (from..=to).contains(&at.day())
        })
    }
}

impl Workspace {
    /// Comments on tasks that fit, the newest first. A filter alone is enough.
    /// Tasks belong to no conversation, so a chosen place finds none.
    pub fn find_comments(&self, query: &Query, filter: MessageFilter) -> Vec<(TaskId, CommentId)> {
        if filter.place.is_some() || query.is_blank() && !filter.is_active() {
            return Vec::new();
        }
        let today = self.now().day();
        let mut found = Vec::new();
        for task in self.tasks() {
            let fits = task.comments.iter().filter(|it| {
                filter.author.is_none_or(|author| it.author == author)
                    && filter.accepts_day(it.at, today)
                    && filter
                        .has
                        .is_none_or(|has| has.is_in_text(&it.body, !it.files.is_empty()))
                    && query.accepts(&it.text())
            });
            found.extend(fits.map(|it| (it.at, it.id, task.id)));
        }
        found.sort_by_key(|(at, id, _)| Reverse((*at, *id)));
        found.into_iter().map(|(_, id, task)| (task, id)).collect()
    }

    /// Files that were shared, the newest first. A file is what it brings, so
    /// asking for a link finds none.
    pub fn find_shared_files(&self, query: &Query, filter: MessageFilter) -> Vec<FoundFile<'_>> {
        if filter.has == Some(Has::Link) {
            return Vec::new();
        }
        let scope = filter.place.map_or(FileScope::Everywhere, FileScope::Chat);
        let today = self.now().day();
        let mut found = self.find_files(scope, query, None);
        found.retain(|it| {
            filter.author.is_none_or(|author| it.by == author) && filter.accepts_day(it.at, today)
        });
        found
    }

    /// Documents by their words, their author, and the day of their last change.
    /// They hold no files.
    pub fn find_written_docs(&self, query: &Query, filter: MessageFilter) -> Vec<&Doc> {
        let today = self.now().day();
        let mut found = self.find_docs(filter.place.map(DocHome::Channel), query);
        found.retain(|doc| {
            filter.author.is_none_or(|author| doc.author == author)
                && doc
                    .versions()
                    .next()
                    .is_some_and(|it| filter.accepts_day(it.at, today))
                && filter
                    .has
                    .is_none_or(|has| has.is_in_text(doc.body(), false))
        });
        found
    }

    /// Goals whose title, results, or check-ins fit, those of the latest quarter
    /// first. A person fits as the owner. Goals have no files, no links, and no
    /// conversation.
    pub fn find_goals(&self, query: &Query, filter: MessageFilter) -> Vec<GoalId> {
        if filter.place.is_some() || filter.has.is_some() || query.is_blank() && !filter.is_active()
        {
            return Vec::new();
        }
        let today = self.now().day();
        let mut found: Vec<&Goal> = self
            .living_goals()
            .filter(|goal| {
                let is_theirs = filter.author.is_none_or(|it| goal.plan.owner == it);
                let mut news = goal.check_ins();
                let is_then =
                    filter.days.is_none() || news.any(|it| filter.accepts_day(it.at, today));
                is_theirs && is_then && query.accepts(&goal_words(goal))
            })
            .collect();
        found.sort_by_key(|goal| Reverse((goal.plan.quarter, goal.id)));
        found.into_iter().map(|goal| goal.id).collect()
    }

    /// What someone said at a time in a comment on a document or in an answer.
    /// Others may have answered in the same minute.
    pub fn doc_words(
        &self,
        doc: DocId,
        comment: DocCommentId,
        (from, at): (MemberId, Moment),
    ) -> Option<Arc<str>> {
        let comment = self.doc(doc)?.comment(comment)?;
        let mut answers = comment.answers.iter();
        let answer = answers.rfind(|it| it.at == at && it.author == from);
        Some(answer.map_or(&comment.body, |it| &it.body).clone())
    }

    // What was searched for before

    pub fn recent_searches(&self) -> &[Arc<str>] {
        &self.recent_searches
    }

    /// Remembers what led somewhere. Blank text is ignored.
    pub fn note_search(&mut self, words: &str) -> bool {
        let words = words.trim();
        if words.is_empty()
            || self
                .recent_searches
                .first()
                .is_some_and(|it| **it == *words)
        {
            return false;
        }
        let is_same = |it: &Arc<str>| it.to_lowercase() == words.to_lowercase();
        self.recent_searches.retain(|it| !is_same(it));
        self.recent_searches.insert(0, words.into());
        self.recent_searches.truncate(RECENT);
        true
    }

    /// Forgets all of them. Returns them, so they can come back.
    pub fn forget_searches(&mut self) -> Vec<Arc<str>> {
        std::mem::take(&mut self.recent_searches)
    }

    /// Takes back [`Self::forget_searches`]. What was searched for since comes
    /// first.
    pub fn restore_searches(&mut self, before: &[Arc<str>]) {
        for words in before {
            if !self.recent_searches.contains(words) {
                self.recent_searches.push(words.clone());
            }
        }
        self.recent_searches.truncate(RECENT);
    }
}

fn goal_words(goal: &Goal) -> String {
    let results = goal.plan.results.iter().map(|it| &*it.title);
    let notes = goal.check_ins().map(|it| &*it.note);
    let words = std::iter::once(&*goal.plan.title).chain(results);
    words.chain(notes).collect::<Vec<_>>().join("\n")
}

stored! {
    enum Days { Today, ThisWeek, ThisMonth, Between(from, to) } if (|it| {
        let Days::Between(from, to) = it else {
            return true;
        };
        [from, to].into_iter().flatten().all(|day| *day < MOST_DAYS)
    })
    enum Has { File, Link }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConversationId, MemberId, ProjectId, TaskDraft, mock};

    const LAUNCH: ConversationId = ConversationId(1);

    fn all(days: Days) -> MessageFilter {
        MessageFilter {
            place: Some(LAUNCH),
            days: Some(days),
            ..MessageFilter::default()
        }
    }

    #[test]
    fn days_limit_what_is_found() {
        let data = mock::workspace();
        let count = |days| data.find_messages(&Query::default(), all(days)).len();
        let (today, week) = (count(Days::Today), count(Days::ThisWeek));
        assert!(0 < today && today < week);
        let yesterday = mock::TODAY - 1;
        let only = Days::Between(None, None).starting(yesterday);
        assert_eq!(count(only), week);
        assert_eq!(count(only.ending(yesterday)), week - today);
        assert_eq!(count(Days::Between(Some(mock::TODAY + 1), None)), 0);
        // The other end follows, so the days never contradict each other.
        let days = only.ending(yesterday).starting(mock::TODAY);
        assert_eq!(days, Days::Between(Some(mock::TODAY), Some(mock::TODAY)));
        assert!(count(Days::ThisMonth) >= week);
    }

    #[test]
    fn a_link_or_a_file_is_enough_to_find_a_message() {
        let mut data = mock::workspace();
        let id = data.post(LAUNCH, "Lihat https://contoh.example/denah");
        let with = |has| MessageFilter {
            has: Some(has),
            place: Some(LAUNCH),
            ..MessageFilter::default()
        };
        let links = data.find_messages(&Query::default(), with(Has::Link));
        assert_eq!(links.first().map(|path| path.id), id);
        let files = data.find_messages(&Query::default(), with(Has::File));
        assert!(files.iter().all(|path| {
            data.message_at(*path)
                .is_some_and(|it| !it.files.is_empty())
        }));
    }

    #[test]
    fn comments_and_goals_are_found_by_their_words() {
        let mut data = mock::workspace();
        let task = data
            .create_task(&TaskDraft {
                title: "Rak".into(),
                ..TaskDraft::blank(ProjectId(1), MemberId(1))
            })
            .expect("a task");
        data.comment(task, "Zebra lewat di *pintu* 3");
        let none = MessageFilter::default();
        let found = data.find_comments(&Query::new("zebra pintu"), none);
        assert_eq!(found.first().map(|it| it.0), Some(task));
        assert_eq!(data.find_comments(&Query::default(), none), []);
        assert_eq!(
            data.find_comments(&Query::new("zebra"), all(Days::Today)),
            []
        );
        data.delete_task(task);
        assert_eq!(data.find_comments(&Query::new("zebra"), none), []);

        // By a result, and by what someone said about it.
        assert_eq!(
            data.find_goals(&Query::new("penerimaan truk"), none).len(),
            1
        );
        assert_eq!(data.find_goals(&Query::new("faktur"), none).len(), 1);
        assert_eq!(data.find_goals(&Query::new("?"), none), []);
    }

    #[test]
    fn files_and_documents_follow_the_same_filters() {
        let data = mock::workspace();
        let (all_words, none) = (Query::default(), MessageFilter::default());
        let files = data.find_shared_files(&all_words, none);
        let author = files.first().map(|it| it.by);
        let by_them = MessageFilter { author, ..none };
        let theirs = data.find_shared_files(&all_words, by_them);
        assert!(!theirs.is_empty() && theirs.len() < files.len());
        assert!(theirs.iter().all(|it| Some(it.by) == author));
        let links = MessageFilter {
            has: Some(Has::Link),
            ..none
        };
        assert!(data.find_shared_files(&all_words, links).is_empty());

        let docs = data.find_written_docs(&all_words, none);
        let author = docs.first().map(|it| it.author);
        let theirs = data.find_written_docs(&all_words, MessageFilter { author, ..none });
        assert!(!theirs.is_empty() && theirs.iter().all(|it| Some(it.author) == author));
        let later = Days::Between(Some(mock::TODAY + 1), None);
        let days = Some(later);
        let later = MessageFilter { days, ..none };
        assert!(data.find_written_docs(&all_words, later).is_empty());
        assert!(data.find_shared_files(&all_words, later).is_empty());
    }

    #[test]
    fn the_last_searches_are_kept_once_each() {
        let mut data = mock::workspace();
        data.forget_searches();
        for words in ["satu", "dua", " ", "Satu", "Satu"] {
            data.note_search(words);
        }
        assert_eq!(data.recent_searches().len(), 2);
        assert_eq!(&*data.recent_searches()[0], "Satu");
        let before = data.forget_searches();
        data.note_search("tiga");
        data.restore_searches(&before);
        assert_eq!(data.recent_searches().len(), 3);
        assert_eq!(&*data.recent_searches()[0], "tiga");
    }
}
