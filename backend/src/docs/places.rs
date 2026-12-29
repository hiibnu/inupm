//! Which line of a document a comment is about, while the text changes.

use std::collections::HashMap;

use inupm_domain::page::{follow, parts};
use inupm_protocol::limits;
use sqlx::FromRow;

/// What a comment remembers of its line.
#[derive(Clone, Debug, PartialEq, Eq, FromRow)]
pub struct Mark {
    pub id: i64,
    pub passage: String,
    pub part: Option<i32>,
    pub is_living: bool,
}

/// As much of a line as a comment keeps.
pub fn cut(text: &str) -> &str {
    let end = text.char_indices().nth(limits::PASSAGE);
    end.map_or(text, |(end, _)| &text[..end])
}

/// What each line of a text says, without its marks.
pub fn lines(body: &str) -> Vec<String> {
    parts(body).into_iter().map(|it| it.text).collect()
}

/// The marks that are different after the text changed.
pub fn moved(before: &str, after: &str, marks: Vec<Mark>) -> Vec<Mark> {
    let (old, new) = (lines(before), lines(after));
    let place = |ix: usize| i32::try_from(ix).ok();
    let places = if marks.iter().any(|it| it.part.is_some()) {
        follow(&old, &new)
    } else {
        Vec::new()
    };
    let mut said = HashMap::new();
    for (ix, text) in new.iter().enumerate() {
        said.entry(cut(text)).or_insert(ix);
    }
    let changed = marks.into_iter().filter_map(|mark| {
        let was = mark.part.and_then(|it| usize::try_from(it).ok());
        let next = match was {
            Some(ix) => match places.get(ix).copied().flatten() {
                Some(ix) => Mark {
                    part: place(ix),
                    ..mark.clone()
                },
                None => Mark {
                    part: None,
                    passage: old.get(ix).map_or(&*mark.passage, |it| cut(it)).to_owned(),
                    ..mark.clone()
                },
            },
            // It may have come back.
            None => Mark {
                part: said.get(&*mark.passage).copied().and_then(place),
                ..mark.clone()
            },
        };
        (next != mark).then_some(next)
    });
    changed.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(id: i64, passage: &str, part: Option<i32>) -> Mark {
        Mark {
            id,
            passage: passage.to_owned(),
            part,
            is_living: true,
        }
    }

    #[test]
    fn a_comment_goes_with_its_line() {
        let marks = vec![mark(1, "satu", Some(0)), mark(2, "dulu", Some(2))];
        let after = "nol\nsatu\n";
        // The first moved, the second went with what it said last.
        assert_eq!(
            moved("satu\ndua\ntiga lagi", after, marks),
            [mark(1, "satu", Some(1)), mark(2, "tiga lagi", None)]
        );
        // The second came back, the first stands where it was.
        let marks = vec![mark(1, "satu", Some(1)), mark(2, "tiga lagi", None)];
        assert_eq!(
            moved(after, "nol\nsatu\n- tiga lagi", marks),
            [mark(2, "tiga lagi", Some(2))]
        );
    }

    #[test]
    fn a_long_line_is_found_by_its_beginning() {
        let long = "a".repeat(limits::PASSAGE + 5);
        let gone = moved(&long, "", vec![mark(1, "", Some(0))]);
        assert_eq!(gone, [mark(1, cut(&long), None)]);
        assert_eq!(gone[0].passage.len(), limits::PASSAGE);
        assert_eq!(moved("", &long, gone), [mark(1, cut(&long), Some(0))]);
    }
}
