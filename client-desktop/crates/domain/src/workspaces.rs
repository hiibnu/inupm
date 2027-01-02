//! The workspaces of one person, and signing in to them. One of them is open at
//! a time and holds the others.

use crate::codec::stored;
use std::{collections::HashMap, sync::Arc};

use crate::{
    Access, AuditKind, Conversation, ConversationKind, Floor, InviteDraft, InviteLink,
    InviteProblem, Member, MemberId, NameProblem, Project, ProjectId, Verified, WorkClock,
    Workspace, WorkspaceId,
    calls::Served,
    channel_name,
    chat_changes::ChatLog,
    colleagues::Company,
    delivery::Connection,
    finds::Finds,
    held_tasks::HeldTasks,
    ledger::Ledger,
    projects::{self, prefix_of},
    quiet::Quiet,
    robots::Robots,
    setup::{Setup, check_name},
    shelves::Arrangement,
    sync::Wishes,
    tags::TagLog,
    uploads::Uploads,
    windows::Windows,
    workspace::WIB,
};

/// In characters. It stands above the sidebar.
const LONGEST_NAME: usize = 32;

/// Servers count their workspaces from here on, so they never meet the ID of one
/// that is only on this computer.
const FIRST_ON_SERVER: u64 = 1 << 31;

/// Whoever uses the application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Account {
    pub email: Arc<str>,
    pub is_signed_in: bool,
}

/// What a list of workspaces shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceInfo {
    pub id: WorkspaceId,
    pub name: Arc<str>,
    pub people: usize,
    /// What the current member is there.
    pub access: Access,
    /// How many conversations have something new.
    pub unread: usize,
    pub is_open: bool,
}

/// What it takes to begin a workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceDraft {
    pub name: String,
    /// May be empty. See [`InviteDraft::emails`].
    pub emails: String,
    pub channel: String,
    pub project: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceProblem {
    /// Whoever makes it has no name yet.
    Founder(NameProblem),
    Name(NameProblem),
    Emails(InviteProblem),
    Channel(NameProblem),
    Project(NameProblem),
}

impl WorkspaceId {
    /// Every ID in a workspace is above this one, so that an old one never
    /// means something in another workspace.
    pub(crate) const fn first(self) -> u64 {
        match self.0.checked_sub(FIRST_ON_SERVER) {
            // Only what has no server yet still counts here. Far above what any
            // local workspace gets to, and below the end of all counters.
            Some(place) => (1 << 54) + (place << 22),
            None => self.0 * 10_000_000,
        }
    }

    /// What someone has open before they are in any workspace of a server. No
    /// server gives this ID to one.
    pub(crate) const VACANT: Self = Self(1 << 32);

    /// Whether a server decides about it, or else this computer alone.
    pub const fn is_on_server(self) -> bool {
        self.0 >= FIRST_ON_SERVER
    }
}

impl WorkspaceDraft {
    pub fn check_name(&self) -> Result<String, WorkspaceProblem> {
        check_name(&self.name, LONGEST_NAME).map_err(WorkspaceProblem::Name)
    }

    fn check_channel(&self) -> Result<String, WorkspaceProblem> {
        let name = channel_name(&self.channel);
        if name.is_empty() {
            return Err(WorkspaceProblem::Channel(NameProblem::Missing));
        }
        Ok(name)
    }

    /// The checked names of the workspace, the channel, and the project.
    pub fn names(&self) -> Result<[String; 3], WorkspaceProblem> {
        Ok([
            self.check_name()?,
            self.check_channel()?,
            self.check_project()?,
        ])
    }

    fn check_project(&self) -> Result<String, WorkspaceProblem> {
        check_name(&self.project, projects::LONGEST_NAME).map_err(WorkspaceProblem::Project)
    }

    /// Checks the first channel and the first project.
    pub fn check_places(&self) -> Result<(), WorkspaceProblem> {
        self.check_channel()?;
        self.check_project()?;
        Ok(())
    }
}

