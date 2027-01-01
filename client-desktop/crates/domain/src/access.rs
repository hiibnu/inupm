//! What each kind of member may do.

use inupm_protocol::Capability;

use crate::codec::stored;
use crate::{Conversation, ConversationId, MemberId, NameProblem, Workspace};

/// The part someone has in running the workspace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Access {
    Owner,
    Admin,
    #[default]
    Member,
    /// Someone from outside, who sees only the channels they were asked into.
    Guest,
}

impl Access {
    pub const ALL: [Self; 4] = [Self::Owner, Self::Admin, Self::Member, Self::Guest];

    pub const fn may(self, what: Permission) -> bool {
        match what {
            Permission::SeeOpenPlaces
            | Permission::CreateChannels
            | Permission::MakeRules
            | Permission::SetUpProjects
            | Permission::ManageTeams
            | Permission::ManageEmoji => !matches!(self, Self::Guest),
            Permission::InvitePeople
            | Permission::ManageMembers
            | Permission::ManageRooms
            | Permission::ConnectApps => {
                matches!(self, Self::Owner | Self::Admin)
            }
            Permission::ManageOwners => matches!(self, Self::Owner),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// Open channels, their projects, and the goals of the company.
    SeeOpenPlaces,
    CreateChannels,
    SetUpProjects,
    /// The teams that a message can call.
    ManageTeams,
    /// The emoji of the company.
    ManageEmoji,
    MakeRules,
    InvitePeople,
    ConnectApps,
    /// The rooms that meetings take, where a server has them.
    ManageRooms,
    ManageMembers,
    ManageOwners,
}

impl Permission {
    /// What a server has to know for it.
    const fn needs(self) -> Option<Capability> {
        Some(match self {
            Self::SeeOpenPlaces => return None,
            Self::CreateChannels => Capability::Channels,
            Self::SetUpProjects => Capability::Projects,
            Self::ManageTeams => Capability::Teams,
            Self::ManageEmoji => Capability::Emoji,
            Self::MakeRules => Capability::Automation,
            Self::ConnectApps => Capability::Apps,
            Self::ManageRooms => Capability::MeetingRooms,
            Self::InvitePeople => Capability::Invitations,
            Self::ManageMembers | Self::ManageOwners => Capability::Members,
        })
    }

    pub const ALL: [Self; 11] = [
        Self::SeeOpenPlaces,
        Self::CreateChannels,
        Self::SetUpProjects,
        Self::ManageTeams,
        Self::ManageEmoji,
        Self::MakeRules,
        Self::InvitePeople,
        Self::ConnectApps,
        Self::ManageRooms,
        Self::ManageMembers,
        Self::ManageOwners,
    ];
}

impl Workspace {
    /// What the current member is here.
    pub fn access(&self) -> Access {
        self.access_of(self.me)
    }

    pub fn access_of(&self, id: MemberId) -> Access {
        self.member(id)
            .map_or(Access::Guest, |member| member.access)
    }

    /// Whether the current member may do something.
    pub fn may(&self, what: Permission) -> bool {
        let is_offered = what.needs().is_none_or(|it| self.offers(it));
        is_offered && self.access().may(what)
    }

    /// Whether the current member may change what projects set up: statuses,
    /// fields, templates, and tags.
    pub(crate) fn check_set_up(&self) -> Result<(), NameProblem> {
        if self.may(Permission::SetUpProjects) {
            Ok(())
        } else {
            Err(NameProblem::NotAllowed)
        }
    }

    /// The conversation to begin with: the first one of the current member, or
    /// any that they may read.
    pub fn first_conversation(&self) -> Option<ConversationId> {
        let mine = self.joined_conversations().next();
        let any = || self.visible_conversations().next();
        mine.or_else(any).map(|chat: &Conversation| chat.id)
    }
}

stored! {
    enum Access { Owner, Admin, Member, Guest }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProjectId, mock};

    #[test]
    fn everyone_may_do_what_those_below_them_may() {
        for what in Permission::ALL {
            let allowed: Vec<_> = Access::ALL.iter().map(|access| access.may(what)).collect();
            assert!(allowed[0]);
            assert!(allowed.is_sorted_by(|a, b| a >= b), "{what:?}");
        }
    }

    #[test]
    fn a_guest_creates_no_channel_and_sets_up_no_project() {
        let mut data = mock::workspace();
        let project = data.projects()[0].id;
        let stage = data.stage_for(project, crate::TaskStatus::Blocked);
        let tag = data.used_tags()[0].id;
        let ix = data.member_ix[&data.me];
        data.members[ix].access = Access::Guest;
        let draft = crate::ChannelDraft {
            name: "baru".into(),
            ..Default::default()
        };
        assert_eq!(data.create_channel(&draft), Err(NameProblem::NotAllowed));
        assert!(data.recolor_stage(stage, Some(3)).is_none());
        assert!(!data.move_stage(stage, true));
        assert!(data.delete_tag(tag).is_none());
        let kind = crate::FieldKind::Text;
        let field = data.add_field(project, "Ukuran", kind);
        assert_eq!(field, Err(NameProblem::NotAllowed));
        data.members[ix].access = Access::Member;
        assert!(data.create_channel(&draft).is_ok());
        assert!(data.recolor_stage(stage, Some(3)).is_some());
    }

    #[test]
    fn a_guest_leaves_teams_and_emoji_alone() {
        let mut data = mock::workspace();
        let me = data.me;
        let ix = data.member_ix[&me];
        let team = data.teams()[0].id;
        let emoji = data.custom_emoji()[0].id;
        let picture = data.custom_emoji()[0].picture.clone();
        let gone = data.custom_emoji()[1].id;
        assert!(data.delete_emoji(gone));
        let before = data.delete_team(team).expect("there");
        data.members[ix].access = Access::Guest;
        let refused = Err(NameProblem::NotAllowed);
        let teams = data.teams.clone();
        assert!(!data.restore_team(&before));
        assert_eq!(data.create_team("baru", &[me]), refused);
        let other = data.teams()[0].id;
        assert!(data.change_team(other, "baru", &[me]).is_err());
        assert!(data.delete_team(other).is_none());
        assert_eq!(data.teams, teams);
        let refused = Err(crate::EmojiProblem::NotAllowed);
        assert_eq!(data.add_emoji("baru", picture.clone()), refused);
        assert!(!data.delete_emoji(emoji) && !data.restore_emoji(gone));
        assert_eq!(data.custom_emoji().len(), 1);

        data.members[ix].access = Access::Member;
        assert!(data.restore_team(&before) && data.restore_emoji(gone));
        assert!(data.create_team("baru", &[me]).is_ok());
        assert!(data.add_emoji("baru", picture).is_ok());
        assert!(data.delete_team(team).is_some() && data.delete_emoji(emoji));
    }

    #[test]
    fn a_guest_sees_only_their_channels_and_the_projects_in_them() {
        let mut data = mock::workspace();
        let open = ConversationId(6);
        assert!(data.is_visible(open) && data.project(ProjectId(3)).is_some());
        let quarter = crate::Quarter::of(data.now());
        assert!(data.goals(quarter).count() > 0);
        let ix = data.member_ix[&data.me];
        data.members[ix].access = Access::Guest;
        assert!(!data.is_visible(open) && data.is_visible(ConversationId(1)));
        assert!(data.join_channel(open).is_none());
        assert_eq!(data.goals(quarter).count(), 0);
        let linked: Vec<_> = data
            .joined_conversations()
            .filter_map(|chat| chat.project)
            .collect();
        assert_ne!(linked, []);
        for project in data.projects() {
            assert!(project.is_private() || linked.contains(&project.id));
        }
        assert!(
            data.tasks()
                .all(|task| data.project(task.project).is_some())
        );
    }
}
