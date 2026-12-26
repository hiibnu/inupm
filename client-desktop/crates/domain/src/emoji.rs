//! Emoji that people put in messages and react with: the known ones, and those
//! that the company adds.

use inupm_protocol::{Command, files::FilePurpose};

use crate::codec::stored;
use std::{cmp::Reverse, ops::Range, sync::Arc};

use crate::{EmojiId, MemberId, Permission, Workspace, emoji_data::KNOWN};

/// How many of the ones used last are remembered.
const RECENT: usize = 18;
const LONGEST_NAME: usize = 24;
/// Larger pictures are not meant for one line of text.
const MOST_BYTES: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmojiGroup {
    Faces,
    People,
    Nature,
    Food,
    Places,
    Events,
    Work,
    Signs,
}

/// One emoji of the list, with its names in both languages.
#[derive(Debug, PartialEq, Eq)]
pub struct KnownEmoji {
    pub glyph: &'static str,
    pub(crate) id: &'static str,
    pub(crate) en: &'static str,
}

impl KnownEmoji {
    /// What it is called, in English or in Indonesian.
    pub fn name(&self, is_english: bool) -> &'static str {
        let names = if is_english { self.en } else { self.id };
        names.split(',').next().unwrap_or(names)
    }
}

/// The known emoji by group, in the order of the picker.
pub fn known_emoji() -> impl Iterator<Item = (EmojiGroup, &'static [KnownEmoji])> {
    KNOWN.into_iter()
}

/// One emoji, wherever it comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Emoji {
    Plain(Arc<str>),
    Custom(EmojiId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PictureFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
    Svg,
}

/// A small image as it was in its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub format: PictureFormat,
    pub bytes: Arc<[u8]>,
}

impl Picture {
    /// Reads what kind of image it is from its first bytes, because the name of
    /// a file can be wrong.
    pub fn read(bytes: impl Into<Arc<[u8]>>) -> Result<Self, EmojiProblem> {
        let bytes = bytes.into();
        if bytes.len() > MOST_BYTES {
            return Err(EmojiProblem::TooLarge);
        }
        let start = &bytes[..bytes.len().min(256)];
        let format = if start.starts_with(b"\x89PNG") {
            PictureFormat::Png
        } else if start.starts_with(b"\xff\xd8\xff") {
            PictureFormat::Jpeg
        } else if start.starts_with(b"GIF8") {
            PictureFormat::Gif
        } else if start.starts_with(b"RIFF") && start.get(8..12) == Some(b"WEBP") {
            PictureFormat::Webp
        } else if start.windows(4).any(|part| part == b"<svg") {
            PictureFormat::Svg
        } else {
            return Err(EmojiProblem::NoPicture);
        };
        Ok(Self { format, bytes })
    }

    /// Stands in until the bytes come from a server.
    pub(crate) fn blank() -> Self {
        Self {
            format: PictureFormat::Png,
            bytes: Arc::new([]),
        }
    }

    /// Whether its bytes are not here yet.
    pub fn is_blank(&self) -> bool {
        self.bytes.is_empty()
    }

    /// A name that tells nothing but what it is.
    pub(crate) fn file_name(&self) -> &'static str {
        match self.format {
            PictureFormat::Png => "picture.png",
            PictureFormat::Jpeg => "picture.jpg",
            PictureFormat::Gif => "picture.gif",
            PictureFormat::Webp => "picture.webp",
            PictureFormat::Svg => "picture.svg",
        }
    }
}

/// An emoji that someone here added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomEmoji {
    pub id: EmojiId,
    /// Stands between colons in a message.
    pub name: Arc<str>,
    pub picture: Picture,
    pub by: MemberId,
    pub(crate) is_deleted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmojiProblem {
    Missing,
    Taken,
    TooLong,
    NoPicture,
    TooLarge,
    /// The role of the current member adds none.
    NotAllowed,
}

