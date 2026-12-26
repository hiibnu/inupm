use std::{cmp::Reverse, ops::Range};

use crate::codec::{from_line, stored, to_line};
use crate::{
    Conversation, ConversationId, ConversationKind, Days, DocId, FileId, FilePlace, FileScope, Has,
    MemberId, Message, MessageId, MessagePath, Moment, ProjectId, Task, TaskId, TaskStatus,
    Workspace,
    markup::{one_line, plain_text},
};

/// Something a search can lead to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Channel(ConversationId),
    Member(MemberId),
    Group(ConversationId),
    Project(ProjectId),
    Task(TaskId),
    File(FilePlace, FileId),
    Doc(DocId),
}

/// Which messages a search looks at. Empty means all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MessageFilter {
    pub author: Option<MemberId>,
    pub place: Option<ConversationId>,
    pub days: Option<Days>,
    pub has: Option<Has>,
}

impl MessageFilter {
    pub fn is_active(self) -> bool {
        self != Self::default()
    }

    /// Everything in one line, for the next start.
    pub fn to_line(self) -> String {
        to_line(&self)
    }

    pub fn from_line(line: &str) -> Option<Self> {
        from_line(line)
    }

    /// Without who or what is gone by now.
    #[must_use]
    pub fn living(self, data: &Workspace) -> Self {
        let is_active = |id: MemberId| data.members().iter().any(|it| it.id == id);
        Self {
            author: self.author.filter(|id| is_active(*id)),
            place: self.place.filter(|id| data.is_visible(*id)),
            ..self
        }
    }
}

/// How well a text fits a query. Larger is better.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Score {
    /// How well the worst word of the query fits.
    word: WordFit,
    /// Whether the text begins with the first word of the query.
    is_start: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum WordFit {
    Inside,
    Start,
    Whole,
}

/// What someone typed, split into words. Upper case and punctuation do not
/// matter, so "#desain" and "pg 214" find what they mean.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    words: Vec<String>,
    /// Something was typed, but only signs such as "?" or an emoji.
    is_wordless: bool,
}

impl Query {
    pub fn new(text: &str) -> Self {
        let folded = folded(text);
        let words: Vec<_> = words(&folded).map(str::to_owned).collect();
        Self {
            is_wordless: words.is_empty() && !text.trim().is_empty(),
            words,
        }
    }

    /// Folded, in the order they were typed. A server looks for these in texts
    /// that it folded the same way.
    pub fn words(&self) -> &[String] {
        &self.words
    }

    /// Whether there is no word to search for.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Whether nothing was typed at all.
    pub fn is_blank(&self) -> bool {
        self.is_empty() && !self.is_wordless
    }

    /// `None` unless `text` contains every word of the query. An empty query
    /// fits nothing.
    pub fn score(&self, text: &str) -> Option<Score> {
        self.score_folded(&folded(text))
    }

    /// The same for a text that is [`folded`] already.
    fn score_folded(&self, text: &str) -> Option<Score> {
        let first = self.words.first()?;
        // Most texts do not fit, and this says so without splitting them.
        if !self.words.iter().all(|wanted| text.contains(&**wanted)) {
            return None;
        }
        let word = self
            .words
            .iter()
            .map(|wanted| words(text).filter_map(|word| fit(word, wanted)).max())
            .min()??;
        let is_start = words(text)
            .next()
            .is_some_and(|word| word.starts_with(first.as_str()));
        Some(Score { word, is_start })
    }

    /// Whether a text fits, for things that are no message. Without words
    /// everything does.
    pub(crate) fn accepts(&self, text: &str) -> bool {
        self.is_blank() || self.fits(&plain_text(text), &mut String::new())
    }

