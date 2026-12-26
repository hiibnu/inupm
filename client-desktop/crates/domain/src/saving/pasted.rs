//! Which pasted files something still needs. In doubt a file is needed, because
//! whoever asks is about to delete the others.

use std::{collections::HashSet, path::Path};

use super::{FileDamage, LONGEST_ENDING, SavedFile, is_plain};
use crate::Workspace;

/// How many digits the sum of a content has in a name.
const DIGITS: usize = 16;

/// The pasted files that something names, each by the sum of its content.
#[derive(Clone, Debug, Default)]
pub struct NeededFiles(HashSet<[u8; DIGITS]>);

impl NeededFiles {
    /// Notes everything in these bytes that looks like the name of a pasted
    /// file, wherever it stands. So a path into our folder counts as well.
    pub fn note_bytes(&mut self, bytes: &[u8]) {
        let mut run = 0;
        for (ix, byte) in bytes.iter().enumerate() {
            if matches!(byte, b'0'..=b'9' | b'a'..=b'f') {
                run += 1;
                continue;
            }
            if *byte == b'-' && run >= DIGITS {
                self.0.extend(bytes[..ix].last_chunk::<DIGITS>());
            }
            run = 0;
        }
    }

    /// Notes the sums of contents.
    pub fn note_sums(&mut self, sums: &[u64]) {
        let digits = sums.iter().map(|sum| format!("{sum:016x}"));
        self.0
            .extend(digits.filter_map(|it| it.as_bytes().first_chunk().copied()));
    }

    /// Notes what a workspace and those beside it need.
    pub fn note_workspace(&mut self, data: &Workspace, files: &Path) {
        let snapshot = data.snapshot(files);
        self.note_bytes(&snapshot.body);
        for file in &snapshot.pasted {
            self.note_bytes(file.name.as_bytes());
        }
    }

    /// Notes what a file with workspaces needs, or says why nobody can tell.
    pub fn note_file(&mut self, file: &[u8], files: &Path) -> Result<(), FileDamage> {
        let read = SavedFile::read(file, files)?;
        self.note_workspace(&read.workspace, files);
        self.note_bytes(file);
        Ok(())
    }

    /// Whether a file has to stay. One with a name that is not ours always has.
    pub fn has(&self, name: &str) -> bool {
        let sum = name.as_bytes().first_chunk::<DIGITS>();
        sum.is_none_or(|sum| self.0.contains(sum))
    }
}

/// Whether this can only be the name that we gave to a pasted file of this
/// size: the sum of the content, its length, and a short ending.
pub fn is_pasted_name(name: &str, len: u64) -> bool {
    let is_hex = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    let Some((stem, rest)) = name.split_at_checked(DIGITS) else {
        return false;
    };
    let size = format!("-{len:x}");
    let Some(ending) = rest.strip_prefix(size.as_str()) else {
        return false;
    };
    let is_ending = ending.is_empty()
        || ending.strip_prefix('.').is_some_and(|ending| {
            (1..=LONGEST_ENDING).contains(&ending.len()) && ending.bytes().all(is_plain)
        });
    stem.bytes().all(is_hex) && is_ending
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;
    use crate::{ConversationId, DraftPlace, NewFile, mock, saving::kept_name};

    #[test]
    fn only_names_that_we_give_are_ours() {
        for (name, bytes) in [
            ("Gambar.PNG", &b"satu"[..]),
            ("catatan", b"dua"),
            ("a.tar.gz", b""),
            ("salah.ending-nya", b"tiga"),
        ] {
            let kept = kept_name(name, bytes);
            assert!(is_pasted_name(&kept, bytes.len() as u64), "{kept}");
            assert!(!is_pasted_name(&kept, bytes.len() as u64 + 1), "{kept}");
        }
        for name in [
            "",
            "foto.png",
            "0123456789abcdef",
            "0123456789abcdef-",
            "0123456789abcdef-04.png",
            "0123456789abcdef-4.",
            "0123456789abcdef-4.PNG",
            "0123456789abcdef-4.png.new",
            "0123456789abcdef-4.sangatpanjang",
            "0123456789ABCDEF-4.png",
            "0123456789abcde-4.png",
            "0123456789abcdef4-4.png",
            "0123456789abcdé-4.png",
        ] {
            assert!(!is_pasted_name(name, 4), "{name}");
        }
        assert!(is_pasted_name("0123456789abcdef-4.png", 4));
    }

    #[test]
    fn a_name_is_found_wherever_it_stands() {
        let mut needed = NeededFiles::default();
        // Digits in front of it belong to something else.
        needed.note_bytes(b"\x01770123456789abcdef-4.png /files/00000000000000ff-1 abc-1");
        assert!(needed.has("0123456789abcdef-4.png"));
        assert!(needed.has("00000000000000ff-1"));
        assert!(needed.has("foto.png"), "that is not ours to judge");
        assert!(!needed.has("1123456789abcdef-4.png"));
    }

    #[test]
    fn a_workspace_and_its_file_name_what_they_need() {
        let files = Path::new("/files");
        let mut data = mock::workspace();
        let name = kept_name("a.png", b"gambar");
        let mut needed = NeededFiles::default();
        needed.note_workspace(&data, files);
        assert!(!needed.has(&name));

        let picture = NewFile::from_bytes("a.png", *b"gambar");
        data.attach(DraftPlace::Chat(ConversationId(1)), vec![picture]);
        needed.note_workspace(&data, files);
        assert!(needed.has(&name));

        // Also after it became a file, and from another workspace.
        let file = data.snapshot(files).to_bytes(UNIX_EPOCH, &[]);
        let mut again = SavedFile::read(&file, files)
            .expect("a file of ours")
            .workspace;
        assert!(again.switch_workspace(crate::WorkspaceId(1)));
        let file = again.snapshot(files).to_bytes(UNIX_EPOCH, &[]);
        let mut needed = NeededFiles::default();
        assert_eq!(needed.note_file(&file, files), Ok(()));
        assert!(needed.has(&name));
        assert!(needed.note_file(&file[..file.len() - 1], files).is_err());
    }
}
