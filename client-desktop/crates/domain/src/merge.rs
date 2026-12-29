//! What two people made of one text, put together. The server and the
//! application must get the same out of it, so both use this. Section 91 of
//! `backend/docs/ARCHITECTURE.md`.

use std::ops::Range;

use inupm_protocol::{DocText, limits};

/// Different tokens up to which two texts are compared closely. Above it all
/// between the first and the last difference counts as one change.
const CLOSE: usize = 1_000;

/// Both changes in one text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    /// Both wrote something else in one place, and only `to` is left of it.
    pub is_over: bool,
}

/// A run of tokens in the first text, and what stands there in the second.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    old: Range<usize>,
    new: Range<usize>,
}

/// Words, and every other character alone. Also each space: whoever deletes a
/// word and leaves the spaces around it only deleted something.
fn tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = 0;
    let mut was_word = false;
    for (ix, letter) in text.char_indices() {
        let is_word = letter.is_alphanumeric();
        if ix > start && !(is_word && was_word) {
            tokens.push(&text[start..ix]);
            start = ix;
        }
        was_word = is_word;
    }
    if start < text.len() {
        tokens.push(&text[start..]);
    }
    tokens
}

/// The fewest changes that make `new` of `old`, in order.
fn changes(old: &[&str], new: &[&str]) -> Vec<Change> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old_rest, new_rest) = (&old[start..], &new[start..]);
    let end = old_rest.iter().rev().zip(new_rest.iter().rev());
    let end = end.take_while(|(a, b)| a == b).count();
    let old_rest = &old_rest[..old_rest.len() - end];
    let new_rest = &new_rest[..new_rest.len() - end];
    if old_rest.is_empty() && new_rest.is_empty() {
        return Vec::new();
    }
    let whole = Change {
        old: start..start + old_rest.len(),
        new: start..start + new_rest.len(),
    };
    let Some(kept) = kept(old_rest, new_rest) else {
        return vec![whole];
    };
    let mut changes = Vec::new();
    let (mut old_at, mut new_at) = (whole.old.start, whole.new.start);
    let kept = kept.into_iter().map(|(a, b)| (a + start, b + start));
    for (old_ix, new_ix) in kept.chain([(whole.old.end, whole.new.end)]) {
        if old_at < old_ix || new_at < new_ix {
            changes.push(Change {
                old: old_at..old_ix,
                new: new_at..new_ix,
            });
        }
        (old_at, new_at) = (old_ix + 1, new_ix + 1);
    }
    changes
}

/// The places of what stays, in both texts (Myers, "An O(ND) Difference
/// Algorithm"). Nothing if they differ too much.
fn kept(old: &[&str], new: &[&str]) -> Option<Vec<(usize, usize)>> {
    let most = (old.len() + new.len()).min(CLOSE);
    // `reach[most + 1 + k]` is how far one gets in `old` on the diagonal
    // `old - new = k`.
    let middle = most + 1;
    let mut reach = vec![0_usize; 2 * middle + 1];
    let mut steps = Vec::new();
    let is_down = |reach: &[usize], at: usize, low: usize, high: usize| {
        at == low || at != high && reach[at - 1] < reach[at + 1]
    };
    for step in 0..=most {
        let (low, high) = (middle - step, middle + step);
        steps.push(reach[low - 1..=high + 1].to_vec());
        for at in (low..=high).step_by(2) {
            let mut x = if is_down(&reach, at, low, high) {
                reach[at + 1]
            } else {
                reach[at - 1] + 1
            };
            // Outside of `new` before its beginning or after its end.
            let Some(mut y) = (x + middle).checked_sub(at) else {
                continue;
            };
            while x < old.len() && y < new.len() && old[x] == new[y] {
                (x, y) = (x + 1, y + 1);
            }
            reach[at] = x;
            if x >= old.len() && y >= new.len() {
                return Some(walk_back(&steps, middle, at, (old.len(), new.len())));
            }
        }
    }
    None
}

