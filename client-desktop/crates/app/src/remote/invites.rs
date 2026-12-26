//! Invitations of the open workspace, which only managers see. Nothing of them
//! is ever on the disk.

use gpui_kit::{Context, Task};
use inupm_domain::{ConversationId, InviteDraft, InviteId, WorkspaceId, sync::Replica};
use inupm_protocol::{
    self as wire, Done, Invitations, Invite, Invited, LinkChange, LinkRequest, workspaces,
};

use super::{Failure, Remote, account::language};

/// The last answer, and how many questions there were. An answer that was
/// overtaken by a later one says nothing any more.
#[derive(Default)]
pub struct Asked {
    list: Option<(WorkspaceId, Invitations)>,
    heard: u64,
    next: u64,
}

impl Remote {
    /// `None` until the server told them.
    pub fn invites(&self, of: WorkspaceId) -> Option<&Invitations> {
        let list = self.asked.list.as_ref();
        list.filter(|(whose, _)| *whose == of).map(|(_, list)| list)
    }

    fn question(&mut self) -> Option<(wire::WorkspaceId, u64)> {
        self.asked.next += 1;
        let open = self.replica.as_ref().map(Replica::id_on_server)?;
        Some((open, self.asked.next))
    }

    fn hear_list(
        &mut self,
        (whose, number): (wire::WorkspaceId, u64),
        list: Invitations,
        cx: &mut Context<Self>,
    ) {
        if number > self.asked.heard {
            self.asked.heard = number;
            self.asked.list = Some((whose.into(), list));
            cx.notify();
        }
    }

    pub fn ask_invites(&mut self, cx: &mut Context<Self>) -> Task<Result<(), Failure>> {
        let Some(question) = self.question() else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let asked = self.get(&workspaces::invitations(question.0), cx);
        Self::follow_list(question, asked, cx)
    }

    /// Asks people in. `emails` were checked already.
    pub fn invite(
        &mut self,
        draft: &InviteDraft,
        emails: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Invited, Failure>> {
        let Some(question) = self.question() else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let invite = Invite {
            emails,
            access: draft.access.into(),
            channel: draft.chat.and_then(ConversationId::on_wire),
            language: language(cx),
        };
        let asked = self.post(&workspaces::invitations(question.0), &invite, cx);
        cx.spawn(async move |this, cx| {
            let answer = asked.await?;
            if let Invited::Sent(list) = &answer {
                // An error means that the application ends.
                _ = this.update(cx, |this, cx| this.hear_list(question, list.clone(), cx));
            }
            Ok(answer)
        })
    }

    pub fn send_invite_again(
        &mut self,
        id: InviteId,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        self.change_invites(cx, |workspace| {
            Some(workspaces::invitation_resend(workspace, id.on_wire()?))
        })
    }

    pub fn withdraw_invite(
        &mut self,
        id: InviteId,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        self.change_invites(cx, |workspace| {
            Some(workspaces::invitation_withdraw(workspace, id.on_wire()?))
        })
    }

    fn change_invites(
        &mut self,
        cx: &mut Context<Self>,
        path: impl FnOnce(wire::WorkspaceId) -> Option<String>,
    ) -> Task<Result<(), Failure>> {
        let question = self.question();
        let Some((question, path)) = question.and_then(|it| Some((it, path(it.0)?))) else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let asked = self.post(&path, &Done {}, cx);
        Self::follow_list(question, asked, cx)
    }

    pub fn change_link(
        &mut self,
        to: LinkChange,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let Some(question) = self.question() else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let path = workspaces::invitation_link(question.0);
        let asked = self.post(&path, &LinkRequest { to }, cx);
        Self::follow_list(question, asked, cx)
    }

    fn follow_list(
        question: (wire::WorkspaceId, u64),
        asked: Task<Result<Invitations, Failure>>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        cx.spawn(async move |this, cx| {
            let list = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| this.hear_list(question, list, cx));
            Ok(())
        })
    }
}
