//! What someone chose on a page, in fixed words, to open it like that again:
//! filters, words to search for, and the part on screen.

use std::borrow::Cow;

/// Choices of one page. Nobody makes more of them by hand.
const MOST: usize = 100;
/// In characters. Words that someone searches for are short, and anything
/// longer was pasted by mistake.
const LONGEST: usize = 200;
/// The words in the search field of a page.
const WORDS: &str = "words";

/// Pairs of a name and a value. A name can come several times. Without any, the
/// page looks like a new one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chosen(Vec<(Cow<'static, str>, String)>);

impl Chosen {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn add(&mut self, name: &'static str, value: impl Into<String>) {
        if self.0.len() < MOST {
            self.0.push((name.into(), value.into()));
        }
    }

    /// Adds what stands in the search field, if it is worth it.
    pub fn add_words(&mut self, words: &str) {
        if !words.trim().is_empty() && is_short(words) {
            self.add(WORDS, words);
        }
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        let pairs = self.0.iter().filter(move |(it, _)| it == name);
        pairs.map(|(_, value)| value.as_str())
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let mut pairs = self.0.iter();
        let (_, value) = pairs.find(|(it, _)| it == name)?;
        Some(value)
    }

    pub fn words(&self) -> &str {
        self.get(WORDS).unwrap_or_default()
    }

    /// One word for each choice, with a colon after the name.
    pub fn to_words(&self) -> Vec<String> {
        let pairs = self.0.iter();
        let words = pairs.map(|(name, value)| format!("{name}:{}", in_one_word(value)));
        words.collect()
    }

    /// Leaves out what makes no sense.
    pub fn from_words(words: &[&str]) -> Self {
        let pairs = words.iter().filter_map(|word| {
            let (name, value) = word.split_once(':')?;
            let value = value.replace("%20", " ").replace("%25", "%");
            let is_fine = !name.is_empty() && is_short(name) && is_short(&value);
            is_fine.then(|| (Cow::Owned(name.to_owned()), value))
        });
        Self(pairs.take(MOST).collect())
    }
}

fn is_short(words: &str) -> bool {
    words.chars().nth(LONGEST).is_none()
}

fn in_one_word(value: &str) -> String {
    let value = value.replace('%', "%25");
    value.replace(|it: char| it.is_whitespace() || it.is_control(), "%20")
}

/// The fixed word for a value, which files keep.
pub fn code_of<T: PartialEq>(all: &[(&'static str, T)], value: &T) -> Option<&'static str> {
    let known = all.iter().find(|(_, it)| it == value);
    known.map(|(code, _)| *code)
}

pub fn value_of<T: Copy>(all: &[(&'static str, T)], code: &str) -> Option<T> {
    let known = all.iter().find(|(it, _)| *it == code);
    known.map(|(_, value)| *value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn again(chosen: &Chosen) -> Chosen {
        let words = chosen.to_words();
        let words: Vec<_> = words.iter().map(String::as_str).collect();
        assert!(words.iter().all(|it| !it.contains(char::is_whitespace)));
        Chosen::from_words(&words)
    }

    #[test]
    fn choices_survive_being_written() {
        let mut chosen = Chosen::default();
        chosen.add("fold", "stage-3");
        chosen.add("fold", "tag-none");
        chosen.add_words(" 100% rak: %20 = é ");
        assert_eq!(again(&chosen), chosen);
        assert_eq!(chosen.words(), " 100% rak: %20 = é ");
        assert_eq!(chosen.all("fold").count(), 2);
        assert_eq!((chosen.get("kind"), Chosen::default().words()), (None, ""));
    }

    #[test]
    fn what_nobody_types_is_left_out() {
        let mut chosen = Chosen::default();
        chosen.add_words(&"a".repeat(LONGEST + 1));
        chosen.add_words("  ");
        assert!(chosen.is_empty());
        let long = format!("words:{}", "a".repeat(LONGEST + 1));
        let many = vec!["fold:x"; 5_000];
        assert!(Chosen::from_words(&[&long, "plain", ":x"]).is_empty());
        assert_eq!(Chosen::from_words(&many).0.len(), MOST);
    }
}