/// Lowercase letters, digits, and underscores. Everything between them becomes
/// one underscore.
pub fn emoji_name(typed: &str) -> String {
    let mut name = String::new();
    for character in typed.trim().trim_matches(':').to_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            name.push(character);
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
    }
    name.truncate(name.trim_end_matches('_').len());
    name
}

/// How well one of several names fits what someone types, the lower the better.
fn fit(names: &str, typed: &str) -> Option<u8> {
    let mut best = None;
    for (ix, name) in names.split(',').map(str::trim).enumerate() {
        let rank = if name.starts_with(typed) {
            u8::from(ix > 0)
        } else if name.split([' ', '-', '_']).any(|it| it.starts_with(typed)) {
            2
        } else {
            continue;
        };
        best = Some(best.map_or(rank, |best: u8| best.min(rank)));
    }
    best
}

impl Workspace {
    /// The emoji that the company added, by name.
    pub fn custom_emoji(&self) -> Vec<&CustomEmoji> {
        let emoji = self.emoji.iter().filter(|it| !it.is_deleted);
        let mut emoji: Vec<_> = emoji.collect();
        emoji.sort_by(|a, b| a.name.cmp(&b.name));
        emoji
    }

    /// Also one that was deleted, because old messages still name it.
    pub fn any_custom_emoji(&self, id: EmojiId) -> Option<&CustomEmoji> {
        self.emoji.iter().find(|it| it.id == id)
    }

    pub fn is_emoji_live(&self, emoji: &Emoji) -> bool {
        match emoji {
            Emoji::Plain(_) => true,
            Emoji::Custom(id) => self.any_custom_emoji(*id).is_some_and(|it| !it.is_deleted),
        }
    }

    fn custom_named(&self, name: &str) -> Option<&CustomEmoji> {
        let mut emoji = self.emoji.iter();
        emoji.find(|it| !it.is_deleted && &*it.name == name)
    }

    pub fn check_emoji_name(&self, typed: &str) -> Result<String, EmojiProblem> {
        let name = emoji_name(typed);
        if !self.may(Permission::ManageEmoji) {
            Err(EmojiProblem::NotAllowed)
        } else if name.is_empty() {
            Err(EmojiProblem::Missing)
        } else if name.len() > LONGEST_NAME {
            Err(EmojiProblem::TooLong)
        } else if self.custom_named(&name).is_some() {
            Err(EmojiProblem::Taken)
        } else {
            Ok(name)
        }
    }

    pub fn add_emoji(&mut self, name: &str, picture: Picture) -> Result<EmojiId, EmojiProblem> {
        let name = self.check_emoji_name(name)?;
        let id = self.next_emoji_id();
        if self.is_on_server() {
            let file = self.offer_picture(&picture, FilePurpose::Emoji);
            let command = file.zip(id.on_wire()).map(|(file, id)| Command::AddEmoji {
                id,
                name: name.clone(),
                file,
            });
            if !command.is_some_and(|it| self.wish(it)) {
                return Err(EmojiProblem::NotAllowed);
            }
        }
        self.emoji.push(CustomEmoji {
            id,
            name: name.into(),
            picture,
            by: self.me,
            is_deleted: false,
        });
        Ok(id)
    }

    /// Messages that used it show its name from now on.
    pub fn delete_emoji(&mut self, id: EmojiId) -> bool {
        if !self.may(Permission::ManageEmoji) {
            return false;
        }
        if !self.is_emoji_live(&Emoji::Custom(id)) || !self.asks_about(id, true) {
            return false;
        }
        let found = self.emoji.iter_mut().find(|it| it.id == id);
        found.is_some_and(|it| {
            it.is_deleted = true;
            true
        })
    }

    /// Whether an emoji may go or come back: always here, and elsewhere once
    /// the server is asked.
    fn asks_about(&mut self, id: EmojiId, is_deleted: bool) -> bool {
        if !self.is_on_server() {
            return true;
        }
        id.on_wire().is_some_and(|emoji| {
            self.wish(if is_deleted {
                Command::DeleteEmoji { emoji }
            } else {
                Command::RestoreEmoji { emoji }
            })
        })
    }