    /// Whether the text that people see in a message fits. `lower` is only
    /// working space, kept between calls because there are many messages.
    fn fits_message(&self, message: &Message, lower: &mut String) -> bool {
        if !message.is_said() {
            return false;
        }
        // Reading the marks takes longer, and most messages have none. A list
        // that counts "01." shows "1.".
        let text = message.text();
        let is_plain = !text.contains(['`', '*', '_', '~'])
            && !text.lines().any(|line| line.trim_start().starts_with('0'));
        if !is_plain {
            return self.fits(&plain_text(&text), lower);
        }
        self.fits(&text, lower)
    }

    /// The same answer as [`Self::score`], without a score, in less time.
    fn fits(&self, text: &str, lower: &mut String) -> bool {
        lower.clear();
        fold_into(text, lower);
        !self.is_empty()
            && self.words.iter().all(|wanted| {
                // Nothing wanted has a separator in it, so what is found is
                // always inside one word.
                lower.contains(wanted.as_str())
                    && (wanted.chars().nth(1).is_some()
                        || words(lower).any(|word| word.starts_with(wanted.as_str())))
            })
    }

    /// Where the words of the query are in `text`, in order and apart.
    pub fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        let mut found: Vec<Range<usize>> = Vec::new();
        for word in words(text) {
            // Both are parts of the same text.
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            found.extend(
                self.ranges_in_word(word)
                    .into_iter()
                    .map(|range| start + range.start..start + range.end),
            );
        }
        found.sort_by_key(|range| (range.start, range.end));
        found.dedup_by(|next, last| {
            let touches = next.start <= last.end;
            if touches {
                last.end = last.end.max(next.end);
            }
            touches
        });
        found
    }

    fn ranges_in_word(&self, word: &str) -> Vec<Range<usize>> {
        // Lower case can take more bytes, so every byte remembers its letter.
        let mut lower = String::with_capacity(word.len());
        let mut origins = Vec::with_capacity(word.len());
        for (at, letter) in word.char_indices() {
            lower.extend(fold(letter));
            origins.resize(lower.len(), at..at + letter.len_utf8());
        }
        self.words
            .iter()
            .flat_map(|wanted| {
                let is_short = wanted.chars().nth(1).is_none();
                lower
                    .match_indices(wanted.as_str())
                    .filter(move |(at, _)| !is_short || *at == 0)
                    .map(|(at, part)| at..at + part.len())
            })
            .map(|range| origins[range.start].start..origins[range.end - 1].end)
            .collect()
    }

    /// One line of a message that shows the first word found, even when it is
    /// far from the start.
    pub fn excerpt(&self, body: &str) -> String {
        /// Letters that fit before the word in the narrowest place.
        const LEAD: usize = 32;
        let line = one_line(body);
        let Some(first) = self.ranges(&line).first().map(|range| range.start) else {
            return line;
        };
        let before = &line[..first];
        let Some((cut, _)) = before.char_indices().rev().nth(LEAD) else {
            return line;
        };
        // Starts at a whole word if there is one.
        let start = before[cut..].find(' ').map_or(cut, |space| cut + space + 1);
        format!("…{}", line[start..].trim_start_matches("• "))
    }
}

/// Lower case, one letter at a time, so that a query, a text, and the marks in
/// it always agree. The final form of a sigma and the dot that stays behind
/// from "İ" make no difference.
fn fold(letter: char) -> impl Iterator<Item = char> {
    letter
        .to_lowercase()
        .filter(|letter| *letter != DOT_ABOVE)
        .map(|letter| if letter == 'ς' { 'σ' } else { letter })
}

const DOT_ABOVE: char = '\u{307}';

fn folded(text: &str) -> String {
    let mut lower = String::with_capacity(text.len());
    fold_into(text, &mut lower);
    lower
}

/// Adds the lower case of `text` to `lower`.
fn fold_into(text: &str, lower: &mut String) {
    if text.is_ascii() {
        let start = lower.len();
        lower.push_str(text);
        lower[start..].make_ascii_lowercase();
    } else {
        lower.extend(text.chars().flat_map(fold));
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != DOT_ABOVE)
        .filter(|word| !word.is_empty())
}

