//! Calls of a workspace on a server. The server says who is in one, and the
//! media of this device say who is heard and seen. Nothing here decides
//! anything: the application asks the server and tells this what came of it.
//! Section 78 of `backend/docs/ARCHITECTURE.md`.

use inupm_protocol::{self as wire, CallPass, CallSeat};

use super::{Call, CallEnd, CallState, Caller};
use crate::{CallId, MemberId, Moment, ReactionKind, Workspace};

/// What only this device knows about calls. Never stored: nobody is in a call
/// right after a start.
#[derive(Clone, Debug, Default)]
pub(crate) struct Served {
    /// The call that this device is in, as the server last said it to this
    /// device alone.
    pass: Option<(CallSeat, wire::Call)>,
    /// Rings no more here, although the server does not know yet.
    hushed: Option<CallId>,
}

/// What the media say about someone in the call of this device.
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallerFacts {
    pub member: MemberId,
    pub is_muted: bool,
    pub has_camera: bool,
    pub has_hand_up: bool,
    pub is_sharing: bool,
}

impl Workspace {
    /// Puts this device into a call that the server let it into. The record of
    /// that call may have come already, or come later.
    pub fn joined_call(&mut self, pass: &CallPass) -> bool {
        let is_here = self.conversation(pass.call.conversation.into()).is_some();
        if !self.is_on_server() || !is_here || pass.call.state.is_over() {
            return false;
        }
        self.served.pass = Some((pass.seat, pass.call.clone()));
        self.show_call(&pass.call);
        true
    }

    /// The stay of this device in a call. Whoever holds the media of another one
    /// lets go of them, and tells the server.
    pub fn call_seat(&self) -> Option<CallSeat> {
        self.served.pass.as_ref().map(|(seat, _)| *seat)
    }

    pub(super) fn seated_call(&self) -> Option<CallId> {
        let (_, call) = self.served.pass.as_ref()?;
        Some(CallId(call.id.get()))
    }

    /// Whether the current member said no to this one here.
    pub(super) fn is_hushed(&self, id: CallId) -> bool {
        self.served.hushed == Some(id)
    }

    pub(super) fn hush(&mut self, id: CallId) {
        self.served.hushed = Some(id);
    }

    /// Gets up. The others hear it from the server.
    pub(super) fn give_up_seat(&mut self) -> bool {
        let id = self.seated_call();
        self.served.pass = None;
        let me = self.me;
        if let Some(call) = id.and_then(|id| self.call_mut(id)) {
            call.people.retain(|it| it.member != me);
        }
        id.is_some()
    }

    /// The server took the seat away. Everyone in the call stays on the screen as
    /// the server says, also the current member if they are in it elsewhere.
    pub fn lose_seat(&mut self) -> bool {
        self.served.pass.take().is_some()
    }

    /// Puts what the media say onto the people in the call of this device.
    /// Whoever is not in `facts` is not connected yet.
    pub fn hear_callers(&mut self, facts: &[CallerFacts]) -> bool {
        let id = self.seated_call();
        let Some(call) = id.and_then(|id| self.call_mut(id)) else {
            return false;
        };
        let mut is_changed = false;
        for caller in &mut call.people {
            let heard = facts.iter().find(|it| it.member == caller.member);
            let now = heard.map_or((true, false, false), |it| {
                (it.is_muted, it.has_camera, it.has_hand_up)
            });
            let before = (caller.is_muted, caller.has_camera, caller.has_hand_up);
            (caller.is_muted, caller.has_camera, caller.has_hand_up) = now;
            is_changed |= before != now;
        }
        let sharing = facts.iter().find(|it| it.is_sharing).map(|it| it.member);
        is_changed | (std::mem::replace(&mut call.sharing, sharing) != sharing)
    }

    /// Whoever is heard right now, also the current member.
    pub fn hear_speakers(&mut self, speakers: &[MemberId]) -> bool {
        let id = self.seated_call();
        let Some(call) = id.and_then(|id| self.call_mut(id)) else {
            return false;
        };
        let mut is_changed = false;
        for caller in &mut call.people {
            let is_speaking = speakers.contains(&caller.member);
            is_changed |= std::mem::replace(&mut caller.is_speaking, is_speaking) != is_speaking;
        }
        is_changed
    }

