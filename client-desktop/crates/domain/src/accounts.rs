//! Getting in without a password: an address asks for a code, the code proves
//! the address, and the address finds its workspaces and invitations. Google
//! can prove an address too. There is no server yet, so everything here stands
//! for one. Nothing but the last step
//! ([`Workspace::sign_in`], [`Workspace::accept_invitation`], or
//! [`Workspace::create_workspace_for`]) changes anything.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use crate::{
    Access, AuditEntry, AuditKind, ChatLine, Connection, Contact, Conversation, ConversationKind,
    Floor, Hair, Invite, InviteId, Look, Member, MemberId, NameProblem, Picture, Presence,
    Workspace, WorkspaceDraft, WorkspaceId, WorkspaceInfo, WorkspaceProblem, channel_name,
    chat_changes::{Fact, Value},
    invites::is_email,
    mock,
    setup::check_name,
    workspaces::Account,
};

mod google;

pub use google::{GoogleAnswer, GoogleProblem, GoogleReply, GoogleRequest};

/// Digits of a code.
pub const CODE_DIGITS: usize = 6;
/// How long someone waits before another code goes to the same address.
const RESEND_WAIT: Duration = Duration::from_secs(30);
/// Wrong codes until none counts any more.
const CHANCES: u8 = 5;
/// Codes that play a part in this mock. Any other is right.
const WRONG: &str = "000000";
const EXPIRED: &str = "111111";

/// In characters.
const LONGEST_PERSON: usize = 60;
/// For someone who chose no look yet.
const PLAIN: Look = Look {
    skin: 0,
    hair: Hair::Short,
    hair_color: 0,
    outfit: 0,
    glasses: false,
};

/// A code that went to an address. What it says is known only there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInCode {
    email: Arc<str>,
    sent: Instant,
    mistakes: u8,
}

impl SignInCode {
    pub fn email(&self) -> &Arc<str> {
        &self.email
    }

    /// Seconds until another code may be asked for.
    pub fn wait(&self, now: Instant) -> u64 {
        let left = RESEND_WAIT.saturating_sub(now.saturating_duration_since(self.sent));
        left.as_millis().div_ceil(1000).try_into().unwrap_or(0)
    }
}

/// The proof that an address belongs to someone. Only [`Workspace::check_code`]
/// and [`Workspace::check_google`] make one, and an address is one account
/// however it was proved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    email: Arc<str>,
    name: Option<Arc<str>>,
}

impl Verified {
    pub fn email(&self) -> &Arc<str> {
        &self.email
    }

    /// The name that Google knows. A code tells none.
    pub fn name(&self) -> Option<&Arc<str>> {
        self.name.as_ref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInProblem {
    NotAnAddress,
    /// There is no connection.
    Offline,
    /// The server answers with an error.
    Failing,
    /// The code has fewer digits than it should.
    Short,
    Wrong {
        /// How many more tries this code allows.
        left: u8,
    },
    Expired,
    /// There were too many wrong ones, so this code no longer counts.
    Void,
    /// The server takes no more of these for a while.
    TooMany {
        /// In seconds.
        wait: u32,
    },
    /// The server needs a later version of the application.
    Outdated,
}

/// What an address leads to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The one that was open last comes first.
    pub workspaces: Vec<WorkspaceInfo>,
    /// The newest first.
    pub invitations: Vec<Invitation>,
    /// Whoever comes in can only join, and make no workspace.
    pub is_closed: bool,
}

/// An invitation as the person who got it sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invitation {
    pub id: InviteId,
    pub workspace: Arc<str>,
    pub people: usize,
    /// Who sent it.
    pub by: Arc<str>,
    pub access: Access,
    /// The channel that a guest will see.
    pub channel: Option<Arc<str>>,
}

/// How someone new appears to others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub look: Look,
    pub photo: Option<Picture>,
}

impl Profile {
    pub fn check_name(&self) -> Result<String, NameProblem> {
        Member::check_name(&self.name)
    }
}