fn fit(word: &str, wanted: &str) -> Option<WordFit> {
    if word == wanted {
        Some(WordFit::Whole)
    } else if word.starts_with(wanted) {
        Some(WordFit::Start)
    } else if wanted.chars().nth(1).is_some() && word.contains(wanted) {
        // A single letter is inside almost everything.
        Some(WordFit::Inside)
    } else {
        None
    }
}

impl Conversation {
    /// Messages in the timeline that fit, newest first. Leaves out threads.
    pub fn find(&self, query: &Query) -> Vec<MessageId> {
        let mut lower = String::new();
        let messages = self.messages.iter().rev();
        messages
            .filter(|message| query.fits_message(message, &mut lower))
            .map(|message| message.id)
            .collect()
    }
}

impl Workspace {
    /// Messages and replies that fit, newest first. A filter alone is enough:
    /// with nothing typed it finds everything it lets through.
    pub fn find_messages(&self, query: &Query, filter: MessageFilter) -> Vec<MessagePath> {
        let mut found = self.matching_messages(query, filter);
        found.sort_unstable_by_key(age);
        found.into_iter().map(|(_, path)| path).collect()
    }

    /// The first `limit` of [`Self::find_messages`], and how many there are.
    pub fn newest_messages(
        &self,
        query: &Query,
        filter: MessageFilter,
        limit: usize,
    ) -> (Vec<MessagePath>, usize) {
        let mut found = self.matching_messages(query, filter);
        let count = found.len();
        keep_first(&mut found, limit, age);
        (found.into_iter().map(|(_, path)| path).collect(), count)
    }

    /// In no useful order.
    fn matching_messages(
        &self,
        query: &Query,
        filter: MessageFilter,
    ) -> Vec<(Moment, MessagePath)> {
        if query.is_empty() && !(query.is_blank() && filter.is_active()) {
            return Vec::new();
        }
        let mut lower = String::new();
        let today = self.now().day();
        let mut fits = |message: &Message| {
            filter.author.is_none_or(|author| message.author == author)
                && message.is_said()
                && filter.accepts_day(message.at, today)
                && filter.has.is_none_or(|has| has.is_in(message))
                && (query.is_empty() || query.fits_message(message, &mut lower))
        };
        let mut found = Vec::new();
        for chat in self.visible_conversations() {
            if filter.place.is_some_and(|place| place != chat.id) {
                continue;
            }
            for message in &chat.messages {
                let path = |id, parent| MessagePath {
                    chat: chat.id,
                    parent,
                    id,
                };
                // A reply that is also here is found where it was said.
                if message.said_in.is_none() && fits(message) {
                    found.push((message.at, path(message.id, None)));
                }
                let replies = message.replies.iter().filter(|reply| fits(reply));
                found.extend(replies.map(|reply| (reply.at, path(reply.id, Some(message.id)))));
            }
        }
        found
    }

    /// Channels, people, projects, tasks, documents, and files that fit, at most `limit` of each
    /// kind. The best of a kind comes first. Leaves out the person searching.
    pub fn search(&self, query: &Query, limit: usize) -> Vec<(Hit, Score)> {
        let channels = self
            .visible_conversations()
            .filter(|chat| chat.is_channel() && !chat.is_archived)
            .filter_map(|chat| Some((Hit::Channel(chat.id), query.score(&chat.name)?)));
        let groups = self
            .visible_conversations()
            .filter(|chat| chat.kind == ConversationKind::Group && chat.is_started())
            .filter_map(|chat| Some((Hit::Group(chat.id), self.score(chat, query)?)));
        let members = self
            .members()
            .iter()
            .filter(|member| member.id != self.me())
            .filter_map(|member| Some((Hit::Member(member.id), query.score(&member.name)?)));
        let projects = self
            .projects()
            .into_iter()
            .filter_map(|project| Some((Hit::Project(project.id), query.score(&project.name)?)));

        let mut found = Vec::new();
        found.extend(best(channels.collect(), limit));
        found.extend(best(members.collect(), limit));
        found.extend(best(groups.collect(), limit));
        found.extend(best(projects.collect(), limit));
        found.extend(self.search_tasks(query, limit));
        let docs = self.all_docs().into_iter();
        let docs = docs.filter_map(|doc| Some((Hit::Doc(doc.id), query.score(doc.title())?)));
        found.extend(best(docs.collect(), limit));
        let files = self.files(FileScope::Everywhere).into_iter();
        let files = files.filter_map(|it| {
            let score = query.score(&it.file.name)?;
            Some((Hit::File(it.place, it.file.id), score))
        });
        found.extend(best(files.collect(), limit));
        found
    }