/// `steps[n]` is what was reached before step `n`, from `middle - n - 1` on.
fn walk_back(
    steps: &[Vec<usize>],
    middle: usize,
    mut at: usize,
    (mut x, mut y): (usize, usize),
) -> Vec<(usize, usize)> {
    let mut kept = Vec::new();
    for (step, reach) in steps.iter().enumerate().rev() {
        let (low, high) = (middle - step, middle + step);
        let of = |at: usize| reach[at + 1 - low];
        let is_down = at == low || at != high && of(at - 1) < of(at + 1);
        let before = if is_down { at + 1 } else { at - 1 };
        let from = if step == 0 { 0 } else { of(before) };
        let begin = if step == 0 || is_down { from } else { from + 1 };
        while x > begin && y > 0 {
            (x, y) = (x - 1, y - 1);
            kept.push((x, y));
        }
        if step > 0 {
            (at, x) = (before, from);
            y = x + middle - at;
        }
    }
    kept.reverse();
    kept
}

/// What a change leaves of a part of the first text. The changes are inside of it.
fn applied(part: &Range<usize>, changes: &[Change], old: &[&str], new: &[&str]) -> String {
    let mut text = String::new();
    let mut at = part.start;
    for change in changes {
        text.extend(old[at..change.old.start].iter().copied());
        text.extend(new[change.new.clone()].iter().copied());
        at = change.old.end;
    }
    text.extend(old[at..part.end].iter().copied());
    text
}

/// Somebody made `to` of `from`, while others made `now` of it. Changes in
/// different places both stay. In one place `to` wins, but it takes away
/// nothing that was written there meanwhile.
pub fn merge(from: &str, to: &str, now: &str) -> Merged {
    let whole = |text: &str| Merged {
        text: text.to_owned(),
        is_over: false,
    };
    if from == now || to == now {
        return whole(to);
    }
    if from == to {
        return whole(now);
    }
    let (old, mine, theirs) = (tokens(from), tokens(to), tokens(now));
    let (my_changes, their_changes) = (changes(&old, &mine), changes(&old, &theirs));
    let (mut mine_left, mut theirs_left) = (&my_changes[..], &their_changes[..]);
    let mut merged = whole("");
    let mut at = 0;
    while let Some(first) = [mine_left.first(), theirs_left.first()]
        .into_iter()
        .flatten()
        .min_by_key(|it| (it.old.start, it.old.end))
    {
        // Everything that touches one place in the first text.
        let mut part = first.old.clone();
        let (mut my_count, mut their_count) = (0, 0);
        loop {
            let is_in = |it: &&Change| {
                it.old == part
                    || it.old.start < part.end && part.start < it.old.end
                    || it.old.start == part.start && it.old.end == part.end
            };
            let next = if let Some(next) = mine_left.get(my_count).filter(is_in) {
                my_count += 1;
                next
            } else if let Some(next) = theirs_left.get(their_count).filter(is_in) {
                their_count += 1;
                next
            } else {
                break;
            };
            part = part.start.min(next.old.start)..part.end.max(next.old.end);
        }
        let (my_part, rest) = mine_left.split_at(my_count);
        mine_left = rest;
        let (their_part, rest) = theirs_left.split_at(their_count);
        theirs_left = rest;
        merged.text.extend(old[at..part.start].iter().copied());
        at = part.end;
        let my_text = applied(&part, my_part, &old, &mine);
        let their_text = applied(&part, their_part, &old, &theirs);
        let only_takes = |changes: &[Change]| changes.iter().all(|it| it.new.is_empty());
        if their_part.is_empty() || my_text == their_text {
            merged.text.push_str(&my_text);
        } else if my_part.is_empty() || only_takes(my_part) {
            merged.text.push_str(&their_text);
        } else if part.is_empty() {
            // Both added something.
            merged.text.push_str(&their_text);
            merged.text.push_str(&my_text);
        } else {
            merged.is_over |= !only_takes(their_part);
            merged.text.push_str(&my_text);
        }
    }
    merged.text.extend(old[at..].iter().copied());
    merged
}

/// What a document says after somebody made `to` of `from`, while it said `now`.
/// Never too long: then `to` alone is left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub text: DocText,
    /// Words of somebody else went. They must stay in a version.
    pub is_over: bool,
}