    /// Shows a reaction above someone, or takes it away.
    pub fn show_reaction(&mut self, member: MemberId, kind: Option<&ReactionKind>) -> bool {
        let id = self.seated_call();
        let Some(call) = id.and_then(|id| self.call_mut(id)) else {
            return false;
        };
        let caller = call.people.iter_mut().find(|it| it.member == member);
        caller.is_some_and(|it| {
            let is_new = it.reaction.as_ref() != kind;
            it.reaction = kind.cloned();
            is_new
        })
    }

    /// Puts all calls on the screen that the server told of, in any order.
    pub(crate) fn show_calls(&mut self, mut told: Vec<wire::Call>) -> bool {
        let seated = self.served.pass.as_ref().map(|(_, call)| call.clone());
        if let Some(seated) = seated {
            let news = told.iter_mut().find(|it| it.id == seated.id);
            let is_over = news.as_ref().is_some_and(|it| it.state.is_over());
            let was_answered = seated.state == wire::CallState::Running;
            if is_over || self.conversation(seated.conversation.into()).is_none() {
                self.served.pass = None;
            } else if let Some(news) = news {
                // The answer was faster than the record, which still rings.
                if was_answered && news.state == wire::CallState::Ringing {
                    *news = seated;
                }
            } else {
                told.push(seated);
            }
        }
        told.sort_unstable_by_key(|it| it.id);
        let is_told = |id: CallId| told.binary_search_by_key(&id.0, |it| it.id.get()).is_ok();
        let count = self.calls.len();
        self.calls.retain(|it| is_told(it.id));
        let mut is_changed = self.calls.len() != count;
        for call in &told {
            is_changed |= self.show_call(call);
        }
        is_changed
    }

    fn show_call(&mut self, told: &wire::Call) -> bool {
        let id = CallId(told.id.get());
        let is_seated = self.seated_call() == Some(id);
        let state = match told.state {
            wire::CallState::Ringing if told.by.get() == self.me.0 => CallState::Ringing,
            wire::CallState::Ringing => CallState::Coming,
            wire::CallState::Running => CallState::Running,
            wire::CallState::Talked | wire::CallState::Unknown => CallState::Over(CallEnd::Talked),
            wire::CallState::Unanswered => CallState::Over(CallEnd::Unanswered),
            wire::CallState::Declined => CallState::Over(CallEnd::Declined),
        };
        let mut people: Vec<MemberId> = told.people.iter().map(|it| (*it).into()).collect();
        // The record of this device's own coming can still be on its way.
        if is_seated && !people.contains(&self.me) {
            people.push(self.me);
        }
        let guests = told.guests.iter().map(|it| (*it).into()).collect();
        let started = Moment::of(told.started, self.utc_offset);
        let ended = told.ended.map(|it| Moment::of(it, self.utc_offset));
        let known = self.calls.iter().position(|it| it.id == id);
        let ix = known.unwrap_or_else(|| {
            self.calls.push(Call {
                id,
                chat: Some(told.conversation.into()),
                room: None,
                meeting: told.meeting.map(Into::into),
                by: told.by.into(),
                state,
                started,
                ended,
                people: Vec::new(),
                guests: Vec::new(),
                line: Some(told.id.into()),
                sharing: None,
                notes: None,
                tasks: Vec::new(),
                is_awaited: false,
            });
            self.calls.len() - 1
        });
        let call = &mut self.calls[ix];
        let is_same = known.is_some()
            && (call.state, call.started, call.ended) == (state, started, ended)
            && call.guests == guests
            && call
                .people
                .iter()
                .map(|it| it.member)
                .eq(people.iter().copied());
        if is_same {
            return false;
        }
        (call.state, call.started, call.ended) = (state, started, ended);
        call.guests = guests;
        // What the media said about someone stays.
        let mut before = std::mem::take(&mut call.people);
        call.people = people
            .into_iter()
            .map(|member| {
                let ix = before.iter().position(|it| it.member == member);
                ix.map_or_else(|| Caller::new(member), |ix| before.swap_remove(ix))
            })
            .collect();
        call.sharing = call.sharing.filter(|it| call.caller(*it).is_some());
        true
    }
}
