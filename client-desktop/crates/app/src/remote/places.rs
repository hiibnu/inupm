//! The workspaces of the account: opening one, and coming into another.

use gpui_kit::{App, Context, Task};
use inupm_domain::{
    Access, Invitation, InviteId, Workspace, WorkspaceId, WorkspaceInfo, sync::Replica,
};
use inupm_protocol::{
    self as wire, CommandId, Decline, Done, InvitationKey, Invite, Invited, Join, LookAt,
    Membership, NewWorkspace, Secret, Snapshot, http, workspaces,
};
use serde::{Serialize, de::DeserializeOwned};

use super::{
    Failure, Phase, Remote, RemoteEvent, Reply, Stop,
    account::{language, read_invitation},
    current,
    mailbox::mailbox,
    random,
};
use crate::store;

/// Every workspace that someone can switch to, on a server or only here.
pub fn workspaces(data: &Workspace, cx: &App) -> Vec<WorkspaceInfo> {
    match current(cx) {
        Some(remote) => remote.read(cx).workspaces(data),
        None => data.workspaces(),
    }
}

/// Whether whoever is here may make another workspace. What the server said when
/// the run began can be older than what is known of the workspaces.
pub fn can_create(data: &Workspace, cx: &App) -> bool {
    current(cx).is_none_or(|remote| {
        let remote = remote.read(cx);
        let mut all = remote.workspaces(data).into_iter();
        !remote.is_closed || all.any(|it| it.access == Access::Owner)
    })
}

/// What the server says about a workspace of the session.
pub(super) fn info(of: &Membership) -> WorkspaceInfo {
    WorkspaceInfo {
        id: of.workspace.into(),
        name: of.name.as_str().into(),
        people: of.people as usize,
        access: of.access.into(),
        unread: 0,
        is_open: false,
    }
}

impl Remote {
    /// Every workspace of the session, and the open one also if it no longer
    /// belongs to them.
    pub fn workspaces(&self, data: &Workspace) -> Vec<WorkspaceInfo> {
        let open = self.replica.as_ref().filter(|it| it.has_content());
        let open = open.map(Replica::workspace);
        let shown = data.workspaces();
        let mut all: Vec<_> = self.memberships.iter().map(info).collect();
        for known in shown.into_iter().filter(|it| it.id.is_on_server()) {
            match all.iter_mut().find(|it| it.id == known.id) {
                Some(it) => {
                    it.name = known.name;
                    it.people = known.people;
                    it.access = known.access;
                    it.unread = known.unread;
                }
                None if Some(known.id) == open => all.push(known),
                None => {}
            }
        }
        for it in &mut all {
            it.is_open = Some(it.id) == open;
        }
        all.sort_by_key(|it| it.id);
        all
    }

    /// What someone turned down on the way in counts once they are in.
    pub fn turn_down(&mut self, ids: Vec<InviteId>) {
        self.turned_down = ids;
    }

    /// Opens a workspace: at once if there is a copy, and otherwise as soon as
    /// the server sent it. Until then everything stays as it is.
    pub fn enter(&mut self, id: WorkspaceId, cx: &mut Context<Self>) -> Reply<Result<(), Failure>> {
        let is_open = |it: &Replica| it.workspace() == id && it.has_content();
        if self.replica.as_ref().is_some_and(is_open) {
            cx.emit(RemoteEvent::Ready);
            return Reply::Now(Ok(()));
        }
        let mut all = self.memberships.iter();
        let place = all.find(|it| WorkspaceId::from(it.workspace) == id);
        let Some((workspace, me)) = place.map(|it| (it.workspace, it.member)) else {
            return Reply::Now(Err(Failure::Unavailable));
        };
        let waiting = self.others.iter().position(|it| it.is_of(workspace, me));
        let known = match waiting {
            Some(ix) => Some(self.others.remove(ix)),
            None => store::read_copy(self.address.server(), Some((workspace, me)), cx),
        };
        let mut copy = known.unwrap_or_else(|| {
            let server = self.address.server().clone();
            Replica::new(server, workspace, me)
        });
        if copy.has_content() {
            return Reply::Now(self.open_copy(copy, cx));
        }
        let Some(session) = self.session else {
            return Reply::Now(Err(Failure::SignedOut));
        };
        let path = http::snapshot(workspace);
        let asked = self.asker.snapshot::<Snapshot>(path, session);
        let era = self.era;
        Reply::Later(cx.spawn(async move |this, cx| {
            let all = asked.await;
            let opened = this.update(cx, |this, cx| {
                let all = this.take_answer(all, session, era, cx)?;
                let loaded = this.workspace.update(cx, |data, _| copy.load(data, all));
                loaded.map_err(|_| Failure::Failing)?;
                this.open_copy(copy, cx)
            });
            // Then the application ends.
            opened.unwrap_or(Err(Failure::Unreachable))
        }))
    }

