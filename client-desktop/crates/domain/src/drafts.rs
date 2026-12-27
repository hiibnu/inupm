//! What the current member wrote but did not send yet.

use crate::codec::stored;
use std::{borrow::Cow, sync::Arc};

use crate::{
    Attachment, ConversationId, FileId, MOST_FILES, MessageId, Moment, NewFile, TaskId, Workspace,
    files::words_or_names, keep::put_back,
};

/// Where a draft will go once it is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DraftPlace {
    Chat(ConversationId),
    /// The replies to a message.
    Thread(ConversationId, MessageId),
    /// The comments on a task.
    Task(TaskId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub place: DraftPlace,
    pub text: Arc<str>,
    pub files: Vec<Attachment>,
    /// When it was changed last.
    pub at: Moment,
    pub(crate) order: u64,
}

impl Draft {
    /// The words, or the names of the files if there are none.
    pub fn words(&self) -> Cow<'_, str> {
        words_or_names(&self.text, &self.files)
    }
}

impl Workspace {
    pub fn draft(&self, place: DraftPlace) -> Option<&Draft> {
        self.drafts.iter().find(|draft| draft.place == place)
    }

    /// Every draft that can be opened, the one changed last first. Those of a
    /// deleted task or thread and of a channel out of sight wait for its
    /// return.
    pub fn drafts(&self) -> impl Iterator<Item = &Draft> {
        let drafts = self.drafts.iter().rev();
        drafts.filter(|draft| self.is_in_reach(draft.place))
    }

    pub(crate) fn is_in_reach(&self, place: DraftPlace) -> bool {
        match place {
            DraftPlace::Chat(chat) => self.is_visible(chat),
            DraftPlace::Thread(chat, message) => {
                self.is_visible(chat) && self.message(chat, message).is_some()
            }
            DraftPlace::Task(task) => self.task(task).is_some(),
        }
    }

    /// Keeps what was written. Blank text without files leaves no draft. Returns
    /// whether a draft came or went, because the text alone changes with every
    /// key.
    pub fn set_draft(&mut self, place: DraftPlace, text: &str) -> bool {
        let old = self.drop_draft(place);
        let was_there = old.is_some();
        let words = |text: &str| !text.trim().is_empty();
        let is_same = match &old {
            Some(old) => *old.text == *text || !words(&old.text) && !words(text),
            None => !words(text),
        };
        if !is_same {
            self.note_draft(place, false);
        }
        let files = old.map_or_default(|draft| draft.files);
        self.fill_draft(place, text, files) != was_there
    }

    /// Returns whether there is something to keep.
    fn fill_draft(&mut self, place: DraftPlace, text: &str, files: Vec<Attachment>) -> bool {
        if text.trim().is_empty() && files.is_empty() {
            return false;
        }
        let draft = Draft {
            place,
            text: text.into(),
            files,
            at: self.now(),
            order: self.next_keep(),
        };
        self.drafts.push(draft);
        true
    }

    /// Adds files to what is being written, as many as still fit. Returns how
    /// many that were.
    pub fn attach(&mut self, place: DraftPlace, mut files: Vec<NewFile>) -> usize {
        let there = self.draft(place).map_or(0, |draft| draft.files.len());
        files.truncate(MOST_FILES.saturating_sub(there));
        let count = files.len();
        let files = self.name_files(files);
        self.put_in_draft(place, files);
        count
    }

    /// Files keep the order of their IDs.
    pub(crate) fn put_in_draft(&mut self, place: DraftPlace, files: Vec<Attachment>) -> bool {
        if files.is_empty() {
            return false;
        }
        let old = self.drop_draft(place);
        let (text, mut all) = old.map_or_default(|draft| (draft.text, draft.files));
        all.extend(files);
        all.sort_by_key(|file| file.id);
        all.dedup_by_key(|file| file.id);
        self.fill_draft(place, &text, all)
    }

    /// Takes one file out of what is being written.
    pub(crate) fn detach(&mut self, place: DraftPlace, id: FileId) -> Option<Attachment> {
        let draft = self.drafts.iter_mut().find(|draft| draft.place == place)?;
        let ix = draft.files.iter().position(|file| file.id == id)?;
        let file = draft.files.remove(ix);
        if draft.files.is_empty() && draft.text.trim().is_empty() {
            self.drop_draft(place);
        }
        Some(file)
    }

    /// Ends a draft that is being sent and returns its files.
    pub fn take_draft(&mut self, place: DraftPlace) -> Vec<Attachment> {
        self.discard_draft(place)
            .map_or_default(|draft| draft.files)
    }

    /// Lets someone go on with a message that was not sent after all, unless
    /// they are writing another one there.
    pub(crate) fn resume(&mut self, place: DraftPlace, text: &str, files: Vec<Attachment>) -> bool {
        let is_free = self.draft(place).is_none();
        if is_free {
            self.note_draft(place, true);
        }
        is_free && self.fill_draft(place, text, files)
    }

    /// Also on the other devices of the member.
    pub fn discard_draft(&mut self, place: DraftPlace) -> Option<Draft> {
        let draft = self.drop_draft(place)?;
        self.note_draft(place, true);
        Some(draft)
    }

