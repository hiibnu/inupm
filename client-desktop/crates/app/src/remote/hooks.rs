//! Repositories at GitHub that are connected to channels of the open workspace,
//! which only managers see. What comes holds secrets, so it stays here and never
//! goes into the workspace, which is written to the disk.

use gpui_kit::{Context, Task};
use inupm_domain::{ConversationId, Permission, WorkspaceId, sync::Replica};
use inupm_protocol::{
    self as wire, Done, GithubConnected, GithubHook, GithubHooks, HookId, NewGithubHook, github,
};

use super::{Failure, Phase, Remote, Stop};

/// The last answer, and how many questions there were. An answer that was
/// overtaken by a later one says nothing any more.
#[derive(Default)]
pub struct Hooks {
    list: Option<(WorkspaceId, Vec<GithubHook>)>,
    heard: u64,
    next: u64,
}

impl Hooks {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

impl Remote {
    /// `None` until the server told them.
    pub fn hooks(&self, of: WorkspaceId) -> Option<&[GithubHook]> {
        let list = self.hooks.list.as_ref();
        list.filter(|(whose, _)| *whose == of)
            .map(|(_, list)| &list[..])
    }

    pub(super) fn open_on_server(&self) -> Option<wire::WorkspaceId> {
        self.replica.as_ref().map(Replica::id_on_server)
    }

    /// Whether what only some may read of a workspace may be here now.
    pub(super) fn may_hold(&self, of: WorkspaceId, needed: Permission, cx: &Context<Self>) -> bool {
        let data = self.workspace.read(cx);
        data.id() == of
            && data.may(needed)
            && !matches!(self.phase, Phase::Stopped(Stop::Unavailable))
    }

    /// Call after every change of the workspace.
    pub(super) fn drop_hooks_out_of_reach(&mut self, cx: &Context<Self>) {
        let whose = self.hooks.list.as_ref().map(|it| it.0);
        if whose.is_some_and(|of| !self.may_hold(of, Permission::ConnectApps, cx)) {
            self.hooks.list = None;
        }
    }

    fn hear_hooks(
        &mut self,
        of: wire::WorkspaceId,
        number: u64,
        hooks: Vec<GithubHook>,
        cx: &mut Context<Self>,
    ) {
        if number <= self.hooks.heard || !self.may_hold(of.into(), Permission::ConnectApps, cx) {
            return;
        }
        self.hooks.heard = number;
        let list = Some((of.into(), hooks));
        if self.hooks.list != list {
            self.hooks.list = list;
            cx.notify();
        }
    }

    pub fn ask_hooks(&mut self, cx: &mut Context<Self>) -> Task<Result<(), Failure>> {
        let Some(open) = self.open_on_server() else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let number = self.hooks.number();
        let asked = self.get::<GithubHooks>(&github::hooks(open), cx);
        cx.spawn(async move |this, cx| {
            let list = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| this.hear_hooks(open, number, list.hooks, cx));
            Ok(())
        })
    }

    pub fn connect_github(
        &mut self,
        channel: ConversationId,
        cx: &mut Context<Self>,
    ) -> Task<Result<GithubConnected, Failure>> {
        let Some((open, channel)) = self.open_on_server().zip(channel.on_wire()) else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let asked = self.post(&github::hooks(open), &NewGithubHook { channel }, cx);
        cx.spawn(async move |this, cx| {
            let answer = asked.await?;
            if let GithubConnected::Made { hooks, .. } = &answer {
                // An error means that the application ends.
                _ = this.update(cx, |this, cx| this.hear_change(open, hooks.clone(), cx));
            }
            Ok(answer)
        })
    }

    /// Another secret, and the old one ends in the same moment.
    pub fn renew_hook(&mut self, id: HookId, cx: &mut Context<Self>) -> Task<Result<(), Failure>> {
        self.change_hooks(cx, |workspace| github::hook_renew(workspace, id))
    }

    pub fn remove_hook(&mut self, id: HookId, cx: &mut Context<Self>) -> Task<Result<(), Failure>> {
        self.change_hooks(cx, |workspace| github::hook_remove(workspace, id))
    }

    fn change_hooks(
        &mut self,
        cx: &mut Context<Self>,
        path: impl FnOnce(wire::WorkspaceId) -> String,
    ) -> Task<Result<(), Failure>> {
        let Some(open) = self.open_on_server() else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let asked = self.post::<GithubHooks>(&path(open), &Done {}, cx);
        cx.spawn(async move |this, cx| {
            let list = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| this.hear_change(open, list.hooks, cx));
            Ok(())
        })
    }

    /// The list after a change counts more than any question that was asked
    /// meanwhile, because that may have been answered before the change.
    fn hear_change(
        &mut self,
        of: wire::WorkspaceId,
        hooks: Vec<GithubHook>,
        cx: &mut Context<Self>,
    ) {
        let number = self.hooks.number();
        self.hear_hooks(of, number, hooks, cx);
    }
}