impl Member {
    /// The name of a person: one line that is neither blank nor too long.
    pub fn check_name(typed: &str) -> Result<String, NameProblem> {
        check_name(typed, LONGEST_PERSON)
    }

    fn newcomer(email: Arc<str>, name: &str, look: Look, photo: Option<Picture>) -> Self {
        Self {
            id: MemberId(0),
            name: name.into(),
            role: "".into(),
            access: Access::Member,
            presence: Presence::Open,
            status: None,
            quiet_until: None,
            is_quiet: false,
            away: Vec::new(),
            sees_sales: false,
            leave_quota: None,
            look,
            photo,
            contact: Contact {
                email,
                ..Contact::default()
            },
        }
    }
}

fn has_address(member: &Member, email: &str) -> bool {
    member.contact.email.to_lowercase() == email
}

impl Workspace {
    // Asking for a code, and checking it

    /// Whether a text looks like an address.
    pub fn is_email(text: &str) -> bool {
        is_email(text.trim())
    }

    /// Sends a code to an address. While the last one is on its way there, it
    /// goes on counting instead, with the mistakes made so far.
    pub fn request_code(
        &self,
        email: &str,
        last: Option<&SignInCode>,
        now: Instant,
    ) -> Result<SignInCode, SignInProblem> {
        let email = email.trim().to_lowercase();
        if !is_email(&email) {
            return Err(SignInProblem::NotAnAddress);
        }
        if let Some(last) = last.filter(|it| *it.email == *email && it.wait(now) > 0) {
            return Ok(last.clone());
        }
        self.reach_server()?;
        Ok(SignInCode {
            email: email.into(),
            sent: now,
            mistakes: 0,
        })
    }

    pub fn check_code(
        &self,
        code: &mut SignInCode,
        typed: &str,
    ) -> Result<Verified, SignInProblem> {
        let is_whole = typed.len() == CODE_DIGITS && typed.bytes().all(|it| it.is_ascii_digit());
        if !is_whole {
            return Err(SignInProblem::Short);
        }
        self.reach_server()?;
        if code.mistakes >= CHANCES {
            return Err(SignInProblem::Void);
        }
        match typed {
            WRONG => {
                code.mistakes += 1;
                Err(match CHANCES - code.mistakes {
                    0 => SignInProblem::Void,
                    left => SignInProblem::Wrong { left },
                })
            }
            EXPIRED => Err(SignInProblem::Expired),
            _ => Ok(Verified {
                email: code.email.clone(),
                name: None,
            }),
        }
    }

    fn reach_server(&self) -> Result<(), SignInProblem> {
        match self.connection {
            Connection::Online => Ok(()),
            Connection::Offline => Err(SignInProblem::Offline),
            Connection::Failing | Connection::Ended => Err(SignInProblem::Failing),
        }
    }

    // What an address finds

    /// The workspaces and the invitations of whoever has an address.
    pub fn found_by(&self, who: &Verified) -> Found {
        let mut own: Vec<_> = self.owned_by(&who.email).collect();
        own.sort_by_key(|it| std::cmp::Reverse((it.opened, it.id)));
        let mut invitations: Vec<_> = self.invitations_for(&who.email).collect();
        invitations.sort_by_key(|(_, invite)| std::cmp::Reverse((invite.at, invite.id.0)));
        Found {
            workspaces: own
                .into_iter()
                .map(|it| it.info(it.id == self.id))
                .collect(),
            invitations: invitations
                .into_iter()
                .map(|(home, invite)| home.describe(invite))
                .collect(),
            is_closed: false,
        }
    }