impl Workspace {
    /// A workspace with nothing and nobody in it.
    pub(crate) fn empty(id: WorkspaceId, name: &str, me: MemberId, clock: WorkClock) -> Self {
        let first = id.first();
        Self {
            id,
            name: name.into(),
            me,
            clock: clock.showing(id.is_on_server().then_some(WIB)),
            members: Vec::new(),
            member_ix: HashMap::new(),
            former_members: Vec::new(),
            staff_log: Ledger::default(),
            invites: Vec::new(),
            invite_link: InviteLink::default(),
            audit: Vec::new(),
            conversations: Vec::new(),
            projects: Vec::new(),
            tasks: HeldTasks::default(),
            task_order: Vec::new(),
            next_task: first + 1,
            next_entry: first + 1,
            tags: Vec::new(),
            tag_log: TagLog::default(),
            step_log: HashMap::new(),
            spent_numbers: HashMap::new(),
            task_claims: Vec::new(),
            last_names: HashMap::new(),
            late_steps: Vec::new(),
            late_comments: Vec::new(),
            bonds: Vec::new(),
            bond_log: Ledger::default(),
            spot_log: Ledger::default(),
            parent_log: Ledger::default(),
            inbox: Vec::new(),
            floor: Arc::new(Floor::small(&[])),
            next_message: first + 1,
            sections: Vec::new(),
            next_section: 1,
            arrangement: Arrangement::of(&[]),
            chat_log: ChatLog::default(),
            connection: Connection::Online,
            has_lost_call: false,
            outbox: Vec::new(),
            saved: Vec::new(),
            drafts: Vec::new(),
            draft_marks: Vec::new(),
            other_words: Vec::new(),
            scheduled: Vec::new(),
            docs: Vec::new(),
            thread_marks: Vec::new(),
            teams: Vec::new(),
            emoji: Vec::new(),
            recent_emoji: Vec::new(),
            next_keep: first,
            setup: Setup::new(&[]),
            quiet: Quiet::default(),
            arrivals: Vec::new(),
            company: Company::default(),
            calls: Vec::new(),
            meetings: Vec::new(),
            rooms: Vec::new(),
            holidays: Vec::new(),
            recent_searches: Vec::new(),
            robots: Robots::default(),
            parked: Vec::new(),
            owner: "".into(),
            origin: None,
            opened: 0,
            utc_offset: WIB,
            link: None,
            wishes: Wishes::default(),
            served: Served::default(),
            windows: Windows::default(),
            uploads: Uploads::default(),
            finds: Finds::default(),
            account: Account {
                email: "".into(),
                is_signed_in: true,
            },
        }
    }

    pub fn id(&self) -> WorkspaceId {
        self.id
    }

    pub(crate) fn info(&self, is_open: bool) -> WorkspaceInfo {
        let chats = self.joined_conversations();
        WorkspaceInfo {
            id: self.id,
            name: self.name.clone(),
            people: self.members.len(),
            access: self.access(),
            unread: chats
                .filter(|chat| chat.is_unread() && !chat.is_muted())
                .count(),
            is_open,
        }
    }

    /// Every workspace of the account that is in, the oldest first. What others
    /// on this computer have stays out of it.
    pub fn workspaces(&self) -> Vec<WorkspaceInfo> {
        let own = self.owned_by(&self.account.email);
        // Without its server nobody can go on in it.
        let own = own.filter(|it| !it.is_on_server() || it.link.is_some());
        let mut all: Vec<_> = own.map(|it| it.info(it.id == self.id)).collect();
        all.sort_by_key(|it| it.id);
        all
    }

