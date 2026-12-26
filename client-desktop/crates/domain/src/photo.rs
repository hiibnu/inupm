//! The photo that people choose for their profile.

use inupm_protocol::{Capability, ProfileField, files::FilePurpose};

use crate::{MemberId, Picture, Workspace};

/// A photo that its member took away, to undo that.
#[derive(Clone, Debug)]
pub struct RemovedPhoto {
    member: MemberId,
    photo: Picture,
}

impl Workspace {
    /// Like the name, it changes only in this workspace. The next one that the
    /// account makes or joins begins with it.
    pub fn set_my_photo(&mut self, photo: Picture) {
        if !self.offers(Capability::Photo) {
            return;
        }
        let file = self.offer_picture(&photo, FilePurpose::Photo);
        if self.tells(Capability::Photo, ProfileField::Photo { file }) {
            self.edit_me(|me| me.photo = Some(photo));
        }
    }

    pub fn remove_my_photo(&mut self) -> Option<RemovedPhoto> {
        self.member(self.me)?.photo.as_ref()?;
        if !self.tells(Capability::Photo, ProfileField::Photo { file: None }) {
            return None;
        }
        let mut photo = None;
        self.edit_me(|me| photo = me.photo.take());
        photo.map(|photo| RemovedPhoto {
            member: self.me,
            photo,
        })
    }

    /// Takes back [`Self::remove_my_photo`], unless there is a newer one by now
    /// or another workspace is open.
    pub fn restore_my_photo(&mut self, removed: RemovedPhoto) -> bool {
        let me = self.member(self.me);
        let may_return = me.is_some_and(|me| me.id == removed.member && me.photo.is_none());
        if may_return {
            // A server may have thrown it away meanwhile, so it goes there again.
            self.set_my_photo(removed.photo);
        }
        may_return
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PictureFormat, WorkspaceDraft, WorkspaceId, mock};

    fn photo(last: u8) -> Picture {
        Picture::read(vec![0xFF, 0xD8, 0xFF, last]).expect("a picture")
    }

    fn mine(data: &Workspace) -> Option<&Picture> {
        data.member(data.me()).and_then(|me| me.photo.as_ref())
    }

    #[test]
    fn a_removed_photo_returns_unless_there_is_a_newer_one() {
        let mut data = mock::workspace();
        assert!(mine(&data).is_none() && data.remove_my_photo().is_none());
        data.set_my_photo(photo(1));
        assert_eq!(mine(&data).map(|it| it.format), Some(PictureFormat::Jpeg));
        let removed = data.remove_my_photo().expect("a photo");
        assert!(mine(&data).is_none());
        assert!(data.restore_my_photo(removed.clone()));
        assert_eq!(mine(&data), Some(&photo(1)));

        data.set_my_photo(photo(2));
        assert!(!data.restore_my_photo(removed));
        assert_eq!(mine(&data), Some(&photo(2)));
    }

    #[test]
    fn a_photo_changes_here_and_goes_along_to_a_new_workspace() {
        let mut data = mock::workspace();
        data.set_my_photo(photo(1));
        let removed = data.clone().remove_my_photo().expect("a photo");
        data.switch_workspace(WorkspaceId(1));
        assert!(mine(&data).is_none());
        assert!(!data.restore_my_photo(removed) && mine(&data).is_none());

        data.switch_workspace(WorkspaceId(0));
        let draft = WorkspaceDraft {
            name: "Toko".into(),
            emails: String::new(),
            channel: "umum".into(),
            project: "Toko".into(),
        };
        data.create_workspace(&draft).expect("complete");
        assert_eq!(mine(&data), Some(&photo(1)));
        data.set_my_photo(photo(2));
        data.switch_workspace(WorkspaceId(0));
        assert_eq!(mine(&data), Some(&photo(1)));
    }
}