    /// Shows what the server has. The files belong to this device.
    pub(crate) fn show_draft(&mut self, place: DraftPlace, text: &str, at: Option<Moment>) -> bool {
        let known = self.draft(place);
        let is_same = known.map_or("", |it| &*it.text) == text;
        if is_same && known.is_none_or(|it| at.is_none_or(|at| it.at == at)) {
            return false;
        }
        let files = self.drop_draft(place).map_or_default(|it| it.files);
        self.fill_draft(place, text, files);
        if let Some((draft, at)) = self
            .drafts
            .last_mut()
            .filter(|it| it.place == place)
            .zip(at)
        {
            draft.at = at;
        }
        true
    }

    pub(crate) fn drop_draft(&mut self, place: DraftPlace) -> Option<Draft> {
        let ix = self.drafts.iter().position(|draft| draft.place == place)?;
        Some(self.drafts.remove(ix))
    }

    /// Takes back [`Self::discard_draft`], unless something else was written
    /// there since.
    pub fn restore_draft(&mut self, draft: Draft) -> bool {
        let place = draft.place;
        let is_back =
            self.draft(place).is_none() && put_back(&mut self.drafts, draft, |draft| draft.order);
        if is_back {
            self.note_draft(place, true);
        }
        is_back
    }
}

stored! {
    struct Draft { place, text, files, at, order }
}

stored! {
    enum DraftPlace { Chat(it), Thread(one, two), Task(it) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MessagePath, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    /// Private, and the current member is in it.
    const FINANCE: ConversationId = ConversationId(4);
    const CHAT: DraftPlace = DraftPlace::Chat(LAUNCH);

    fn places(workspace: &Workspace) -> Vec<DraftPlace> {
        workspace.drafts().map(|draft| draft.place).collect()
    }

    /// The mock without what is being written in it.
    fn empty() -> Workspace {
        let mut data = mock::workspace();
        data.drafts.clear();
        data
    }

    #[test]
    fn only_the_first_and_the_last_letter_make_a_difference() {
        let mut workspace = mock::workspace();
        assert!(!workspace.set_draft(CHAT, " \n"));
        assert!(workspace.set_draft(CHAT, "H"));
        assert!(!workspace.set_draft(CHAT, "Halo "));
        assert_eq!(&*workspace.draft(CHAT).expect("a draft").text, "Halo ");
        assert!(workspace.set_draft(CHAT, " "));
        assert_eq!(workspace.draft(CHAT), None);
    }

    #[test]
    fn the_draft_changed_last_comes_first() {
        let mut workspace = empty();
        let finance = DraftPlace::Chat(FINANCE);
        workspace.set_draft(CHAT, "satu");
        workspace.set_draft(finance, "dua");
        assert_eq!(places(&workspace), [finance, CHAT]);
        workspace.set_draft(CHAT, "satu lagi");
        assert_eq!(places(&workspace), [CHAT, finance]);
    }

    #[test]
    fn discarded_drafts_return_to_their_places_in_any_order() {
        let task = DraftPlace::Task(mock::workspace().tasks().next().expect("a task").id);
        let all = [CHAT, DraftPlace::Chat(FINANCE), task];
        for order in [[0, 1], [1, 0]] {
            let mut workspace = mock::workspace();
            for place in all {
                workspace.set_draft(place, "Halo");
            }
            let before = places(&workspace);
            let gone = [0, 1].map(|ix| workspace.discard_draft(all[ix]).expect("a draft"));
            for ix in order {
                assert!(workspace.restore_draft(gone[ix].clone()));
                assert!(!workspace.restore_draft(gone[ix].clone()));
            }
            assert_eq!(places(&workspace), before);
        }
    }

    #[test]
    fn undo_never_replaces_newer_words() {
        let mut workspace = mock::workspace();
        workspace.set_draft(CHAT, "lama");
        let gone = workspace.discard_draft(CHAT).expect("a draft");
        workspace.set_draft(CHAT, "baru");
        assert!(!workspace.restore_draft(gone));
        assert_eq!(&*workspace.draft(CHAT).expect("a draft").text, "baru");
    }

    #[test]
    fn a_draft_waits_while_its_place_is_gone() {
        let mut workspace = empty();
        let message = workspace.post(LAUNCH, "Catatan").expect("it was sent");
        let task = workspace.tasks().next().expect("a task").id;
        let thread = DraftPlace::Thread(LAUNCH, message);
        let all = [DraftPlace::Task(task), thread, DraftPlace::Chat(FINANCE)];
        for place in all {
            workspace.set_draft(place, "Halo");
        }
        let deleted_task = workspace.delete_task(task).expect("deleted");
        let path = MessagePath::in_chat(LAUNCH, message);
        let deleted_message = workspace.delete_message(path).expect("deleted");
        let left = workspace.leave_chat(FINANCE).expect("it can be left");
        assert_eq!(places(&workspace), []);
        workspace.restore_task(&deleted_task);
        workspace.restore_message(&deleted_message);
        workspace.undo_chat_change(&left);
        assert_eq!(places(&workspace), [all[2], all[1], all[0]]);
    }
}
