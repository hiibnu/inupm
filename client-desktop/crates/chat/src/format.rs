//! What a formatting command does to the text of a field.

use std::ops::Range;

use inupm_domain::markup::{Bullet, Pair, code_blocks, list_prefix, pairs};

const FENCE: &str = "```";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Struck,
    Code,
    Bullets,
    Numbers,
}

/// Text to put in place of a range, and what is selected afterwards.
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

/// Adds a format to the selection, or takes it away if it is there.
pub fn apply(text: &str, selection: Range<usize>, format: Format) -> Change {
    let blocks = code_blocks(text);
    if let Some((block, code)) = blocks
        .into_iter()
        .find(|(block, _)| contains(block, &selection))
    {
        // Other formats would only add characters to the code.
        return if format == Format::Code {
            replaced(block, text[code].to_owned())
        } else {
            unchanged(text, selection)
        };
    }
    let mark = match format {
        Format::Bold => '*',
        Format::Italic => '_',
        Format::Struck => '~',
        Format::Code => '`',
        Format::Bullets => return list(text, &selection, false),
        Format::Numbers => return list(text, &selection, true),
    };
    let selected = &text[selection.clone()];
    if selected.trim().is_empty() {
        return start(text, selection.end, mark);
    }
    // Marks only work right next to the words.
    let from = selection.start + (selected.len() - selected.trim_start().len());
    let range = from..from + selected.trim().len();
    if text[range.clone()].contains('\n') {
        return if format == Format::Code {
            fence(text, &range)
        } else {
            wrap_lines(text, &range, mark)
        };
    }
    let line = whole_lines(text, &range);
    let words = line.start + prefix_len(&text[line.clone()]);
    // The bullet stays a bullet.
    let range = range.start.max(words)..range.end.max(words);
    if range.is_empty() {
        return start(text, range.end, mark);
    }
    let change = wrap(
        &text[words..line.end],
        range.start - words..range.end - words,
        mark,
    );
    let shift = |range: Range<usize>| range.start + words..range.end + words;
    Change {
        range: shift(change.range),
        text: change.text,
        selection: shift(change.selection),
    }
}

fn prefix_len(line: &str) -> usize {
    list_prefix(line).map_or(0, |prefix| prefix.len)
}

/// Without a selection the next words get the format. Used again, it ends.
fn start(text: &str, caret: usize, mark: char) -> Change {
    let is_mark = |it: char| matches!(it, '*' | '_' | '~' | '`');
    let (before, after) = text.split_at(caret);
    // Several formats may end here. All marks are one byte long.
    let ends = &after[..after.len() - after.trim_start_matches(is_mark).len()];
    let Some(place) = ends.find(mark) else {
        let inside = caret + mark.len_utf8();
        return Change {
            range: caret..caret,
            text: format!("{mark}{mark}"),
            selection: inside..inside,
        };
    };
    let starts = before.chars().rev();
    let is_empty = starts.take(ends.len()).eq(ends.chars());
    if !is_empty {
        let end = caret + place + 1;
        return Change {
            range: caret..caret,
            text: String::new(),
            selection: end..end,
        };
    }
    let range = caret - place - 1..caret + place + 1;
    let inner = &text[range.start + 1..range.end - 1];
    Change {
        selection: caret - 1..caret - 1,
        text: inner.to_owned(),
        range,
    }
}

/// Works on one line without its bullet.
fn wrap(line: &str, range: Range<usize>, mark: char) -> Change {
    let is_word = |character: char| character.is_alphanumeric();
    let mut range = range;
    // Part of a word cannot carry a format, so the whole word does.
    if line[range.clone()].starts_with(is_word) {
        range.start = line[..range.start].trim_end_matches(is_word).len();
    }
    if line[range.clone()].ends_with(is_word) {
        let rest = &line[range.end..];
        range.end += rest.len() - rest.trim_start_matches(is_word).len();
    }
    let pairs = pairs(line);
    if let Some(pair) = pairs
        .iter()
        .find(|pair| pair.mark == mark && contains(&pair.range, &range))
    {
        let inner = pair.range.start + pair.width..pair.range.end - pair.width;
        let place = |at: usize| at.clamp(inner.start, inner.end) - pair.width;
        return Change {
            selection: place(range.start)..place(range.end),
            text: line[inner.clone()].to_owned(),
            range: pair.range.clone(),
        };
    }
    let is_not_space = |character: char| !character.is_whitespace();
    let word = line[..range.start].trim_end_matches(is_not_space).len()
        ..line.len() - line[range.end..].trim_start_matches(is_not_space).len();
    // Next to some characters a mark means nothing. Then the format needs
    // everything up to the next space.
    for range in [range.clone(), word] {
        let range = around_pairs(range, &pairs, mark);
        let inside = without(line, &range, &pairs, mark);
        let text = format!("{mark}{inside}{mark}");
        let whole = range.start..range.start + text.len();
        let result = format!("{}{text}{}", &line[..range.start], &line[range.end..]);
        if is_marked(&result, &whole, mark) {
            let start = range.start + mark.len_utf8();
            return Change {
                selection: start..start + inside.len(),
                text,
                range,
            };
        }
    }
    unchanged(line, range)
}