pub fn write(from: &DocText, to: &DocText, now: &DocText) -> Written {
    let title = merge(&from.title, &to.title, &now.title);
    let body = merge(&from.body, &to.body, &now.body);
    let within = |merged: Merged, alone: &str, most: usize| {
        if merged.text.chars().count() > most {
            (alone.to_owned(), true)
        } else {
            (merged.text, merged.is_over)
        }
    };
    let (title, is_title_over) = within(title, &to.title, limits::DOC_TITLE);
    let (body, is_body_over) = within(body, &to.body, limits::DOC);
    Written {
        text: DocText { title, body },
        is_over: is_title_over || is_body_over,
    }
}

/// Writes the right key of a task where somebody added a guessed one. What
/// stood there before stays, because it is about another task.
pub fn correct_key(from: &str, to: &str, guessed: &str, key: &str) -> String {
    let new = tokens(to);
    let starts: Vec<_> = new
        .iter()
        .scan(0, |at, token| {
            let start = *at;
            *at += token.len();
            Some(start)
        })
        .chain([to.len()])
        .collect();
    let added: Vec<_> = changes(&tokens(from), &new)
        .into_iter()
        .map(|it| starts[it.new.start]..starts[it.new.end])
        .collect();
    let mut corrected = String::new();
    let mut at = 0;
    for (start, _) in to.match_indices(guessed).filter(|_| !guessed.is_empty()) {
        let end = start + guessed.len();
        let is_whole = !to[..start].ends_with(char::is_alphanumeric)
            && !to[end..].starts_with(char::is_alphanumeric);
        if is_whole && added.iter().any(|it| it.start < end && start < it.end) {
            corrected.push_str(&to[at..start]);
            corrected.push_str(key);
            at = end;
        }
    }
    corrected.push_str(&to[at..]);
    corrected
}