    /// Every workspace on this computer, of every account.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Self> {
        std::iter::once(self).chain(&self.parked)
    }

    /// The workspaces of an account, without those that no longer let it in.
    pub(crate) fn owned_by(&self, email: &str) -> impl Iterator<Item = &Self> {
        let own = self.all().filter(move |it| *it.owner == *email);
        own.filter(|it| !self.is_shut(it))
    }

    /// Whether whoever has a workspace was deactivated where they joined.
    fn is_shut(&self, own: &Self) -> bool {
        let home = self.all().find(|it| Some(it.id) == own.origin);
        home.is_some_and(|home| {
            let is_theirs = |it: &Member| has_address(it, &own.owner);
            home.former_members.iter().any(is_theirs) && !home.members.iter().any(is_theirs)
        })
    }

    fn invitations_for(&self, email: &str) -> impl Iterator<Item = (&Self, &Invite)> {
        let others = self.all().filter(move |home| *home.owner != *email);
        others.flat_map(move |home| {
            let waiting = home.invites().filter(move |it| *it.email == *email);
            waiting.map(move |invite| (home, invite))
        })
    }

    fn describe(&self, invite: &Invite) -> Invitation {
        let by = self.member(invite.by);
        let channel = invite.chat.and_then(|chat| self.conversation(chat));
        Invitation {
            id: invite.id,
            workspace: self.name.clone(),
            people: self.members.len(),
            by: by.map_or_default(|by| by.name.clone()),
            access: invite.access,
            channel: channel.map(|chat| chat.name.clone()),
        }
    }

    // The last step

    /// Lets someone into a workspace of theirs.
    pub fn sign_in(&mut self, who: &Verified, id: WorkspaceId) -> bool {
        if !self.owned_by(&who.email).any(|it| it.id == id) {
            return false;
        }
        self.let_in(&who.email);
        if self.id == id {
            self.opened = self.next_opening();
            // Nothing happened by the clock in the meantime.
            self.follow_time();
        } else {
            self.switch_workspace(id);
        }
        true
    }

    /// Turns invitations down. Whoever sent them can read that.
    pub fn decline_invitations(&mut self, who: &Verified, ids: &[InviteId]) {
        for id in ids {
            let Some((home, invite)) = self.take_invitation(&who.email, *id) else {
                continue;
            };
            let what = AuditKind::InviteDeclined(invite.email);
            let entry = AuditEntry::new(invite.by, home.now(), what);
            home.audit.push(entry);
        }
    }

    /// Joins a workspace. Whoever sent the invitation finds a new member, and
    /// the account gets a workspace of its own with the same people: without a
    /// server nothing else could be shared. `profile` counts only for someone
    /// without a workspace, and `channel` names where members begin.
    pub fn accept_invitation(
        &mut self,
        who: &Verified,
        id: InviteId,
        profile: Option<&Profile>,
        channel: &str,
    ) -> Option<WorkspaceId> {
        let person = self.person(who, profile).ok()?;
        let new = self.next_workspace();
        let (home, invite) = self.take_invitation(&who.email, id)?;
        let person = Member {
            access: invite.access,
            contact: Contact {
                email: who.email.clone(),
                ..person.contact.clone()
            },
            ..person
        };
        let me = home.admit(person, &invite);
        let mut copy = home.copy_for(me, new, &invite, channel);
        copy.owner = who.email.clone();
        self.let_in(&who.email);
        self.open(copy);
        Some(new)
    }

    /// Makes a workspace for someone who is not in yet, and opens it.
    pub fn create_workspace_for(
        &mut self,
        who: &Verified,
        profile: Option<&Profile>,
        draft: &WorkspaceDraft,
    ) -> Result<WorkspaceId, WorkspaceProblem> {
        let founder = self
            .person(who, profile)
            .map_err(WorkspaceProblem::Founder)?;
        let new = self.new_workspace(founder, who.email.clone(), draft)?;
        let id = new.id;
        self.let_in(&who.email);
        self.open(new);
        Ok(id)
    }

    /// Who someone is in the next workspace: whoever they were in the last, or
    /// else what they just said.
    fn person(&self, who: &Verified, profile: Option<&Profile>) -> Result<Member, NameProblem> {
        let last = self.owned_by(&who.email).max_by_key(|it| it.opened);
        if let Some(me) = last.and_then(|last| last.member(last.me)) {
            return Ok(Member {
                status: None,
                quiet_until: None,
                is_quiet: false,
                away: Vec::new(),
                sees_sales: false,
                leave_quota: None,
                ..me.clone()
            });
        }
        let profile = profile.ok_or(NameProblem::Missing)?;
        let name = profile.check_name()?;
        let photo = profile.photo.clone();
        Ok(Member::newcomer(
            who.email.clone(),
            &name,
            profile.look,
            photo,
        ))
    }

    /// The same for a check, before someone gave a name.
    pub(crate) fn person_or_nobody(&self, who: &Verified) -> Member {
        self.person(who, None)
            .unwrap_or_else(|_| Member::newcomer(who.email.clone(), "", PLAIN, None))
    }

    pub(crate) fn let_in(&mut self, email: &Arc<str>) {
        self.account = Account {
            email: email.clone(),
            is_signed_in: true,
        };
    }

    pub(crate) fn next_opening(&self) -> u64 {
        self.all().map(|it| it.opened).max().unwrap_or_default() + 1
    }

    pub(crate) fn next_workspace(&self) -> WorkspaceId {
        let local = self.all().filter(|it| !it.is_on_server());
        let last = local.map(|it| it.id.0).max();
        WorkspaceId(last.unwrap_or_default() + 1)
    }

    /// Ends the waiting of an invitation, and returns where it came from.
    fn take_invitation(&mut self, email: &str, id: InviteId) -> Option<(&mut Self, Invite)> {
        let mut waiting = self.invitations_for(email);
        let found = waiting.find(|(_, invite)| invite.id == id)?;
        let (home, invite) = (found.0.id, found.1.clone());
        drop(waiting);
        let clock = self.clock;
        let home = self.workspace_mut(home)?;
        home.set_clock(clock);
        home.end_invite(id);
        Some((home, invite))
    }

    fn workspace_mut(&mut self, id: WorkspaceId) -> Option<&mut Self> {
        if self.id == id {
            return Some(self);
        }
        self.parked.iter_mut().find(|it| it.id == id)
    }

    /// Adds someone who accepted an invitation. They are not here at the
    /// moment, because their own workspace is the open one.
    fn admit(&mut self, person: Member, invite: &Invite) -> MemberId {
        let known = self.members.iter().chain(&self.former_members);
        let last = known.map(|it| it.id.0).max();
        let id = MemberId(last.unwrap_or(self.id.first()) + 1);
        self.members.push(Member {
            id,
            presence: Presence::Offline,
            ..person
        });
        self.index_members();
        let what = AuditKind::Joined(id, invite.access);
        self.audit.push(AuditEntry::new(id, self.now(), what));
        let chat = invite.chat.and_then(|chat| self.conversation(chat));
        if let Some(chat) = chat.filter(|it| !it.is_archived).map(|it| it.id) {
            let facts = vec![(Fact::Member(id), Value::Is(true))];
            self.change_chat(chat, facts, Vec::new());
            self.tell_by(chat, id, ChatLine::Joined);
            self.hear_arrival(chat, id);
        }
        id
    }

    /// What a new member takes along: the name, the people, and one channel
    /// without a word in it.
    fn copy_for(&self, me: MemberId, id: WorkspaceId, invite: &Invite, channel: &str) -> Self {
        // The new member comes first, and gets the first desk.
        let mut people: Vec<_> = self.members.iter().collect();
        people.sort_by_key(|it| (it.id != me, it.id));
        let ids: Vec<_> = (id.first() + 1..)
            .map(MemberId)
            .take(people.len())
            .collect();
        let translate = |old: MemberId| {
            let ix = people.iter().position(|it| it.id == old)?;
            ids.get(ix).copied()
        };
        let members = people.iter().zip(&ids).map(|(person, new)| Member {
            id: *new,
            presence: if person.id == me {
                Presence::Open
            } else {
                person.presence
            },
            ..(*person).clone()
        });
        let my_id = MemberId(id.first() + 1);
        let mut copy = Self {
            members: members.collect(),
            floor: Arc::new(Floor::small(&ids)),
            origin: Some(self.id),
            ..Self::empty(id, &self.name, my_id, self.clock)
        };
        copy.index_members();
        let theirs = invite.chat.and_then(|chat| self.conversation(chat));
        let first = copy.next_conversation();
        let mut chat = match theirs {
            Some(chat) => Conversation {
                description: chat.description.clone(),
                managers: self.managers(chat).filter_map(translate).collect(),
                is_private: chat.is_private,
                ..Conversation::new(
                    first,
                    ConversationKind::Channel,
                    chat.name.clone(),
                    chat.members.iter().copied().filter_map(translate).collect(),
                )
            },
            None => Conversation {
                managers: translate(invite.by).into_iter().collect(),
                ..Conversation::new(
                    first,
                    ConversationKind::Channel,
                    channel_name(channel),
                    ids.clone(),
                )
            },
        };
        if !chat.members.contains(&my_id) {
            // The channel was archived meanwhile.
            chat.members.push(my_id);
        }
        copy.start(chat);
        copy.note_audit(AuditKind::Joined(my_id, invite.access));
        copy
    }

    // What replaces everything

    /// Puts the first sample in the place of everything that its account has.
    /// Other accounts keep what is theirs, and whoever is in stays in.
    #[must_use]
    pub fn with_fresh_sample(mut self) -> Self {
        let (account, clock) = (self.account.clone(), self.clock.showing(None));
        let mut next = mock::workspace();
        let parked = std::mem::take(&mut self.parked);
        let others = parked.into_iter().chain([self]);
        let is_kept = |it: &Self| *it.owner != *mock::ACCOUNT || it.link.is_some();
        let others: Vec<_> = others.filter(is_kept).collect();
        if !others.is_empty() && clock.now() > next.now() {
            // There is one clock for all, and nobody's may go back.
            next.set_clock(clock);
        }
        next.parked.extend(others);
        next.go_on_as(&account);
        next
    }

    /// Lets the account that is in here go on in data that takes the place of
    /// this one. Without a workspace there it has to sign in again. What a
    /// server keeps up to date stays as it is.
    #[must_use]
    pub fn succeeded_by(&self, mut next: Self) -> Self {
        for shared in self.all().filter(|it| it.link.is_some()) {
            next.take_shared(shared.clone());
        }
        next.go_on_as(&self.account);
        if next.leave_unlinked() {
            next
        } else {
            mock::first_start()
        }
    }

    fn take_shared(&mut self, mut shared: Self) {
        shared.set_clock(self.clock);
        if self.id == shared.id {
            shared.parked = std::mem::take(&mut self.parked);
            shared.account = self.account.clone();
            *self = shared;
        } else {
            shared.parked.clear();
            self.parked.retain(|it| it.id != shared.id);
            self.parked.push(shared);
        }
    }

    fn go_on_as(&mut self, account: &Account) {
        let last = self.owned_by(&account.email).max_by_key(|it| it.opened);
        let last = last.map(|it| it.id);
        let is_open = self.owned_by(&account.email).any(|it| it.id == self.id);
        let Some(last) = last.filter(|_| account.is_signed_in) else {
            self.sign_out();
            self.account.email = account.email.clone();
            return;
        };
        self.let_in(&account.email);
        if is_open {
            self.follow_time();
        } else {
            self.switch_workspace(last);
        }
    }

    /// Gives workspaces from before there were accounts to the one of the
    /// sample, and lets nobody in where they do not belong.
    pub(crate) fn settle_accounts(&mut self) {
        if self.owner.is_empty() {
            self.account.email = mock::ACCOUNT.into();
            self.opened = 1;
        }
        let owners = self.parked.iter_mut().map(|it| &mut it.owner);
        for owner in owners.chain([&mut self.owner]) {
            if owner.is_empty() {
                *owner = mock::ACCOUNT.into();
            }
        }
        self.account.is_signed_in &= self.account.email == self.owner;
    }
}

#[cfg(test)]
mod tests;