    /// Puts a copy in the place of the open one, which goes on sending what
    /// waits in it.
    fn open_copy(&mut self, copy: Replica, cx: &mut Context<Self>) -> Result<(), Failure> {
        self.workspace.update(cx, |data, _| data.leave_drafts());
        self.notice(cx);
        self.hang_up(cx);
        if let Some(mut old) = self.replica.take() {
            if !old.is_saved()
                && let Err(error) = store::save_left_copy(&old, cx)
            {
                store::report(&error, cx);
                self.replica = Some(old);
                // It may hold what still has to be sent.
                self.others.push(copy);
                return Err(Failure::Failing);
            }
            old.saved(old.revision());
            if old.workspace() != copy.workspace() {
                self.others.push(old);
            }
        }
        self.replica = Some(copy);
        self.is_stale = false;
        self.behind = None;
        self.remember_open(cx);
        let declined = std::mem::take(&mut self.turned_down);
        self.decline(&declined, cx);
        cx.emit(RemoteEvent::Ready);
        let is_over = matches!(self.stopped(), Some(Stop::SignedOut | Stop::Outdated));
        if !is_over {
            self.pauses.0.reset();
            self.phase = Phase::Idle;
            self.go_on(cx);
        }
        self.keep(cx);
        Ok(())
    }

    /// An answer for an account that is gone says nothing to the next one, and
    /// the end of an earlier session is not the end of this one.
    fn take_answer<T>(
        &mut self,
        answer: Result<T, Failure>,
        session: Secret,
        era: u64,
        cx: &mut Context<Self>,
    ) -> Result<T, Failure> {
        if self.era != era {
            return Err(Failure::SignedOut);
        }
        if let Err(failure) = &answer
            && self.session == Some(session)
        {
            self.heed(*failure, cx);
        }
        answer
    }

    /// A single request with the session.
    pub fn post<T: DeserializeOwned + Send + 'static>(
        &self,
        path: &str,
        body: &(impl Serialize + 'static),
        cx: &mut Context<Self>,
    ) -> Task<Result<T, Failure>> {
        let Some(session) = self.session else {
            return Task::ready(Err(Failure::SignedOut));
        };
        let asked = self.asker.post(path, Some(session), body);
        self.await_answer(asked, session, cx)
    }

