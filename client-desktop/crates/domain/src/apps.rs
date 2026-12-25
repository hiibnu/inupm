//! Services that could post into channels. None of them is connected in this
//! mock: an app only posts the samples that someone asks it for.

use crate::codec::stored;
use std::sync::Arc;

use crate::{
    AppId, AuditKind, Conversation, ConversationId, MemberId, MessagePath, Moment, NameProblem,
    Permission, Robot, SetupChange, Workspace,
    setup::{Entry, check_name},
};

/// In characters.
const LONGEST_NAME: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    Calendar,
    Drive,
    Code,
    /// Anything that can send a message to an address.
    Webhook,
}

impl Service {
    pub const ALL: [Self; 4] = [Self::Calendar, Self::Drive, Self::Code, Self::Webhook];
}

/// A service in one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub id: AppId,
    pub service: Service,
    pub name: Arc<str>,
    pub chat: ConversationId,
    pub by: MemberId,
    pub at: Moment,
    is_gone: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppDraft {
    pub service: Service,
    pub name: String,
    pub chat: Option<ConversationId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppProblem {
    NoName,
    LongName,
    NoChannel,
    NotAllowed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppTrait {
    /// The name and the channel.
    Plan(Arc<str>, ConversationId),
    IsGone(bool),
}

impl Entry for App {
    type Id = AppId;
    type Trait = AppTrait;

    fn id(&self) -> AppId {
        self.id
    }

    fn aspect(of: &AppTrait) -> u64 {
        match of {
            AppTrait::Plan(..) => 0,
            AppTrait::IsGone(_) => 1,
        }
    }

    fn swap(&mut self, to: AppTrait) -> Option<AppTrait> {
        Some(match to {
            AppTrait::Plan(name, chat) => AppTrait::Plan(
                std::mem::replace(&mut self.name, name),
                std::mem::replace(&mut self.chat, chat),
            ),
            AppTrait::IsGone(to) => AppTrait::IsGone(std::mem::replace(&mut self.is_gone, to)),
        })
    }
}

impl App {
    pub fn is_gone(&self) -> bool {
        self.is_gone
    }
}

impl Workspace {
    /// The apps in channels that the current member may see, the oldest first.
    pub fn apps(&self) -> impl Iterator<Item = &App> {
        let apps = self.robots.apps.items.iter();
        apps.filter(|app| !app.is_gone && self.is_visible(app.chat))
    }

    /// Also finds one that was removed, because its messages stay.
    pub fn app(&self, id: AppId) -> Option<&App> {
        self.robots.apps.get(id)
    }

    /// Where a webhook would listen. Its host belongs to nobody.
    pub fn app_address(&self, id: AppId) -> String {
        let code = (id.0 + self.id.0 * 977).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        format!("https://hooks.inupm.example/{code:016x}")
    }

    /// Whether an app can post into a channel: the current member is in it, and
    /// it is open.
    fn check_app(&self, draft: &AppDraft) -> Result<(Arc<str>, ConversationId), AppProblem> {
        if !self.may(Permission::ConnectApps) {
            return Err(AppProblem::NotAllowed);
        }
        let name = check_name(&draft.name, LONGEST_NAME).map_err(|problem| match problem {
            NameProblem::TooLong => AppProblem::LongName,
            _ => AppProblem::NoName,
        })?;
        let chat = draft.chat.filter(|id| {
            let chat = self.conversation(*id);
            chat.is_some_and(Conversation::is_channel) && self.can_write(*id)
        });
        Ok((name.into(), chat.ok_or(AppProblem::NoChannel)?))
    }

    pub fn add_app(&mut self, draft: &AppDraft) -> Result<(AppId, SetupChange), AppProblem> {
        let (name, chat) = self.check_app(draft)?;
        let id = AppId(self.robots.apps.next_id());
        let app = App {
            id,
            service: draft.service,
            name,
            chat,
            by: self.me,
            at: self.now(),
            is_gone: true,
        };
        self.robots.apps.items.push(app);
        let change = self.robots.apps.change(id, AppTrait::IsGone(false));
        self.note_audit(AuditKind::AppAdded(id));
        change
            .map(|ticket| (id, SetupChange::App(ticket)))
            .ok_or(AppProblem::NotAllowed)
    }

    /// Changes the name or the channel. Nothing comes back if both are so
    /// already.
    pub fn edit_app(
        &mut self,
        id: AppId,
        draft: &AppDraft,
    ) -> Result<Option<SetupChange>, AppProblem> {
        let (name, chat) = self.check_app(draft)?;
        let change = self.robots.apps.change(id, AppTrait::Plan(name, chat));
        Ok(change.map(SetupChange::App))
    }

    pub fn remove_app(&mut self, id: AppId) -> Option<SetupChange> {
        if !self.may(Permission::ConnectApps) {
            return None;
        }
        let change = self.robots.apps.change(id, AppTrait::IsGone(true))?;
        self.note_audit(AuditKind::AppRemoved(id));
        Some(SetupChange::App(change))
    }

    pub(crate) fn undo_app(&mut self, ticket: usize) -> bool {
        let Some(id) = self.robots.apps.undo(ticket) else {
            return false;
        };
        let is_gone = self.app(id).is_some_and(App::is_gone);
        let mut entries = self.audit();
        let was_gone = entries.find_map(|entry| match entry.what {
            AuditKind::AppAdded(it) if it == id => Some(false),
            AuditKind::AppRemoved(it) if it == id => Some(true),
            _ => None,
        });
        drop(entries);
        if was_gone != Some(is_gone) {
            self.note_audit(if is_gone {
                AuditKind::AppRemoved(id)
            } else {
                AuditKind::AppAdded(id)
            });
        }
        true
    }

    /// Lets an app post a sample, as if its service had sent it.
    pub fn post_as_app(&mut self, id: AppId, body: &str) -> Option<MessagePath> {
        let app = self.app(id).filter(|app| !app.is_gone)?;
        let (chat, body) = (app.chat, body.trim());
        if body.is_empty() || !self.can_write(chat) {
            return None;
        }
        self.speak(chat, None, Robot::App(id).actor(), body)
    }
}

stored! {
    struct App { id, service, name, chat, by, at, is_gone }
}

stored! {
    enum Service { Calendar, Drive, Code, Webhook }
    enum AppTrait { Plan(one, two), IsGone(it) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    const LAUNCH: ConversationId = ConversationId(1);

    fn draft(name: &str) -> AppDraft {
        AppDraft {
            service: Service::Webhook,
            name: name.into(),
            chat: Some(LAUNCH),
        }
    }

    #[test]
    fn an_app_posts_under_its_own_name() {
        let mut data = mock::workspace();
        let (id, _) = data.add_app(&draft(" Pemantau  suhu ")).expect("complete");
        data.mark_read(LAUNCH);
        let path = data
            .post_as_app(id, " Ruang dingin 9 derajat ")
            .expect("said");
        let message = data.message_at(path).expect("it is there");
        assert_eq!(&*message.body, "Ruang dingin 9 derajat");
        let author = message.author;
        assert_eq!(author.robot(), Some(Robot::App(id)));
        assert_eq!(
            data.actor_name(author).map(|it| &**it),
            Some("Pemantau suhu")
        );
        // Nobody answers a machine, and nobody can put words in its mouth.
        assert!(!data.has_cue() && !data.edit_message(path, "Lain"));
        let deleted = data.delete_message(path).expect("whoever runs apps may");
        assert!(data.message_at(path).is_none() && data.restore_message(&deleted));
        assert_eq!(data.message_at(path).map(|it| it.author), Some(author));
    }

    #[test]
    fn adding_changing_and_removing_can_be_taken_back() {
        let mut data = mock::workspace();
        let before = data.apps().count();
        let (id, added) = data.add_app(&draft("Pemantau")).expect("complete");
        let edited = data.edit_app(id, &draft("Suhu")).expect("complete");
        let removed = data.remove_app(id).expect("it is there");
        assert!(data.post_as_app(id, "Halo").is_none());
        assert!(data.remove_app(id).is_none());
        assert!(data.undo_setup(removed));
        assert_eq!(data.apps().count(), before + 1);
        assert!(data.undo_setup(edited.expect("another name")));
        assert_eq!(data.app(id).map(|it| &*it.name), Some("Pemantau"));
        assert!(data.undo_setup(added));
        assert_eq!(data.apps().count(), before);
    }

    #[test]
    fn an_app_needs_a_name_and_a_channel_one_can_write_in() {
        let mut data = mock::workspace();
        assert_eq!(data.add_app(&draft(" ")), Err(AppProblem::NoName));
        let mut other = draft("Suhu");
        for chat in [None, Some(ConversationId(6)), Some(ConversationId(102))] {
            other.chat = chat;
            assert_eq!(data.add_app(&other), Err(AppProblem::NoChannel));
        }
        let (id, _) = data.add_app(&draft("Suhu")).expect("complete");
        data.set_archived(LAUNCH, true).expect("a manager");
        assert!(data.post_as_app(id, "Halo").is_none());
    }
}