    /// How well a conversation fits. A group is found by the full names of its
    /// people, although it shows only their first names.
    pub fn score(&self, chat: &Conversation, query: &Query) -> Option<Score> {
        if chat.kind != ConversationKind::Group {
            return query.score(&chat.name);
        }
        let people = chat.members.iter().filter(|id| **id != self.me());
        let names = people.filter_map(|id| self.member(*id));
        let names: Vec<_> = names.map(|member| &*member.name).collect();
        query.score(&names.join(" "))
    }

    /// Among equals, open work comes before finished work, and your own before
    /// that of others.
    fn search_tasks(&self, query: &Query, limit: usize) -> Vec<(Hit, Score)> {
        let found = self.score_tasks(query, limit).into_iter();
        found
            .map(|(task, score)| (Hit::Task(task.id), score))
            .collect()
    }

    /// Tasks that fit, the best first, and no more than `limit`.
    pub(crate) fn score_tasks(&self, query: &Query, limit: usize) -> Vec<(&Task, Score)> {
        let mut lower = String::new();
        let mut found: Vec<_> = self
            .tasks()
            .enumerate()
            .filter_map(|(ix, task)| {
                lower.clear();
                fold_into(&task.title, &mut lower);
                for key in task.keys() {
                    lower.push(' ');
                    fold_into(key, &mut lower);
                    // "pg214" has no separator to split on.
                    lower.push(' ');
                    key.split('-').for_each(|part| fold_into(part, &mut lower));
                }
                let score = query.score_folded(&lower)?;
                let rank = (
                    Reverse(score.word),
                    task.status == TaskStatus::Done,
                    !task.is_worked_on_by(self.me()),
                    Reverse(score.is_start),
                    ix,
                );
                Some((rank, (task, score)))
            })
            .collect();
        keep_first(&mut found, limit, |(rank, _)| *rank);
        found.into_iter().map(|(_, found)| found).collect()
    }
}

/// The newest message is the first.
fn age((at, path): &(Moment, MessagePath)) -> Reverse<(Moment, u64)> {
    Reverse((*at, path.id.0))
}

/// Sorts, but only what stays. No two keys may be equal.
fn keep_first<T, K: Ord>(found: &mut Vec<T>, limit: usize, key: impl Fn(&T) -> K) {
    if limit < found.len() {
        found.select_nth_unstable_by_key(limit, &key);
        found.truncate(limit);
    }
    found.sort_unstable_by_key(key);
}

fn best(mut hits: Vec<(Hit, Score)>, limit: usize) -> Vec<(Hit, Score)> {
    hits.sort_by_key(|(_, score)| Reverse(*score));
    hits.truncate(limit);
    hits
}