fn is_marked(line: &str, whole: &Range<usize>, mark: char) -> bool {
    let pairs = pairs(line);
    pairs
        .iter()
        .any(|pair| pair.mark == mark && pair.range == *whole)
}

fn unchanged(text: &str, range: Range<usize>) -> Change {
    Change {
        text: text[range.clone()].to_owned(),
        selection: range.clone(),
        range,
    }
}

fn contains(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

/// Marks must not cross others, so the range grows over those it cuts.
fn around_pairs(range: Range<usize>, pairs: &[Pair], mark: char) -> Range<usize> {
    let mut range = range;
    loop {
        let cut = pairs.iter().find(|pair| {
            let inner = pair.range.start + pair.width..pair.range.end - pair.width;
            let is_apart = range.end <= pair.range.start || pair.range.end <= range.start;
            // Marks inside code would only be characters.
            let is_inside = contains(&inner, &range) && pair.mark != '`';
            !(is_apart || is_inside || contains(&range, &pair.range))
        });
        let Some(pair) = cut else {
            break range;
        };
        debug_assert!(pair.mark != mark || !contains(&pair.range, &range));
        range = range.start.min(pair.range.start)..range.end.max(pair.range.end);
    }
}

/// The text of a range without the marks of one kind.
fn without(line: &str, range: &Range<usize>, pairs: &[Pair], mark: char) -> String {
    let mut marks: Vec<_> = pairs
        .iter()
        .filter(|pair| pair.mark == mark && contains(range, &pair.range))
        .flat_map(|pair| {
            let Range { start, end } = pair.range;
            [start..start + pair.width, end - pair.width..end]
        })
        .collect();
    marks.sort_unstable_by_key(|mark| mark.start);
    let mut text = String::with_capacity(range.len());
    let mut at = range.start;
    for mark in marks {
        text.push_str(&line[at..mark.start]);
        at = mark.end;
    }
    text.push_str(&line[at..range.end]);
    text
}

/// Marks do not reach across lines, so each line gets its own.
fn wrap_lines(text: &str, range: &Range<usize>, mark: char) -> Change {
    let range = whole_lines(text, range);
    let is_wrapped = |words: &str| is_marked(words, &(0..words.len()), mark);
    let lines = || {
        lines_of(text, &range).map(|(line, is_code)| {
            let (prefix, words) = line.split_at(prefix_len(line));
            // Code keeps every character.
            (line, prefix, if is_code { "" } else { words.trim() })
        })
    };
    let has_all = lines()
        .filter(|(_, _, words)| !words.is_empty())
        .all(|(_, _, words)| is_wrapped(words));
    let changed: Vec<_> = lines()
        .map(|(line, prefix, words)| {
            if words.is_empty() || (!has_all && is_wrapped(words)) {
                return line.to_owned();
            }
            format!("{prefix}{}", wrap(words, 0..words.len(), mark).text)
        })
        .collect();
    replaced(range, changed.join("\n"))
}

fn fence(text: &str, range: &Range<usize>) -> Change {
    let range = whole_lines(text, range);
    if lines_of(text, &range).any(|(_, is_code)| is_code) {
        return unchanged(text, range);
    }
    let lines = &text[range.clone()];
    let text = format!("{FENCE}\n{lines}\n{FENCE}");
    replaced(range, text)
}

fn list(text: &str, selection: &Range<usize>, is_numbered: bool) -> Change {
    let range = whole_lines(text, selection);
    let is_single = !text[range.clone()].contains('\n');
    let fits = |bullet| matches!(bullet, Bullet::Number(_)) == is_numbered;
    let lines = || {
        lines_of(text, &range)
            .map(|(line, is_code)| (line, is_code || (!is_single && line.trim().is_empty())))
    };
    let has_all = lines()
        .filter(|(_, is_kept)| !is_kept)
        .all(|(line, _)| list_prefix(line).is_some_and(|prefix| fits(prefix.bullet)));
    // The last number of each level that is still open.
    let mut numbers: Vec<(usize, usize)> = Vec::new();
    let changed: Vec<_> = lines()
        .map(|(line, is_kept)| {
            if is_kept {
                return line.to_owned();
            }
            let prefix = list_prefix(line);
            let spaces = line.len() - line.trim_start().len();
            let words = &line[prefix.map_or(spaces, |prefix| prefix.len)..];
            let indent = &line[..prefix.map_or(spaces, |prefix| prefix.indent)];
            numbers.retain(|(level, _)| *level <= indent.len());
            let number = match numbers.last_mut() {
                Some((level, number)) if *level == indent.len() => {
                    *number += 1;
                    *number
                }
                _ => {
                    numbers.push((indent.len(), 1));
                    1
                }
            };
            match (has_all, is_numbered) {
                (true, _) => format!("{indent}{words}"),
                (false, true) => format!("{indent}{number}. {words}"),
                (false, false) => format!("{indent}- {words}"),
            }
        })
        .collect();
    let mut change = replaced(range, changed.join("\n"));
    if selection.is_empty() {
        // The caret stays between the same characters, or goes to the words.
        let line = &text[change.range.clone()];
        let words = line.trim_start().len().min(line.len() - prefix_len(line));
        let after = change.range.end - selection.start;
        let caret = change.selection.end - after.min(words);
        change.selection = caret..caret;
    }
    change
}

fn replaced(range: Range<usize>, text: String) -> Change {
    Change {
        selection: range.start..range.start + text.len(),
        range,
        text,
    }
}

/// The lines of a range, and whether each is part of a block of code.
fn lines_of<'a>(text: &'a str, range: &Range<usize>) -> impl Iterator<Item = (&'a str, bool)> {
    let blocks = code_blocks(text);
    let mut at = range.start;
    text[range.clone()].split('\n').map(move |line| {
        let start = at;
        at += line.len() + 1;
        let is_code = blocks
            .iter()
            .any(|(block, _)| block.start <= start && start < block.end);
        (line, is_code)
    })
}

