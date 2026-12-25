//! The lines of a session about filters, scroll positions, and windows. Every
//! `read` answers `None` to what makes no sense.

use inupm_domain::{ConversationId, DocId, MessageFilter, TaskId, ViewId, ViewSetup};
use inupm_inbox::Filter;
use inupm_search::SearchKind;
use inupm_tasks::Scope;
use inupm_ui::Sight;

use super::{read_id, read_place, read_scope, write_place, write_scope};
use crate::shell::{
    Place, Subject,
    returning::{Look, Search},
};

/// Words that someone searches for are short. Anything longer was pasted by
/// mistake, and the file stays small without it.
const LONGEST: usize = 200;

const FILTERS: [(&str, Filter); 4] = [
    ("all", Filter::All),
    ("mentions", Filter::Mentions),
    ("tasks", Filter::Tasks),
    ("later", Filter::Later),
];

const KINDS: [(&str, SearchKind); 5] = [
    ("messages", SearchKind::Messages),
    ("files", SearchKind::Files),
    ("docs", SearchKind::Docs),
    ("comments", SearchKind::Comments),
    ("goals", SearchKind::Goals),
];

fn code_of<T: PartialEq>(all: &[(&'static str, T)], value: &T) -> Option<&'static str> {
    let known = all.iter().find(|(_, it)| it == value);
    known.map(|(code, _)| *code)
}

fn value_of<T: Copy>(all: &[(&'static str, T)], code: &str) -> Option<T> {
    let known = all.iter().find(|(it, _)| *it == code);
    known.map(|(_, value)| *value)
}

fn is_short(words: &str) -> bool {
    words.chars().nth(LONGEST).is_none()
}

pub fn write_filter(filter: Filter) -> Option<String> {
    let code = code_of(&FILTERS, &filter).filter(|_| filter != Filter::All);
    code.map(ToOwned::to_owned)
}

pub fn read_filter(code: &str) -> Option<Filter> {
    value_of(&FILTERS, code)
}

/// The words come last, because they may contain spaces.
pub fn write_search(search: &Search) -> Option<String> {
    let kind = code_of(&KINDS, &search.kind)?;
    let words = search.words.replace(char::is_control, " ");
    let words = if is_short(&words) { &*words } else { "" };
    Some(format!("{kind} {} {words}", search.filter.to_line()))
}

pub fn read_search(value: &str) -> Option<Search> {
    let mut parts = value.splitn(3, ' ');
    let kind = value_of(&KINDS, parts.next()?)?;
    let filter = MessageFilter::from_line(parts.next()?)?;
    let words = parts.next().filter(|words| is_short(words));
    Some(Search {
        kind,
        filter,
        words: words.unwrap_or_default().to_owned(),
    })
}

pub fn write_look(scope: Scope, (setup, view): &Look) -> String {
    let view = view.map_or_else(|| "-".to_owned(), |view| view.0.to_string());
    let line = if is_short(&setup.filter.query) {
        setup.to_line()
    } else {
        setup.kept().to_line()
    };
    format!("{view} {line} {}", write_scope(scope))
}

pub fn read_look(words: &[&str]) -> Option<(Scope, Look)> {
    let [view, line, scope @ ..] = words else {
        return None;
    };
    let view = match *view {
        "-" => None,
        id => Some(ViewId(id.parse().ok()?)),
    };
    let setup = ViewSetup::from_line(line).filter(|setup| is_short(&setup.filter.query))?;
    Some((read_scope(scope)?, (setup, view)))
}

pub fn write_sight(sight: &Sight) -> String {
    let Sight {
        part,
        id,
        row,
        past,
    } = sight;
    format!("{part} {id} {row} {past:.1}")
}

pub fn read_sight(words: &[&str]) -> Option<Sight> {
    let [part, id, row, pixels] = words else {
        return None;
    };
    let pixels: f32 = pixels.parse().ok()?;
    // Also nothing that is no number.
    (pixels.abs() < 1_000_000.).then_some(Sight {
        part: part.parse().ok()?,
        id: id.parse().ok()?,
        row: row.parse().ok()?,
        past: pixels,
    })
}

/// One line for each. A place without words has none.
pub fn write_sights(place: Place, sights: &[Sight]) -> Vec<String> {
    let Some(place) = write_place(place) else {
        return Vec::new();
    };
    let lines = sights.iter().map(write_sight);
    lines.map(|line| format!("{line} {place}")).collect()
}

pub fn read_place_sight(words: &[&str]) -> Option<(Place, Sight)> {
    let (sight, place) = words.split_at_checked(4)?;
    Some((read_place(place)?, read_sight(sight)?))
}

pub fn write_subject(subject: Subject) -> String {
    match subject {
        Subject::Conversation(id) => format!("conversation {}", id.0),
        Subject::Task(id) => format!("task {}", id.0),
        Subject::Doc(id) => format!("doc {}", id.0),
    }
}

pub fn read_subject(words: &[&str]) -> Option<Subject> {
    let (kind, rest) = words.split_first()?;
    let id = read_id(rest)?;
    match *kind {
        "conversation" => Some(Subject::Conversation(ConversationId(id))),
        "task" => Some(Subject::Task(TaskId(id))),
        "doc" => Some(Subject::Doc(DocId(id))),
        _ => None,
    }
}
