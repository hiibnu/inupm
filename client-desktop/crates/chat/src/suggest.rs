//! Finds what an `@` or a `:` in a field may mean.

use std::ops::Range;

use inupm_domain::Member;

/// The `@` right before the caret and the letters typed after it.
pub fn typed(text: &str, caret: usize) -> Option<Range<usize>> {
    let before = text.get(..caret)?;
    // The name of a team can have dashes.
    let is_part = |it: char| it.is_alphanumeric() || it == '-';
    let start = before.trim_end_matches(is_part).len();
    let before_at = before[..start].strip_suffix('@')?;
    // Otherwise it is an email address.
    (!before_at.ends_with(char::is_alphanumeric)).then_some(before_at.len()..caret)
}

/// The `:` right before the caret and the name typed after it. Two letters keep
/// a time or a smile made of signs out of it.
pub fn typed_emoji(text: &str, caret: usize) -> Option<Range<usize>> {
    const FEWEST: usize = 2;
    let before = text.get(..caret)?;
    let is_part = |it: char| it.is_alphanumeric() || it == '_';
    let start = before.trim_end_matches(is_part).len();
    let before_colon = before[..start].strip_suffix(':')?;
    let is_name = before[start..].chars().count() >= FEWEST
        && !before_colon.ends_with(|it: char| it.is_alphanumeric() || it == ':');
    is_name.then_some(before_colon.len()..caret)
}

/// Whether a word of a name starts with `letters`.
pub fn fits(name: &str, letters: &str) -> bool {
    let (name, letters) = (name.to_lowercase(), letters.to_lowercase());
    name.starts_with(&letters) || name.split('-').any(|word| word.starts_with(&letters))
}

/// Positions of the people whose name has a word that starts with `letters`.
/// Those called by it come first.
pub fn matching(people: &[Member], letters: &str) -> Vec<usize> {
    let letters = letters.to_lowercase();
    let rank = |member: &Member| {
        let name = member.name.to_lowercase();
        let mut words = name.split_whitespace();
        words.position(|word| word.starts_with(&letters))
    };
    let mut found: Vec<_> = people
        .iter()
        .enumerate()
        .filter_map(|(ix, member)| Some((rank(member)?.min(1), ix)))
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, ix)| ix).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use inupm_domain::mock;

    #[test]
    fn an_at_sign_counts_only_at_the_start_of_a_word() {
        let word = |text: &'static str| typed(text, text.len()).map(|range| &text[range]);
        assert_eq!(word("Halo @De"), Some("@De"));
        assert_eq!(word("(@"), Some("@"));
        assert_eq!(word("tim@contoh"), None);
        assert_eq!(word("Halo @Dewi "), None);
        assert_eq!(word("Halo"), None);
        assert_eq!(word("@Zoë"), Some("@Zoë"));
        assert_eq!(typed("@Dewi", 3), Some(0..3));
        assert_eq!(typed("@Zoë", 4), None);
    }

    #[test]
    fn a_colon_counts_before_a_word_of_two_letters() {
        let word = |text: &'static str| typed_emoji(text, text.len()).map(|range| &text[range]);
        assert_eq!(word("Siap :tr"), Some(":tr"));
        assert_eq!(word("(:tim_hebat"), Some(":tim_hebat"));
        for text in [
            ":D",
            "pukul 10:30",
            "catatan:ini",
            "Halo :truk:",
            "std::vec",
        ] {
            assert_eq!(word(text), None, "{text}");
        }
    }

    #[test]
    fn a_team_fits_any_of_its_words() {
        assert!(fits("tim-gudang", "Gud") && fits("tim-gudang", "tim-g"));
        assert!(!fits("tim-gudang", "ang"));
        assert_eq!(typed("@tim-gu", 7), Some(0..7));
    }

    #[test]
    fn first_names_come_before_family_names() {
        let workspace = mock::workspace();
        let people = workspace.members();
        let names = |letters| -> Vec<&str> {
            let found = matching(people, letters).into_iter();
            found.map(|ix| &*people[ix].name).collect()
        };
        assert_eq!(names("dEw"), ["Dewi Kartika"]);
        assert!(names("situ").contains(&"Yohanes Situmorang"));
        assert_eq!(names("").len(), people.len());
        assert_eq!(names("xyz"), Vec::<&str>::new());
        for letters in ["r", "a", "s"] {
            let starts: Vec<_> = names(letters)
                .iter()
                .map(|name| name.to_lowercase().starts_with(letters))
                .collect();
            assert!(starts.is_sorted_by(|a, b| a >= b));
        }
    }
}