    /// Takes back [`Self::delete_emoji`], unless the name has a new owner.
    pub fn restore_emoji(&mut self, id: EmojiId) -> bool {
        let name = self.any_custom_emoji(id).map(|it| it.name.clone());
        let may_manage = self.may(Permission::ManageEmoji);
        if !may_manage || name.is_none_or(|name| self.custom_named(&name).is_some()) {
            return false;
        }
        if !self.asks_about(id, false) {
            return false;
        }
        let emoji = self.emoji.iter_mut().find(|it| it.id == id);
        emoji.is_some_and(|it| {
            it.is_deleted = false;
            true
        })
    }

    /// Every custom emoji in a text, written as `:name:`.
    pub fn custom_emoji_in(&self, text: &str) -> Vec<(Range<usize>, EmojiId)> {
        let mut found = Vec::new();
        let mut colons = text.match_indices(':').map(|(at, _)| at).peekable();
        while let Some(start) = colons.next() {
            let Some(&end) = colons.peek() else {
                break;
            };
            if let Some(emoji) = self.custom_named(&text[start + 1..end]) {
                found.push((start..end + 1, emoji.id));
                colons.next();
            }
        }
        found
    }

    /// What someone used last comes first.
    pub fn recent_emoji(&self) -> impl Iterator<Item = &Emoji> {
        let recent = self.recent_emoji.iter();
        recent.filter(|emoji| self.is_emoji_live(emoji))
    }

    pub fn note_emoji(&mut self, emoji: Emoji) {
        self.recent_emoji.retain(|it| *it != emoji);
        self.recent_emoji.insert(0, emoji);
        self.recent_emoji.truncate(RECENT);
    }

    /// What fits the start of a name in either language, the likeliest first.
    pub fn find_emoji(&self, typed: &str) -> Vec<Emoji> {
        let typed = typed
            .trim()
            .trim_matches(':')
            .to_lowercase()
            .replace('_', " ");
        if typed.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u8, Emoji)> = Vec::new();
        for emoji in self.custom_emoji() {
            let rank = fit(&emoji.name.replace('_', " "), &typed);
            found.extend(rank.map(|rank| (rank, Emoji::Custom(emoji.id))));
        }
        for emoji in KNOWN.iter().flat_map(|(_, emoji)| emoji.iter()) {
            let rank = fit(emoji.id, &typed)
                .into_iter()
                .chain(fit(emoji.en, &typed));
            let rank = rank.min();
            found.extend(rank.map(|rank| (rank, Emoji::Plain(emoji.glyph.into()))));
        }
        let is_recent = |emoji: &Emoji| self.recent_emoji.contains(emoji);
        found.sort_by_key(|(rank, emoji)| (*rank, Reverse(is_recent(emoji))));
        found.into_iter().map(|(_, emoji)| emoji).collect()
    }
}

/// What a plain emoji is called. Only those on the list have a name.
pub fn known_emoji_named(glyph: &str) -> Option<&'static KnownEmoji> {
    let mut emoji = KNOWN.iter().flat_map(|(_, emoji)| emoji.iter());
    emoji.find(|it| it.glyph == glyph)
}

stored! {
    struct CustomEmoji { id, name, picture, by, is_deleted }
    struct Picture { format, bytes }
}