    pub fn get<T: DeserializeOwned + Send + 'static>(
        &self,
        path: &str,
        cx: &mut Context<Self>,
    ) -> Task<Result<T, Failure>> {
        let Some(session) = self.session else {
            return Task::ready(Err(Failure::SignedOut));
        };
        let asked = self.asker.get(path, Some(session));
        self.await_answer(asked, session, cx)
    }

    fn await_answer<T: 'static>(
        &self,
        asked: impl Future<Output = Result<T, Failure>> + 'static,
        session: Secret,
        cx: &mut Context<Self>,
    ) -> Task<Result<T, Failure>> {
        let era = self.era;
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let taken = this.update(cx, |this, cx| this.take_answer(answer, session, era, cx));
            // Then the application ends.
            taken.unwrap_or(Err(Failure::Unreachable))
        })
    }

    /// Some failures of one request are true for everything.
    fn heed(&mut self, failure: Failure, cx: &mut Context<Self>) {
        match failure {
            Failure::SignedOut => self.stop(Stop::SignedOut, cx),
            Failure::Outdated => self.stop(Stop::Outdated, cx),
            _ => {}
        }
    }

    // Coming in

    /// Reads what someone pasted. An error says that it is no link of this
    /// server, and nobody was asked.
    pub fn read_link(&self, pasted: &str) -> Result<Secret, LinkProblem> {
        let end = pasted.trim().rsplit_once(workspaces::INVITATION_PAGE);
        if let Some((server, _)) = end
            && !self.address.is_at(server)
        {
            return Err(LinkProblem::Elsewhere);
        }
        workspaces::read_invitation(pasted).ok_or(LinkProblem::NoLink)
    }

    pub fn look(&self, token: Secret, cx: &mut Context<Self>) -> Task<Result<Invitation, Failure>> {
        let asked = self.post::<wire::Invitation>(workspaces::LOOK, &LookAt { token }, cx);
        cx.spawn(async move |_, _| {
            // The one behind a link has no ID, and nobody asks for it.
            let found = asked.await?;
            let id = found.id.map_or(InviteId(0), Into::into);
            Ok(read_invitation(id, &found))
        })
    }

    pub fn join(
        &mut self,
        invitation: InvitationKey,
        person: String,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let asked = self.post(workspaces::JOIN, &Join { invitation, person }, cx);
        self.come_into(asked, cx, move |this, _, _| {
            this.invitations.retain(|it| match (invitation, it.id) {
                (InvitationKey::Id { id }, Some(known)) => id != known,
                _ => true,
            });
        })
    }

    /// Makes a workspace, opens it, and then asks people into it.
    pub fn create(
        &mut self,
        new: &NewWorkspace,
        emails: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let asked = self.post(workspaces::WORKSPACES, new, cx);
        let key = new.key;
        self.come_into(asked, cx, move |this, membership, cx| {
            // The same one again only opens it.
            if this.made.replace(key) == Some(key) || emails.is_empty() {
                return;
            }
            let invite = Invite {
                emails,
                access: Access::Member.into(),
                channel: None,
                language: language(cx),
            };
            let path = workspaces::invitations(membership.workspace);
            let asked = this.post::<Invited>(&path, &invite, cx);
            this.run_errand(cx, async move |this, cx| {
                if !matches!(asked.await, Ok(Invited::Sent(_))) {
                    // An error means that the application ends.
                    _ = this.update(cx, |_, cx| cx.emit(RemoteEvent::NobodyInvited));
                }
            });
        })
    }

    /// Whether it worked is learned even if nobody waits any more. Then the
    /// workspace is in the list, and does not open by itself.
    fn come_into(
        &mut self,
        asked: Task<Result<Membership, Failure>>,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &Membership, &mut Context<Self>) + 'static,
    ) -> Task<Result<(), Failure>> {
        let (tell, mut heard) = mailbox(1);
        self.run_errand(cx, async move |this, cx| {
            let answer = asked.await;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                if let Ok(membership) = &answer {
                    this.learn_membership(membership, cx);
                    then(this, membership, cx);
                }
                // False means that nobody waits any more.
                _ = tell.send(answer.map(|it| it.workspace));
            });
        });
        cx.spawn(async move |this, cx| {
            let answer = heard.next().await;
            let workspace = answer.unwrap_or(Err(Failure::Unreachable))?;
            match this.update(cx, |this, cx| this.enter(workspace.into(), cx)) {
                Ok(Reply::Now(opened)) => opened,
                Ok(Reply::Later(opening)) => opening.await,
                // Then the application ends.
                Err(_) => Err(Failure::Unreachable),
            }
        })
    }

    fn learn_membership(&mut self, new: &Membership, cx: &mut Context<Self>) {
        self.memberships.retain(|it| it.workspace != new.workspace);
        self.memberships.push(new.clone());
        self.memberships.sort_by_key(|it| it.workspace);
        let all = self.memberships.clone();
        self.change_account(cx, |account| account.know(all));
        cx.notify();
    }

    /// Turns invitations down. If that does not arrive they show up again.
    pub fn decline(&mut self, ids: &[InviteId], cx: &mut Context<Self>) {
        for id in ids.iter().filter_map(|id| id.on_wire()) {
            self.invitations.retain(|it| it.id != Some(id));
            let asked = self.post::<Done>(workspaces::DECLINE, &Decline { id }, cx);
            self.run_errand(cx, async move |_, _| {
                _ = asked.await;
            });
        }
    }
}

/// Why nobody can be asked about what someone pasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkProblem {
    NoLink,
    /// It belongs to another server.
    Elsewhere,
}

/// Names one new workspace, however often it is asked for.
pub fn new_key() -> Option<CommandId> {
    random().map(CommandId::from_bytes)
}
