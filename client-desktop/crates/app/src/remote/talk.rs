//! What goes both ways over the open connection besides deliveries: parts of
//! histories, who writes, and who is there. See `backend/docs/ARCHITECTURE.md`,
//! sections 20 and 23.

use std::time::{Duration, Instant};

use gpui_kit::Context;
use inupm_domain::{Capability, MessagePath, TalkPlace, real_time, sync::Replica};
use inupm_protocol::{
    ClientFrame, Lane, MemberId, Page,
    limits::{TYPING_COUNTS, TYPING_EVERY},
};

use super::{Phase, Remote};

/// The last frame that said this person writes.
pub(super) type Said = Option<Instant>;

impl Remote {
    fn live(&self) -> Option<u64> {
        match self.phase {
            Phase::Live(number) => Some(number),
            _ => None,
        }
    }

    /// Asks for whatever the screen misses. What does not fit now goes with one
    /// of the next answers.
    pub(super) fn ask_for_more(&mut self, cx: &Context<Self>) {
        let (Some(number), Some(network)) = (self.live(), &self.network) else {
            return;
        };
        let Some(replica) = &mut self.replica else {
            return;
        };
        while let Some((request, load)) = replica.next_load() {
            if !network.say(number, ClientFrame::Load { request, load }) {
                // The connection is over, and the next one asks for all again.
                return;
            }
        }
        if self.looking.is_none()
            && let Some(wait) = replica.next_look()
        {
            self.looking = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                // An error means that the application ends.
                _ = this.update(cx, |this, cx| {
                    this.looking = None;
                    this.notice(cx);
                });
            }));
        }
    }

    pub(super) fn hear_page(&mut self, page: Page, cx: &mut Context<Self>) {
        // It is from the same connection as every delivery, so it cannot be
        // from another history.
        if self
            .step(cx, |replica, data| replica.page(data, page))
            .is_err()
        {
            self.pause(cx);
        }
    }

    /// Ends the connection, with everything that was only true as long as it
    /// was open.
    pub(super) fn hang_up(&mut self, cx: &mut Context<Self>) {
        if let Some(network) = &self.network {
            network.cut();
        }
        if self.live().is_some() {
            self.phase = Phase::Idle;
        }
        self.typing = None;
        self.looking = None;
        self.said = None;
        // An error is not possible, because nothing comes from the server.
        _ = self.step(cx, |replica, data| Ok(replica.disconnected(data)));
    }

    pub(super) fn hear_presence(
        &mut self,
        is_whole: bool,
        came: &[MemberId],
        left: &[MemberId],
        cx: &mut Context<Self>,
    ) {
        // An error is not possible, because nothing of it is checked.
        _ = self.step(cx, |replica, data| {
            Ok(replica.hear_presence(data, is_whole, came, left))
        });
    }

    pub(super) fn hear_typing(&mut self, lane: Lane, who: MemberId, cx: &mut Context<Self>) {
        let Some(replica) = &self.replica else {
            return;
        };
        let is_shown = self.workspace.update(cx, |data, cx| {
            let is_shown = replica.hear_typing(data, lane, who);
            if is_shown {
                cx.notify();
            }
            is_shown
        });
        if !is_shown || self.typing.is_some() {
            return;
        }
        // Runs only while somebody writes.
        self.typing = Some(cx.spawn(async move |this, cx| {
            loop {
                let next = this.update(cx, |this, cx| {
                    let next = this.forget_typing(cx);
                    if next.is_none() {
                        this.typing = None;
                    }
                    next
                });
                let Ok(Some(wait)) = next else {
                    return;
                };
                cx.background_executor().timer(wait).await;
            }
        }));
    }

    /// Returns how long to wait until the next one is over.
    fn forget_typing(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        let now = real_time();
        self.workspace.update(cx, |data, cx| {
            if data.forget_typing(Some(now)) {
                cx.notify();
            }
            let left = data.typing_until()?.unix_millis() - now.unix_millis();
            let left = u64::try_from(left).unwrap_or(0).max(1);
            // A clock that was set back must not keep it for longer.
            Some(Duration::from_millis(left.min(TYPING_COUNTS * 1000)))
        })
    }

    /// Lets drafts go to the other devices once nobody writes in them.
    pub(super) fn rest_drafts(&mut self, cx: &mut Context<Self>) {
        let now = real_time();
        let next = self.workspace.update(cx, |data, _| data.rest_drafts(now));
        self.resting = next.map(|wait| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                // An error means that the application ends.
                _ = this.update(cx, Self::notice);
            })
        });
    }

    /// A key changed what this person writes there.
    pub fn write_at(&mut self, place: TalkPlace, cx: &Context<Self>) {
        let (Some(number), Some(network)) = (self.live(), &self.network) else {
            return;
        };
        let data = self.workspace.read(cx);
        let may_write = match place {
            TalkPlace::Chat(chat) => data.can_post(chat),
            TalkPlace::Thread(chat, _) => data.can_write(chat),
            TalkPlace::Task(_) | TalkPlace::Doc(_) => false,
        };
        let replica = self
            .replica
            .as_ref()
            .filter(|it| it.workspace() == data.id());
        let replica = replica.filter(|_| may_write && data.offers(Capability::Typing));
        let Some(lane) = replica.and_then(|it: &Replica| it.typing(place)) else {
            return;
        };
        let every = Duration::from_secs(TYPING_EVERY);
        // Also for another place, because the server counts one connection.
        if self.said.is_some_and(|at| at.elapsed() < every) {
            return;
        }
        if network.say(number, ClientFrame::Typing { lane }) {
            self.said = Some(Instant::now());
        }
    }

    /// Somebody went to a message that is not there any more.
    pub(super) fn tell_missed(missed: Option<MessagePath>, cx: &mut Context<Self>) {
        if let Some(path) = missed {
            cx.emit(super::RemoteEvent::Missed(path));
        }
    }
}
