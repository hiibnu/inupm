//! What a document is made of. It has the marks of a message, and on top of
//! them headings (`# `), boxes to tick (`- [ ] `), and quotes (`> `). Every line
//! is a block of its own, so people can point at one.

use std::{collections::HashMap, ops::Range};

/// Characters that a server takes in a text and in a comment.
pub use inupm_protocol::limits::{COMMENT, DOC};

use crate::markup::{Bullet, Look, code_blocks, inline, list_prefix};

const DEEPEST_LEVEL: u8 = 3;
/// Smaller headings would look like text.
const SMALLEST_HEADING: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    /// From 1, the largest, to 3.
    Heading(u8),
    Paragraph,
    Item {
        bullet: Bullet,
        level: u8,
    },
    Check {
        is_done: bool,
        level: u8,
    },
    Quote,
    Code,
}

/// One line of a document, or a whole block of code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    /// Without its marks.
    pub text: String,
    /// In order and without overlap. Plain text has none.
    pub looks: Vec<(Range<usize>, Look)>,
    /// Where it stands in the source, without the line break after it.
    pub source: Range<usize>,
    /// Whether an empty line comes before it.
    pub is_apart: bool,
}

fn level(indent: usize) -> u8 {
    let level = u8::try_from(indent / 2).unwrap_or(DEEPEST_LEVEL);
    level.min(DEEPEST_LEVEL)
}

/// A box in front of a text, and whether it is ticked.
fn checkbox(text: &str) -> Option<(bool, &str)> {
    let boxes = [("[ ]", false), ("[]", false), ("[x]", true), ("[X]", true)];
    boxes.into_iter().find_map(|(mark, is_done)| {
        let rest = text.strip_prefix(mark)?;
        rest.starts_with(' ').then(|| (is_done, rest.trim_start()))
    })
}

/// What a line is, and its text.
fn classify(line: &str) -> (PartKind, &str) {
    let marks = line.bytes().take_while(|byte| *byte == b'#').count();
    if (1..=SMALLEST_HEADING).contains(&marks)
        && let Some(text) = line[marks..].strip_prefix(' ')
        && !text.trim().is_empty()
    {
        let size = u8::try_from(marks).unwrap_or(1);
        return (PartKind::Heading(size), text);
    }
    if let Some(text) = line.strip_prefix('>') {
        return (PartKind::Quote, text);
    }
    if let Some(prefix) = list_prefix(line).filter(|prefix| prefix.len < line.len()) {
        let (text, level) = (&line[prefix.len..], level(prefix.indent));
        if let (Bullet::Dot, Some((is_done, text))) = (prefix.bullet, checkbox(text)) {
            return (PartKind::Check { is_done, level }, text);
        }
        let bullet = prefix.bullet;
        return (PartKind::Item { bullet, level }, text);
    }
    (PartKind::Paragraph, line)
}

/// Splits a document into its parts. An empty one has none.
pub fn parts(body: &str) -> Vec<Part> {
    let mut codes = code_blocks(body).into_iter().peekable();
    let mut parts = Vec::new();
    let mut is_apart = false;
    let mut at = 0;
    while at < body.len() {
        if let Some((whole, code)) = codes.next_if(|(whole, _)| whole.start == at) {
            at = whole.end + 1;
            parts.push(Part {
                kind: PartKind::Code,
                text: body[code].to_owned(),
                looks: Vec::new(),
                source: whole,
                is_apart,
            });
            is_apart = false;
            continue;
        }
        let end = body[at..]
            .find('\n')
            .map_or(body.len(), |length| at + length);
        let line = &body[at..end];
        if line.trim().is_empty() {
            is_apart = true;
        } else {
            let (kind, text) = classify(line);
            let (text, looks) = inline(text.trim());
            parts.push(Part {
                kind,
                text,
                looks,
                source: at..end,
                is_apart,
            });
            is_apart = false;
        }
        at = end + 1;
    }
    parts
}

/// The document after the box of one part was ticked or cleared.
pub fn toggle_check(body: &str, part: &Part) -> Option<String> {
    let PartKind::Check { is_done, .. } = part.kind else {
        return None;
    };
    let line = body.get(part.source.clone())?;
    let start = part.source.start + line.find('[')?;
    let end = part.source.start + line.find(']')? + 1;
    let mark = if is_done { "[ ]" } else { "[x]" };
    Some(format!("{}{mark}{}", &body[..start], &body[end..]))
}

/// Everything there is to read, one part to a line.
pub fn page_text(body: &str) -> String {
    let parts = parts(body).into_iter().map(|part| part.text);
    parts.collect::<Vec<_>>().join("\n")
}

/// Where a part of a text is after the text changed, if it is still there.
pub fn follow_part(before: &str, after: &str, part: usize) -> Option<usize> {
    let texts = |body: &str| -> Vec<String> {
        let parts = parts(body).into_iter();
        parts.map(|part| part.text).collect()
    };
    let places = follow(&texts(before), &texts(after));
    places.get(part).copied().flatten()
}

