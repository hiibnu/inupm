//! The lines of a session about filters, scroll positions, and windows. Every
//! `read` answers `None` to what makes no sense.

use gpui_kit::px;
use inupm_domain::{
    ApprovalId, ConversationId, DocId, GoalId, MeetingId, MemberId, MessageFilter, MessageId,
    RuleId, TaskId, ViewId, ViewSetup,
};
use inupm_inbox::Filter;
use inupm_search::SearchKind;
use inupm_tasks::Scope;
use inupm_ui::{Chosen, Depth, Sight, code_of, value_of};

use super::{read_id, read_place, read_scope, write_place, write_scope};
use crate::shell::{
    Place, Subject,
    kept_panel::{About, KeptPanel},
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

/// The choices come first, because only they have a colon.
pub fn write_page(place: Place, chosen: &Chosen) -> Option<String> {
    let place = write_place(place)?;
    let mut words = chosen.to_words();
    words.push(place);
    Some(words.join(" "))
}

pub fn read_page(words: &[&str]) -> Option<(Place, Chosen)> {
    let end = words.iter().position(|word| !word.contains(':'))?;
    let (choices, place) = words.split_at(end);
    let chosen = Chosen::from_words(choices);
    let place = read_place(place).filter(|_| !chosen.is_empty())?;
    Some((place, chosen))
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

pub fn write_panel(about: About) -> String {
    match about {
        About::Thread(chat, message) => format!("thread {} {}", chat.0, message.0),
        About::Task(id) => format!("task {}", id.0),
        About::Person(id) => format!("person {}", id.0),
        About::Approval(id) => format!("approval {}", id.0),
        About::Goal(id) => format!("goal {}", id.0),
        About::Meeting(id) => format!("meeting {}", id.0),
        About::Rule(id) => format!("rule {}", id.0),
        About::Conversation(id) => format!("details {}", id.0),
    }
}

/// At the top, until [`read_depth`] says more.
pub fn read_panel(words: &[&str]) -> Option<KeptPanel> {
    let (kind, rest) = words.split_first()?;
    let id = read_id(rest)?;
    let about = match *kind {
        "thread" => About::Thread(ConversationId(id), MessageId(read_id(&rest[1..])?)),
        "task" => About::Task(TaskId(id)),
        "person" => About::Person(MemberId(id)),
        "approval" => About::Approval(ApprovalId(id)),
        "goal" => About::Goal(GoalId(id)),
        "meeting" => About::Meeting(MeetingId(id)),
        "rule" => About::Rule(RuleId(id)),
        "details" => About::Conversation(ConversationId(id)),
        _ => return None,
    };
    let depth = Depth::Past(px(0.));
    Some(KeptPanel { about, depth })
}

/// Nothing for the top.
pub fn write_depth(depth: Depth) -> Option<String> {
    match depth {
        Depth::End => Some("end".to_owned()),
        Depth::Past(past) => (!depth.is_start()).then(|| format!("{:.1}", past.as_f32())),
    }
}

/// Tells how far down the panel was that the line before named.
pub fn read_depth(value: &str, panel: &mut Option<KeptPanel>) {
    let depth = match value {
        "end" => Some(Depth::End),
        // Also nothing that is no number.
        past => past
            .parse::<f32>()
            .ok()
            .filter(|past| (0. ..1_000_000.).contains(past))
            .map(|past| Depth::Past(px(past))),
    };
    if let (Some(panel), Some(depth)) = (panel, depth) {
        panel.depth = depth;
    }
}