    /// Opens another workspace in the place of this one. Nothing that points
    /// into this one means anything afterwards. A call ends, because nobody
    /// could hang up any more.
    pub fn switch_workspace(&mut self, id: WorkspaceId) -> bool {
        let is_own = self
            .owned_by(&self.account.email)
            .any(|other| other.id == id);
        let ix = self.parked.iter().position(|other| other.id == id);
        let Some(ix) = ix.filter(|_| is_own) else {
            return false;
        };
        let next = self.parked.remove(ix);
        self.open(next);
        true
    }

    pub(crate) fn open(&mut self, mut next: Self) {
        self.hang_up();
        self.has_lost_call = false;
        self.company.forget_moment();
        next.opened = self.next_opening();
        next.set_clock(self.clock);
        next.account = self.account.clone();
        // It is that of the computer, but a server has its own.
        if next.is_on_server() == self.is_on_server() {
            next.connection = self.connection;
        }
        next.parked = std::mem::take(&mut self.parked);
        let mut old = std::mem::replace(self, next);
        // Whoever asked goes with the screen.
        old.finds.clear();
        self.parked.push(old);
        self.follow_clock();
        // Nothing goes out of a workspace that is not open.
        self.send_due();
    }

    /// Checks everything about a new workspace.
    pub fn check_workspace(&self, draft: &WorkspaceDraft) -> Result<(), WorkspaceProblem> {
        draft.check_name()?;
        self.check_first_invites(draft, None)?;
        draft.check_places()
    }

    /// Checks whom someone wants to ask into a new workspace, if anyone. `who`
    /// makes it, or else the current member does.
    pub fn check_first_invites(
        &self,
        draft: &WorkspaceDraft,
        who: Option<&Verified>,
    ) -> Result<(), WorkspaceProblem> {
        match who {
            Some(who) => self.check_invites_of(self.person_or_nobody(who), who.email(), draft),
            None => match self.member(self.me) {
                Some(me) => self.check_invites_of(me.clone(), &self.owner, draft),
                None => Ok(()),
            },
        }
    }

    fn check_invites_of(
        &self,
        founder: Member,
        owner: &Arc<str>,
        draft: &WorkspaceDraft,
    ) -> Result<(), WorkspaceProblem> {
        if draft.emails.trim().is_empty() {
            return Ok(());
        }
        let mut blank = Self::empty(WorkspaceId(0), "", MemberId(1), self.clock);
        blank.owner = owner.clone();
        blank.members.push(founder.founding(MemberId(1)));
        blank.index_members();
        let invites = InviteDraft {
            emails: draft.emails.clone(),
            ..InviteDraft::default()
        };
        blank
            .check_invite(&invites)
            .map_err(WorkspaceProblem::Emails)?;
        Ok(())
    }

    /// Makes a workspace with its first channel and project, and opens it.
    pub fn create_workspace(
        &mut self,
        draft: &WorkspaceDraft,
    ) -> Result<WorkspaceId, WorkspaceProblem> {
        let founder = self.member(self.me).cloned();
        let founder = founder.ok_or(WorkspaceProblem::Founder(NameProblem::Missing))?;
        let new = self.new_workspace(founder, self.account.email.clone(), draft)?;
        let id = new.id;
        self.open(new);
        Ok(id)
    }

    /// A workspace with its first channel and project, which nobody opened yet.
    pub(crate) fn new_workspace(
        &self,
        founder: Member,
        owner: Arc<str>,
        draft: &WorkspaceDraft,
    ) -> Result<Self, WorkspaceProblem> {
        let name = draft.check_name()?;
        self.check_invites_of(founder.clone(), &owner, draft)?;
        draft.check_places()?;
        let id = self.next_workspace();
        let me = MemberId(id.first() + 1);
        let mut new = Self::empty(id, &name, me, self.clock);
        new.owner = owner;
        new.members.push(founder.founding(me));
        new.index_members();
        new.floor = Arc::new(Floor::small(&[me]));
        let project = draft.check_project()?;
        let prefix = prefix_of(&project);
        let first = ProjectId(id.first() + 1);
        new.projects.push(Project::new(first, project, prefix));
        new.setup = Setup::new(&new.projects);
        let first_chat = new.next_conversation();
        let chat = Conversation::new(
            first_chat,
            ConversationKind::Channel,
            draft.check_channel()?,
            vec![me],
        );
        new.start(Conversation {
            managers: vec![me],
            project: new.projects.first().map(|project| project.id),
            ..chat
        });
        new.note_audit(AuditKind::Created);
        if !draft.emails.trim().is_empty() {
            let invites = InviteDraft {
                emails: draft.emails.clone(),
                ..InviteDraft::default()
            };
            new.invite(&invites).map_err(WorkspaceProblem::Emails)?;
        }
        Ok(new)
    }