stored! {
    enum Emoji { Plain(it), Custom(it) }
    enum PictureFormat { Png, Jpeg, Gif, Webp, Svg }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::mock;

    fn picture() -> Picture {
        Picture::read(b"\x89PNG....".to_vec()).expect("a picture")
    }

    #[test]
    fn every_known_emoji_is_there_once_with_both_names() {
        let mut seen = HashSet::new();
        for emoji in KNOWN.iter().flat_map(|(_, emoji)| emoji.iter()) {
            assert!(seen.insert(emoji.glyph), "{} twice", emoji.glyph);
            assert!(!emoji.name(true).is_empty() && !emoji.name(false).is_empty());
            assert_eq!(emoji.id.to_lowercase(), emoji.id);
            assert_eq!(emoji.en.to_lowercase(), emoji.en);
        }
        assert!(seen.len() > 300);
    }

    #[test]
    fn a_name_in_either_language_finds_it() {
        let data = mock::workspace();
        let truck = Emoji::Plain("🚚".into());
        assert_eq!(data.find_emoji("truk").first(), Some(&truck));
        assert!(data.find_emoji("Deliv").contains(&truck));
        assert!(data.find_emoji(":pengiriman").contains(&truck));
        // The main name comes before one that only mentions the word.
        assert_eq!(
            data.find_emoji("api").first(),
            Some(&Emoji::Plain("🔥".into()))
        );
        assert!(data.find_emoji("").is_empty() && data.find_emoji("xyzzy").is_empty());
    }

    #[test]
    fn the_ones_used_last_come_first_without_repeats() {
        let mut data = mock::workspace();
        for glyph in ["🚀", "🎯", "🚀"] {
            data.note_emoji(Emoji::Plain(glyph.into()));
        }
        let recent: Vec<_> = data.recent_emoji().take(2).cloned().collect();
        assert_eq!(recent, ["🚀", "🎯"].map(|it| Emoji::Plain(it.into())));
        for number in 0..40 {
            data.note_emoji(Emoji::Plain(number.to_string().into()));
        }
        assert_eq!(data.recent_emoji().count(), RECENT);
    }

    #[test]
    fn a_custom_emoji_is_found_in_text_until_it_is_deleted() {
        let mut data = mock::workspace();
        let id = data.add_emoji(" Tim Hebat! ", picture()).expect("added");
        assert_eq!(&*data.any_custom_emoji(id).expect("it").name, "tim_hebat");
        let text = "Rapat 10:30:00 :tim_hebat::tim_hebat: ya :bukan:";
        let found = data.custom_emoji_in(text);
        assert_eq!(found.len(), 2);
        assert_eq!(&text[found[0].0.clone()], ":tim_hebat:");
        data.note_emoji(Emoji::Custom(id));

        assert!(data.delete_emoji(id) && !data.delete_emoji(id));
        assert_eq!(data.custom_emoji_in(text), vec![]);
        assert!(data.recent_emoji().all(|it| *it != Emoji::Custom(id)));
        assert!(data.restore_emoji(id) && !data.restore_emoji(id));
        assert_eq!(data.custom_emoji_in(text).len(), 2);
    }

    #[test]
    fn a_name_belongs_to_one_custom_emoji() {
        let mut data = mock::workspace();
        let id = data.add_emoji("maju", picture()).expect("added");
        assert_eq!(data.add_emoji("Maju", picture()), Err(EmojiProblem::Taken));
        assert_eq!(data.check_emoji_name(" : "), Err(EmojiProblem::Missing));
        let long = "a".repeat(LONGEST_NAME + 1);
        assert_eq!(data.check_emoji_name(&long), Err(EmojiProblem::TooLong));
        data.delete_emoji(id);
        assert!(data.add_emoji("maju", picture()).is_ok());
        assert!(!data.restore_emoji(id));
    }

    #[test]
    fn only_small_pictures_are_taken() {
        let format = |bytes: &[u8]| Picture::read(bytes.to_vec()).map(|it| it.format);
        assert_eq!(format(b"GIF89a"), Ok(PictureFormat::Gif));
        assert_eq!(format(b"<?xml?><svg xmlns>"), Ok(PictureFormat::Svg));
        assert_eq!(format(b"%PDF-1.7"), Err(EmojiProblem::NoPicture));
        let large = vec![0; MOST_BYTES + 1];
        assert_eq!(format(&large), Err(EmojiProblem::TooLarge));
    }
}