stored! {
    struct MessageFilter { author, place, days, has }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    #[test]
    fn a_filter_returns_without_what_is_gone() {
        let data = mock::workspace();
        let filter = MessageFilter {
            author: Some(MemberId(3)),
            place: Some(ConversationId(1)),
            days: Some(Days::ThisWeek),
            has: Some(Has::File),
        };
        let again = MessageFilter::from_line(&filter.to_line());
        assert_eq!(again, Some(filter));
        assert_eq!(filter.living(&data), filter);
        let gone = MessageFilter {
            author: Some(MemberId(999)),
            place: Some(ConversationId(999)),
            ..filter
        };
        let rest = MessageFilter {
            author: None,
            place: None,
            ..filter
        };
        assert_eq!(gone.living(&data), rest);
        assert_eq!(MessageFilter::from_line("zz"), None);
    }

    fn tasks(workspace: &Workspace, text: &str) -> Vec<TaskId> {
        workspace
            .search(&Query::new(text), 20)
            .into_iter()
            .filter_map(|(hit, _)| match hit {
                Hit::Task(task) => Some(task),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn whole_words_beat_beginnings_and_beginnings_beat_the_middle() {
        let query = Query::new("uji");
        let whole = query.score("Jadwal uji coba");
        let start = query.score("Jadwal ujian");
        let inside = query.score("Pengujian");

        assert!(whole > start && start > inside && inside.is_some());
        assert_eq!(query.score("Jadwal"), None);
        assert!(query.score("Uji coba") > whole);
    }

    #[test]
    fn the_quick_answer_agrees_with_the_score() {
        let texts = [
            "Jadwal uji coba, blok B",
            "PENGUJIAN ulang",
            "d di gudang",
            "Halo ZOË, İzmir",
            "14.00 – é",
            "",
        ];
        for query in [
            "uji",
            "b",
            "u",
            "coba jadwal",
            "zoë",
            "14",
            "é",
            "zmir",
            "",
            "g",
        ] {
            let query = Query::new(query);
            for text in texts {
                let is_scored = query.score(text).is_some();
                assert_eq!(query.fits(text, &mut String::new()), is_scored, "{text}");
            }
        }
    }

    #[test]
    fn what_is_found_is_what_people_see() {
        let mut workspace = mock::workspace();
        let place = workspace.conversations()[0].id;
        let mut check = |body: &str, wanted: &str, expected: bool| {
            let id = workspace.post(place, body).expect("a message");
            let chat = workspace.conversation(place).expect("the conversation");
            let query = Query::new(wanted);
            assert_eq!(
                chat.find(&query).contains(&id),
                expected,
                "{wanted} in {body}"
            );
            let is_marked = !query.ranges(&plain_text(body)).is_empty();
            assert_eq!(is_marked, expected, "marks of {wanted} in {body}");
        };

        check("pakai `cargo`nya dulu", "cargonya", true);
        check("*Rp*_500_", "rp500", true);
        check("*Rp*_500_", "5", false);
        check("1. satu\n2. dua", "2", true);
        check("01. satu\n02. dua", "01", false);
        check("01. satu\n02. dua", "1", true);
        check("```rust\nlet a = 1;\n```", "rust", false);
        check("ΟΔΟΣ", "οδος", true);
        check("ΟΔΟΣ", "ΟΔΟΣ", true);
        check("İzmir", "izmir", true);
        check("İzmir", "z", false);
        check("I\u{307}zmir", "izmir", true);
    }

    #[test]
    fn signs_alone_find_nothing_even_with_a_filter() {
        let workspace = mock::workspace();
        let filter = MessageFilter {
            place: Some(workspace.conversations()[0].id),
            ..MessageFilter::default()
        };

        assert!(workspace.find_messages(&Query::new("  "), filter).len() > 1);
        for signs in ["👍", "???", "\u{307}"] {
            assert_eq!(workspace.find_messages(&Query::new(signs), filter), []);
        }
    }

    #[test]
    fn every_word_has_to_fit_in_any_order() {
        let query = Query::new("coba jadwal");

        assert!(query.score("Jadwal uji coba").is_some());
        assert_eq!(query.score("Jadwal rapat"), None);
    }

    #[test]
    fn a_short_list_is_the_beginning_of_the_long_one() {
        let mut workspace = mock::workspace();
        mock::add_tasks(&mut workspace, ProjectId(1), 300);
        let all = MessageFilter::default();
        for query in ["t", "ta", "gudang", "pg 12", "pg12", "rani", "nihil"] {
            let query = Query::new(query);
            let long = workspace.score_tasks(&query, usize::MAX);
            let messages = workspace.find_messages(&query, all);
            for limit in [0, 1, 12, 5_000] {
                let ids = |found: &[(&Task, Score)]| -> Vec<TaskId> {
                    found.iter().map(|(task, _)| task.id).collect()
                };
                let short = workspace.score_tasks(&query, limit);
                assert_eq!(ids(&short), ids(&long[..limit.min(long.len())]));

                let (newest, count) = workspace.newest_messages(&query, all, limit);
                assert_eq!(newest, messages[..limit.min(messages.len())]);
                assert_eq!(count, messages.len());
            }
            // The slow way, which says what the order means.
            let mut slow: Vec<_> = workspace
                .tasks()
                .filter_map(|task| {
                    let text = format!("{} {}", task.title, task.searchable_keys());
                    Some((task, query.score(&text)?))
                })
                .collect();
            slow.sort_by_key(|(task, score)| {
                let is_done = task.status == TaskStatus::Done;
                let is_other = !task.is_worked_on_by(workspace.me());
                (
                    Reverse(score.word),
                    is_done,
                    is_other,
                    Reverse(score.is_start),
                )
            });
            assert!(
                long.iter()
                    .map(|it| (it.0.id, it.1))
                    .eq(slow.iter().map(|it| (it.0.id, it.1)))
            );
        }
    }

    #[test]
    fn a_single_letter_only_fits_the_beginning_of_a_word() {
        let query = Query::new("d");

        assert!(query.score("desain").is_some());
        assert_eq!(query.score("gudang"), None);
    }

    #[test]
    fn blank_input_finds_nothing() {
        let workspace = mock::workspace();

        for text in ["", "  ", "#"] {
            assert!(Query::new(text).is_empty());
            assert_eq!(workspace.search(&Query::new(text), 20), Vec::new());
        }
    }

    #[test]
    fn a_task_is_found_by_its_key_however_it_is_typed() {
        let workspace = mock::workspace();
        let task = workspace.tasks().next().expect("a mock task");

        let plain = task.key.replace('-', "").to_lowercase();
        let spaced = task.key.replace('-', " ");
        for text in [&*task.key, &plain, &spaced, &task.number.to_string()] {
            assert_eq!(tasks(&workspace, text).first(), Some(&task.id), "{text}");
        }
    }

    #[test]
    fn finished_tasks_come_after_open_ones() {
        let mut workspace = mock::workspace();
        let before = tasks(&workspace, "gudang");
        assert!(before.len() > 1);

        workspace.set_task_status(before[0], TaskStatus::Done);

        assert_ne!(tasks(&workspace, "gudang")[0], before[0]);
        assert!(tasks(&workspace, "gudang").contains(&before[0]));
    }

    #[test]
    fn how_a_title_begins_matters_less_than_whether_the_task_is_open() {
        let workspace = mock::workspace();

        let found = tasks(&workspace, "label");

        let is_done = |id: &TaskId| {
            workspace
                .task(*id)
                .is_some_and(|task| task.status == TaskStatus::Done)
        };
        assert!(found.iter().any(is_done));
        assert!(found.is_sorted_by_key(is_done));
    }

    #[test]
    fn found_words_are_marked_as_they_were_typed() {
        let marked = |query: &str, text: &str| -> Vec<String> {
            let ranges = Query::new(query).ranges(text);
            ranges.into_iter().map(|range| text[range].into()).collect()
        };

        assert_eq!(marked("uji gudang", "Gudang: PENGUJIAN"), ["Gudang", "UJI"]);
        assert_eq!(marked("d", "dua gudang di D"), ["d", "d", "D"]);
        assert_eq!(marked("gudang dang", "gudang"), ["gudang"]);
        assert_eq!(marked("zoë", "Halo ZOË, İzmir"), ["ZOË"]);
        assert_eq!(marked("zmir", "İzmir"), ["zmir"]);
        assert_eq!(marked("", "apa saja"), Vec::<String>::new());
    }

    #[test]
    fn an_excerpt_shows_the_first_word_found() {
        let body = "Untuk minggu depan, jadwal sif malam mundur satu jam karena ada \
                    *perawatan* listrik";
        let query = Query::new("perawatan");

        let excerpt = query.excerpt(body);

        assert!(excerpt.starts_with('…') && excerpt.ends_with("perawatan listrik"));
        assert!(excerpt.find("perawatan").is_some_and(|at| at < 40));
        assert_eq!(Query::new("minggu").excerpt(body), one_line(body));
        assert_eq!(query.excerpt("tidak ada"), "tidak ada");
        let glued = format!("{}perawatan", "é".repeat(80));
        assert!(query.excerpt(&glued).ends_with("perawatan"));
    }

    fn message(id: u64, author: u64, minute: u32, body: &str) -> Message {
        let at = Moment::new(1, 9, minute);
        Message::new(MessageId(id), MemberId(author), at, body)
    }

    /// Replaces the messages of the first conversation.
    fn with_messages(messages: Vec<Message>) -> (Workspace, ConversationId) {
        let mut workspace = mock::workspace();
        let id = workspace.conversations()[0].id;
        let chat = workspace.conversation_mut(id).expect("a conversation");
        chat.messages = messages;
        (workspace, id)
    }

    #[test]
    fn messages_and_replies_come_newest_first() {
        let mut first = message(9001, 2, 0, "Forklift *zebra* datang");
        first.replies = vec![message(9004, 3, 30, "Zebra yang mana?")];
        let mut gone = message(9003, 2, 20, "zebra");
        gone.is_deleted = true;
        let (workspace, chat) =
            with_messages(vec![first, message(9002, 3, 10, "zebra lagi"), gone]);
        let find = |text: &str, filter| -> Vec<u64> {
            let found = workspace.find_messages(&Query::new(text), filter);
            found.iter().map(|path| path.id.0).collect()
        };
        let all = MessageFilter::default();

        assert_eq!(find("zebra", all), [9004, 9002, 9001]);
        assert_eq!(find("zebra datang", all), [9001]);
        assert_eq!(find("", all), Vec::<u64>::new());

        let by_three = MessageFilter {
            author: Some(MemberId(3)),
            place: Some(chat),
            ..all
        };
        assert_eq!(find("zebra", by_three), [9004, 9002]);
        assert_eq!(find("", by_three), [9004, 9002]);
        let elsewhere = MessageFilter {
            place: Some(ConversationId(2)),
            ..all
        };
        assert_eq!(find("zebra", elsewhere), Vec::<u64>::new());

        let reply = workspace.find_messages(&Query::new("mana"), all)[0];
        assert_eq!(reply.parent, Some(MessageId(9001)));
        let timeline = workspace.conversation(chat).expect("the conversation");
        let found = timeline.find(&Query::new("zebra"));
        assert_eq!(found, [MessageId(9002), MessageId(9001)]);
        assert_eq!(timeline.find(&Query::default()), Vec::new());
    }

    #[test]
    fn a_word_nobody_can_see_is_not_found() {
        let (workspace, chat) =
            with_messages(vec![message(9001, 2, 0, "```rust\nlet jumlah = 14;\n```")]);
        let chat = workspace.conversation(chat).expect("the conversation");

        assert_eq!(chat.find(&Query::new("rust")), Vec::new());
        assert_eq!(chat.find(&Query::new("jumlah")).len(), 1);
    }

    #[test]
    fn results_leave_out_the_person_searching_and_respect_the_limit() {
        let workspace = mock::workspace();
        let me = workspace.member(workspace.me()).expect("the user");

        let hits = workspace.search(&Query::new(&me.name), 20);
        assert!(!hits.iter().any(|(hit, _)| *hit == Hit::Member(me.id)));

        let hits = workspace.search(&Query::new("a"), 2);
        let people = hits.iter().filter(|(hit, _)| matches!(hit, Hit::Member(_)));
        assert!(people.count() <= 2);
    }
}