/// Where a place in a text is after the text changed. In a part that changed it
/// is the end of what stands there now.
pub fn follow_place(before: &str, after: &str, place: usize) -> usize {
    let (old, new) = (tokens(before), tokens(after));
    let length = |tokens: &[&str]| tokens.iter().map(|it| it.len()).sum::<usize>();
    let (mut old_at, mut new_at) = (0, 0);
    let (mut old_bytes, mut new_bytes) = (0, 0);
    for change in changes(&old, &new) {
        let same = length(&old[old_at..change.old.start]);
        debug_assert_eq!(same, length(&new[new_at..change.new.start]));
        if place < old_bytes + same || place == old_bytes + same && !change.old.is_empty() {
            break;
        }
        old_bytes += same + length(&old[change.old.clone()]);
        new_bytes += same + length(&new[change.new.clone()]);
        (old_at, new_at) = (change.old.end, change.new.end);
        if place < old_bytes {
            return new_bytes;
        }
    }
    (new_bytes + place - old_bytes).min(after.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dice(u64);

    impl Dice {
        /// `SplitMix64`.
        fn below(&mut self, sides: usize) -> usize {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut it = self.0;
            it = (it ^ (it >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            it = (it ^ (it >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            usize::try_from((it ^ (it >> 31)) % sides as u64).expect("a small number")
        }
    }

    fn merged(from: &str, to: &str, now: &str) -> (String, bool) {
        let merged = merge(from, to, now);
        (merged.text, merged.is_over)
    }

    #[test]
    fn changes_in_different_places_both_stay() {
        let from = "# Rencana\nBeli rak\nCat lantai\nUndang tamu";
        let to = "# Rencana\nBeli lima rak\nCat lantai\nUndang tamu";
        let now = "# Rencana\nBeli rak\nCat lantai putih\nUndang tamu\nPesan kue";
        let both = "# Rencana\nBeli lima rak\nCat lantai putih\nUndang tamu\nPesan kue";
        assert_eq!(merged(from, to, now), (both.into(), false));
        assert_eq!(merged(from, now, to), (both.into(), false));
        assert_eq!(
            merged("satu dua tiga", "SATU dua tiga", "satu dua TIGA").0,
            "SATU dua TIGA"
        );
    }

    #[test]
    fn in_one_place_the_later_one_wins_and_says_so() {
        assert_eq!(merged("a b c", "a x c", "a y c"), ("a x c".into(), true));
        // The same change twice is one.
        assert_eq!(merged("a b c", "a x c", "a x c"), ("a x c".into(), false));
    }

    #[test]
    fn nobody_deletes_what_they_did_not_see() {
        let (from, now) = ("satu\ndua\ntiga", "satu\ndua lagi\ntiga");
        assert_eq!(merged(from, "satu\ntiga", now).0, "satu\ndua lagi\ntiga");
        assert_eq!(merged("a b c", "a  c", "a x c"), ("a x c".into(), false));
        assert_eq!(merged("a b c", "a x c", "a  c"), ("a x c".into(), false));
    }

    #[test]
    fn both_add_at_the_same_place() {
        assert_eq!(
            merged("a", "a\nsaya", "a\ndia"),
            ("a\ndia\nsaya".into(), false)
        );
        assert_eq!(merged("", "saya", "dia"), ("diasaya".into(), false));
    }

    #[test]
    fn a_place_follows_the_words_around_it() {
        let place = |before: &str, after: &str| {
            let at = before.find('|').expect("a place");
            let before = before.replace('|', "");
            let to = follow_place(&before, after, at);
            format!("{}|{}", &after[..to], &after[to..])
        };
        assert_eq!(place("satu |dua", "nol satu dua"), "nol satu |dua");
        assert_eq!(place("satu| dua", "satu dua tiga"), "satu| dua tiga");
        assert_eq!(place("satu dua|", "satu"), "satu|");
        assert_eq!(place("|", "é"), "é|");
    }

    /// Against the plain definition: what one side did alone is there again, and
    /// every change is a real one.
    #[test]
    fn any_texts_can_be_put_together() {
        let mut dice = Dice(7);
        let mut words = |most: usize| {
            let count = dice.below(most);
            let words = (0..count).map(|_| ["a", "b", " ", "\n", "é", "-"][dice.below(6)]);
            words.collect::<String>()
        };
        for _ in 0..20_000 {
            let (from, to, now) = (words(12), words(12), words(12));
            assert_eq!(merged(&from, &to, &from), (to.clone(), false));
            assert_eq!(merged(&from, &from, &now), (now.clone(), false));
            assert_eq!(merged(&from, &to, &to), (to.clone(), false));
            merge(&from, &to, &now);
            let (old, new) = (tokens(&from), tokens(&to));
            let changes = changes(&old, &new);
            assert_eq!(applied(&(0..old.len()), &changes, &old, &new), to);
            for place in (0..=from.len()).filter(|it| from.is_char_boundary(*it)) {
                assert!(to.is_char_boundary(follow_place(&from, &to, place)));
            }
        }
    }

    #[test]
    fn a_text_that_gets_too_long_is_left_to_whoever_wrote_last() {
        let text = |body: String| DocText {
            title: "Judul".into(),
            body,
        };
        let from = text("a".repeat(60_000));
        let to = text(format!("{} {}", from.body, "b".repeat(30_000)));
        let now = text(format!("{} {}", "c".repeat(30_000), from.body));
        let written = write(&from, &to, &now);
        assert_eq!((written.text, written.is_over), (to, true));
    }

    #[test]
    fn only_an_added_key_is_corrected() {
        let corrected = |from, to| correct_key(from, to, "PG-12", "PG-15");
        assert_eq!(
            corrected("Beli (PG-12)\nCat", "Beli (PG-12)\nCat (PG-12)"),
            "Beli (PG-12)\nCat (PG-15)"
        );
        assert_eq!(corrected("Cat", "Cat PG-123 XPG-12"), "Cat PG-123 XPG-12");
        assert_eq!(corrected("Cat (PG-11)", "Cat (PG-12)"), "Cat (PG-15)");
    }

    #[test]
    fn long_texts_do_not_take_long() {
        let line = |ix: usize| format!("baris {ix} dari sebuah dokumen panjang\n");
        let from: String = (0..2_500).map(line).collect();
        let to: String = (0..2_500).map(|ix| line(ix * 3)).collect();
        let now = format!("{from}akhir");
        let begun = std::time::Instant::now();
        assert!(merge(&from, &to, &now).text.contains("akhir"));
        assert!(begun.elapsed() < std::time::Duration::from_secs(2));
    }
}