    // The account

    /// The address that someone signed in with.
    pub fn account_email(&self) -> &Arc<str> {
        &self.account.email
    }

    pub fn is_signed_in(&self) -> bool {
        self.account.is_signed_in
    }

    /// Whether signing out ends anything here. The session of a server is not
    /// that of this computer.
    pub fn can_sign_out(&self) -> bool {
        !self.is_on_server()
    }

    /// Closes everything until someone signs in again. Everything stays.
    pub fn sign_out(&mut self) -> bool {
        self.hang_up();
        self.company.forget_moment();
        std::mem::replace(&mut self.account.is_signed_in, false)
    }
}

impl Member {
    /// The same person as the owner of a new workspace.
    fn founding(self, id: MemberId) -> Self {
        Self {
            id,
            access: Access::Owner,
            quiet_until: None,
            is_quiet: false,
            away: Vec::new(),
            sees_sales: false,
            leave_quota: None,
            status: None,
            ..self
        }
    }
}

stored! {
    struct Account { email, is_signed_in }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DraftPlace, TaskDraft, mock};

    const FIRST: WorkspaceId = WorkspaceId(0);
    const SECOND: WorkspaceId = WorkspaceId(1);

    fn draft() -> WorkspaceDraft {
        WorkspaceDraft {
            name: " Toko  Senja ".into(),
            emails: "rina@contoh.id".into(),
            channel: "Tim Toko".into(),
            project: "Pembukaan toko".into(),
        }
    }

    #[test]
    fn switching_there_and_back_changes_nothing() {
        let mut data = mock::workspace();
        let chat = data.conversations()[0].id;
        data.set_draft(DraftPlace::Chat(chat), "Setengah jadi");
        let ids = |data: &Workspace| data.workspaces().iter().map(|it| it.id).collect::<Vec<_>>();
        assert_eq!(ids(&data), [FIRST, SECOND]);
        assert!(!data.switch_workspace(FIRST) && data.switch_workspace(SECOND));
        assert_eq!((data.id(), ids(&data).len()), (SECOND, 2));
        assert!(data.conversation(chat).is_none());
        assert_eq!(data.access(), Access::Guest);
        assert!(data.switch_workspace(FIRST));
        let draft = data.draft(DraftPlace::Chat(chat));
        assert_eq!(draft.map(|it| &*it.text), Some("Setengah jadi"));
    }

    #[test]
    fn no_id_means_something_in_two_workspaces() {
        let mut data = mock::workspace();
        let chats: Vec<_> = data.conversations().iter().map(|it| it.id).collect();
        let tasks: Vec<_> = data.tasks().map(|it| it.id).collect();
        let members: Vec<_> = data.members().iter().map(|it| it.id).collect();
        let projects: Vec<_> = data.projects().iter().map(|it| it.id).collect();
        data.switch_workspace(SECOND);
        assert!(data.tasks().count() > 0 && data.members().len() > 1);
        assert!(chats.iter().all(|id| data.conversation(*id).is_none()));
        assert!(tasks.iter().all(|id| data.task(*id).is_none()));
        assert!(members.iter().all(|id| data.member(*id).is_none()));
        assert!(projects.iter().all(|id| data.project(*id).is_none()));
    }

    #[test]
    fn a_new_workspace_has_what_it_needs_to_begin() {
        let mut data = mock::workspace();
        let id = data.create_workspace(&draft()).expect("complete");
        assert_eq!((data.id(), &**data.name()), (id, "Toko Senja"));
        assert_eq!(data.access(), Access::Owner);
        assert_eq!(data.workspaces().len(), 3);
        assert_eq!(data.invites().count(), 1);
        let chat = data.first_conversation().expect("a channel");
        let project = data.projects()[0].id;
        assert_eq!(data.channel_project(chat), Some(project));
        assert!(data.post(chat, "Halo").is_some());
        let task = TaskDraft {
            title: "Cat dinding".into(),
            ..TaskDraft::blank(project, data.me())
        };
        let task = data.create_task(&task).expect("a title");
        assert_eq!(data.task(task).map(|it| &*it.key), Some("PT-1"));
        assert!(
            data.floor()
                .desks
                .iter()
                .any(|it| it.owner == Some(data.me()))
        );
        let other = data.create_channel(&crate::ChannelDraft {
            name: "kedua".into(),
            ..Default::default()
        });
        assert!(other.is_ok());
        assert!(data.switch_workspace(FIRST) && data.conversation(chat).is_none());
    }

    #[test]
    fn an_incomplete_workspace_is_not_made() {
        type Case = (fn(&mut WorkspaceDraft, &str), WorkspaceProblem);
        let mut data = mock::workspace();
        let me = data.member(data.me()).expect("me").contact.email.clone();
        let cases: [Case; 5] = [
            (
                |it, _| it.name = " ".into(),
                WorkspaceProblem::Name(NameProblem::Missing),
            ),
            (
                |it, _| it.emails = "rina".into(),
                WorkspaceProblem::Emails(InviteProblem::Wrong("rina".into())),
            ),
            (
                |it, me| it.emails = me.into(),
                WorkspaceProblem::Emails(InviteProblem::Member(me.to_lowercase())),
            ),
            (
                |it, _| it.channel = "?".into(),
                WorkspaceProblem::Channel(NameProblem::Missing),
            ),
            (
                |it, _| it.project = String::new(),
                WorkspaceProblem::Project(NameProblem::Missing),
            ),
        ];
        for (change, problem) in cases {
            let mut draft = draft();
            change(&mut draft, &me);
            assert_eq!(data.create_workspace(&draft), Err(problem));
        }
        assert_eq!((data.id(), data.workspaces().len()), (FIRST, 2));
        let alone = WorkspaceDraft {
            emails: "  ".into(),
            ..draft()
        };
        assert!(data.create_workspace(&alone).is_ok());
    }

    #[test]
    fn signing_out_keeps_everything() {
        let mut data = mock::workspace();
        assert!(data.is_signed_in());
        assert!(data.sign_out() && !data.sign_out());
        assert!(!mock::sign_in(&mut data, "bima") && !data.is_signed_in());
        assert!(mock::sign_in(&mut data, " Bima.Saputra@Arunika.example "));
        assert_eq!(&**data.account_email(), mock::ACCOUNT);
        data.switch_workspace(SECOND);
        assert_eq!(&**data.account_email(), mock::ACCOUNT);
        assert!(data.tasks().count() > 0);
    }

    #[test]
    fn a_key_begins_with_the_name_of_the_project() {
        for (name, prefix) in [
            ("Pembukaan toko", "PT"),
            ("Gudang", "GUD"),
            ("Satu dua tiga empat", "SDT"),
            ("?", "PX"),
            ("2026 Rencana", "REN"),
            ("Audit 2026", "AUD"),
            ("Toko 24 jam", "TJ"),
            ("B2B", "BB"),
            ("Énergi", "NER"),
            ("X", "XX"),
        ] {
            assert_eq!(prefix_of(name), prefix);
        }
    }
}