/// How the parts of a new text continue those of the old one: for each old
/// part, its place in the new text if it is still there.
pub fn follow<T: AsRef<str> + PartialEq>(old: &[T], new: &[T]) -> Vec<Option<usize>> {
    let same = |pair: &(&T, &T)| pair.0 == pair.1;
    let start = old.iter().zip(new).take_while(same).count();
    let (rest_old, rest_new) = (&old[start..], &new[start..]);
    let end = rest_old.iter().rev().zip(rest_new.iter().rev());
    let end = end.take_while(same).count();
    let (old_end, new_end) = (old.len() - end, new.len() - end);
    let changed = &new[start..new_end];
    let is_even = old_end - start == changed.len();
    // A document can have tens of thousands of lines.
    let mut first = HashMap::new();
    for (ix, text) in changed.iter().enumerate() {
        first.entry(text.as_ref()).or_insert(ix);
    }
    (0..old.len())
        .map(|ix| {
            if ix < start {
                return Some(ix);
            }
            if ix >= old_end {
                return Some(ix - old_end + new_end);
            }
            // Moved, or changed where it stood.
            let moved = first.get(old[ix].as_ref()).copied();
            let begins_alike = |text: &&T| {
                let word = |text: &str| text.split_whitespace().next().map(str::to_owned);
                is_even || word(text.as_ref()) == word(old[ix].as_ref())
            };
            let stayed = changed.get(ix - start).filter(begins_alike);
            let place = moved.or(stayed.map(|_| ix - start))?;
            Some(start + place)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(body: &str) -> Vec<(PartKind, String)> {
        let parts = parts(body).into_iter();
        parts.map(|part| (part.kind, part.text)).collect()
    }

    #[test]
    fn every_line_is_a_part() {
        let body = "# Rencana\n\nHalo *semua*\n- satu\n  - [x] dua\n1. tiga\n> kata\n```\nx = 1\n\ny\n```\nakhir";
        let item = |bullet, level| PartKind::Item { bullet, level };
        let check = PartKind::Check {
            is_done: true,
            level: 1,
        };
        assert_eq!(
            kinds(body),
            [
                (PartKind::Heading(1), "Rencana".into()),
                (PartKind::Paragraph, "Halo semua".into()),
                (item(Bullet::Dot, 0), "satu".into()),
                (check, "dua".into()),
                (item(Bullet::Number(1), 0), "tiga".into()),
                (PartKind::Quote, "kata".into()),
                (PartKind::Code, "x = 1\n\ny".into()),
                (PartKind::Paragraph, "akhir".into()),
            ]
        );
        let parts = parts(body);
        assert!(parts[1].is_apart && !parts[2].is_apart);
        assert_eq!(&body[parts[3].source.clone()], "  - [x] dua");
        assert_eq!(&body[parts[7].source.clone()], "akhir");
    }

    #[test]
    fn marks_without_a_text_are_ordinary_text() {
        for body in ["#", "# ", "#kanal", "#### kecil", "[ ] lepas"] {
            assert_eq!(kinds(body)[0].0, PartKind::Paragraph, "{body}");
        }
        assert_eq!(kinds(" \n\n"), []);
    }

    #[test]
    fn a_box_is_ticked_where_it_stands() {
        let body = "Awal\n- [ ] satu [ ]\n* [x] dua";
        let parts = parts(body);
        assert_eq!(toggle_check(body, &parts[0]), None);
        let ticked = toggle_check(body, &parts[1]).expect("a box");
        assert_eq!(ticked, "Awal\n- [x] satu [ ]\n* [x] dua");
        let cleared = toggle_check(body, &parts[2]).expect("a box");
        assert_eq!(cleared, "Awal\n- [ ] satu [ ]\n* [ ] dua");
    }

    #[test]
    fn a_part_is_followed_through_changes() {
        let old = ["a", "b lama", "c"];
        assert_eq!(
            follow(&old, &["baru", "a", "b lama", "c"]),
            [Some(1), Some(2), Some(3)]
        );
        assert_eq!(
            follow(&old, &["a", "b baru", "c"]),
            [Some(0), Some(1), Some(2)]
        );
        assert_eq!(follow(&old, &["a", "c"]), [Some(0), None, Some(1)]);
        // Split in two, the first half goes on.
        assert_eq!(
            follow(&old, &["a", "b", "lama", "c"]),
            [Some(0), Some(1), Some(3)]
        );
        assert_eq!(follow(&old, &[] as &[&str]), [None, None, None]);
    }

    #[test]
    fn long_texts_are_followed_quickly() {
        let lines = |ending: &str| -> Vec<_> {
            let lines = (0..50_000).map(|ix| format!("{ix} {ending}"));
            lines.collect()
        };
        let (mut old, mut new) = (lines("lama"), lines("baru"));
        old.insert(1, "tetap".into());
        new.push("tetap".into());
        new.push("akhir".into());
        let begun = std::time::Instant::now();
        assert_eq!(follow(&old, &new)[1], Some(50_000));
        assert!(begun.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn a_line_full_of_marks_is_read_quickly() {
        let begun = std::time::Instant::now();
        parts(&"*'_'".repeat(DOC / 4));
        assert!(begun.elapsed() < std::time::Duration::from_secs(1));
    }
}