/// Every line that the range touches. A selection that ends at the start of a
/// line does not touch it.
fn whole_lines(text: &str, range: &Range<usize>) -> Range<usize> {
    let start = text[..range.start].rfind('\n').map_or(0, |ix| ix + 1);
    let last = if range.is_empty() || !text[..range.end].ends_with('\n') {
        range.end
    } else {
        range.end - 1
    };
    let end = text[last..]
        .find('\n')
        .map_or(text.len(), |length| last + length);
    start..end.max(start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use inupm_domain::markup::plain_text;

    /// Runs a command. `[` and `]` show the selection, `|` the caret.
    fn run(marked: &str, format: Format) -> String {
        let text = marked.replace(['[', ']', '|'], "");
        let caret = marked.find('|');
        let start = caret.or_else(|| marked.find('[')).expect("a selection");
        let end = caret.unwrap_or_else(|| marked.find(']').expect("its end") - 1);
        let change = apply(&text, start..end, format);
        let mut result = text;
        result.replace_range(change.range, &change.text);
        if change.selection.is_empty() {
            result.insert(change.selection.start, '|');
        } else {
            result.insert(change.selection.end, ']');
            result.insert(change.selection.start, '[');
        }
        result
    }

    #[test]
    fn a_word_gets_a_mark_and_loses_it_again() {
        assert_eq!(run("baca [dulu] ya", Format::Bold), "baca *[dulu]* ya");
        assert_eq!(run("baca *[dulu]* ya", Format::Bold), "baca [dulu] ya");
        assert_eq!(run("baca [*dulu*] ya", Format::Bold), "baca [dulu] ya");
        assert_eq!(run("baca[ dulu ]ya", Format::Italic), "baca _[dulu]_ ya");
        assert_eq!(run("me[nung]gu", Format::Struck), "~[menunggu]~");
        assert_eq!(run("[a b]", Format::Code), "`[a b]`");
    }

    #[test]
    fn formats_inside_each_other_can_be_taken_away() {
        assert_eq!(run("*_[dulu]_*", Format::Bold), "_[dulu]_");
        assert_eq!(run("*[penting] sekali*", Format::Bold), "[penting] sekali");
        assert_eq!(run("*[teb]al*", Format::Bold), "[tebal]");
        assert_eq!(run("[*a* dan *b*]", Format::Bold), "*[a dan b]*");
        assert_eq!(
            run("_satu [dua_ tiga]", Format::Bold),
            "*[_satu dua_ tiga]*"
        );
        assert_eq!(run("pakai `a [b] c`", Format::Bold), "pakai *[`a b c`]*");
        assert_eq!(run("[- satu]", Format::Bold), "- *[satu]*");
        assert_eq!(run("[- ]", Format::Bold), "- *|*");
        assert_eq!(run("[*a* x\n*b*]", Format::Bold), "[*a x*\n*b*]");
    }

    #[test]
    fn marks_that_would_mean_nothing_are_not_added() {
        assert_eq!(run("siang/[malam]", Format::Bold), "*[siang/malam]*");
        assert_eq!(run("*[siang/malam]*", Format::Bold), "[siang/malam]");
        assert_eq!(
            run("[https://a.id/] ya", Format::Bold),
            "*[https://a.id/]* ya"
        );
        assert_eq!(run("[Siap]👍", Format::Bold), "*[Siap]*👍");
        assert_eq!(run("cek [.env]", Format::Bold), "cek [.env]");
        assert_eq!(run("cek [.env]", Format::Code), "cek `[.env]`");
    }

    #[test]
    fn code_blocks_are_removed_whole_and_take_no_other_format() {
        assert_eq!(run("x\n```\n[a\nb]\n```\ny", Format::Code), "x\n[a\nb]\ny");
        assert_eq!(run("[```rust\na\nb\n```]", Format::Code), "[a\nb]");
        assert_eq!(run("```\n[a\nb]\n```", Format::Bold), "```\n[a\nb]\n```");
        assert_eq!(run("```\na|\n```", Format::Bullets), "```\na|\n```");

        let mixed = "[lihat\n```\na\n\nb\n```\nya]";
        for (format, expected) in [
            (Format::Bold, "[*lihat*\n```\na\n\nb\n```\n*ya*]"),
            (Format::Bullets, "[- lihat\n```\na\n\nb\n```\n- ya]"),
            (Format::Numbers, "[1. lihat\n```\na\n\nb\n```\n2. ya]"),
            (Format::Code, mixed),
        ] {
            assert_eq!(run(mixed, format), expected);
            assert_eq!(run(expected, format), mixed);
        }
    }

    #[test]
    fn a_format_used_twice_leaves_the_text_as_it_was() {
        let parts = ["satu", " ", "dua", "é", "- ", "(", ")", ", ", "@Dewi", "👍"];
        let mut seed = 3_usize;
        let mut next = |count: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % count
        };
        let formats = [Format::Bold, Format::Italic, Format::Struck, Format::Code];
        for _ in 0..20_000 {
            let mut text = String::from("a ");
            for _ in 0..6 {
                text.push_str(parts[next(parts.len())]);
            }
            text.push_str(" b");
            let length = text.len();
            let mut selection = 0..length;
            for format in [formats[next(4)], formats[next(4)], formats[next(4)]] {
                let before = plain_text(&text);
                let change = apply(&text, selection, format);
                text.replace_range(change.range, &change.text);
                selection = change.selection;
                assert!(text.get(selection.clone()).is_some(), "{text}");
                if !before.starts_with('•') {
                    assert_eq!(plain_text(&text), before, "{text}");
                }
            }
        }
    }

    #[test]
    fn without_a_selection_the_next_words_get_it() {
        assert_eq!(run("halo |", Format::Bold), "halo *|*");
        assert_eq!(run("halo *|*", Format::Bold), "halo |");
        assert_eq!(run("halo *semua|*", Format::Bold), "halo *semua*|");
        assert_eq!(run("*_a|_*", Format::Bold), "*_a_*|");
        assert_eq!(run("*_|_*", Format::Bold), "_|_");
        assert_eq!(run("*_|_*", Format::Italic), "*|*");
    }

    #[test]
    fn several_lines_get_their_own_marks() {
        assert_eq!(run("[- satu\n\ndua]", Format::Bold), "[- *satu*\n\n*dua*]");
        assert_eq!(run("[- *satu*\n\n*dua*]", Format::Bold), "[- satu\n\ndua]");
        assert_eq!(run("[a\nb]", Format::Code), "[```\na\nb\n```]");
        assert_eq!(run("[```\na\nb\n```]", Format::Code), "[a\nb]");
    }

    #[test]
    fn a_caret_before_the_words_goes_to_them() {
        assert_eq!(
            run("|\u{a0}\u{a0}satu", Format::Numbers),
            "\u{a0}\u{a0}1. |satu"
        );
    }

    #[test]
    fn lines_become_a_list_and_back() {
        assert_eq!(run("satu|", Format::Bullets), "- satu|");
        assert_eq!(run("- sa|tu", Format::Bullets), "sa|tu");
        assert_eq!(run("|", Format::Numbers), "1. |");
        assert_eq!(run("1. |", Format::Numbers), "|");
        assert_eq!(
            run("a\n[b\n\nc\n]d", Format::Numbers),
            "a\n[1. b\n\n2. c]\nd"
        );
        assert_eq!(run("[- b\n- c]", Format::Numbers), "[1. b\n2. c]");
        assert_eq!(run("[1. b\n2. c]", Format::Numbers), "[b\nc]");
        assert_eq!(run("- |satu", Format::Bullets), "|satu");
        let list = "[- a\n  - b\n  - c\n- d]";
        assert_eq!(run(list, Format::Numbers), "[1. a\n  1. b\n  2. c\n2. d]");
        assert_eq!(run(&run(list, Format::Bullets), Format::Bullets), list);
        assert_eq!(run("|- satu", Format::Bullets), "|satu");
    }
}
