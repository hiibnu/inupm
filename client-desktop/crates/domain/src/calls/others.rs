//! What colleagues do about a call: they ring, pick up, and come.

use std::sync::Arc;

use super::{COMING, COMING_TO_MEETING, Call, CallEnd, CallState};
use crate::{
    CallId, Conversation, ConversationKind, InboxReason, InboxSource, MemberId, Presence,
    TalkPlace, Workspace,
};

impl Workspace {
    /// Lets a colleague call. Nobody calls someone who wants to be left alone,
    /// or while either of them talks already.
    pub fn ring_by(&mut self, member: MemberId) -> Option<CallId> {
        if self.is_on_server() {
            return None;
        }
        let chat = self.direct_with(member)?;
        let is_free = self.quiet_until(self.me).is_none()
            && self.my_call().is_none()
            && self.incoming_call().is_none()
            && !self.is_talking(member);
        if !is_free || !self.is_reachable(member) || !self.can_call(chat) {
            return None;
        }
        let id = self.open_call((Some(chat), None), None, (member, CallState::Coming));
        self.announce(id);
        Some(id)
    }

    /// On a server that is a request, and this does nothing.
    pub fn accept_call(&mut self) -> Option<CallId> {
        if self.is_on_server() {
            return None;
        }
        let id = self.incoming_call()?.id;
        self.leave_call();
        self.run(id, self.me);
        Some(id)
    }

    /// On a server it only stops to ring here, until everyone hears of it.
    pub fn decline_call(&mut self) -> bool {
        let id = self.incoming_call().map(|call| call.id);
        if self.is_on_server() {
            return id.map(|id| self.hush(id)).is_some();
        }
        id.map(|id| self.end_call(id, CallEnd::Declined)).is_some()
    }

    /// People can talk from now on.
    pub(super) fn run(&mut self, id: CallId, member: MemberId) {
        let now = self.now();
        if let Some(call) = self.call_mut(id) {
            call.state = CallState::Running;
            call.started = now;
        }
        self.come_in(id, member);
    }

    /// Whoever the current member calls right now.
    pub fn callee(&self) -> Option<MemberId> {
        let call = self.my_call()?;
        self.other_side(call)
            .filter(|_| call.state == CallState::Ringing)
    }

    pub(super) fn other_side(&self, call: &Call) -> Option<MemberId> {
        match self.conversation(call.chat?)?.kind {
            ConversationKind::Direct(member) => Some(member),
            _ => None,
        }
    }

    /// Lets the other one pick up if they can.
    pub fn pick_up(&mut self) -> bool {
        if self.is_on_server() {
            return false;
        }
        let Some(member) = self.callee() else {
            return false;
        };
        let is_here = self
            .member(member)
            .is_some_and(|it| it.presence != Presence::Away);
        let id = self.my_call().map(|call| call.id);
        match id.filter(|_| is_here && self.is_reachable(member) && !self.is_talking(member)) {
            Some(id) => {
                self.run(id, member);
                true
            }
            None => false,
        }
    }

    /// Ends a call that nobody picked up, in either direction.
    pub fn stop_ringing(&mut self, id: CallId) -> bool {
        if self.is_on_server() {
            return false;
        }
        let Some(call) = self.call(id) else {
            return false;
        };
        let (state, path, by) = (call.state, call.path(), call.by);
        if !matches!(state, CallState::Ringing | CallState::Coming) {
            return false;
        }
        self.end_call(id, CallEnd::Unanswered);
        if state == CallState::Coming
            && let Some(path) = path
            && let Some(chat) = self.conversation_mut(path.chat)
        {
            // A missed call is news.
            chat.first_unread.get_or_insert(path.id);
            self.company.fresh = Some((TalkPlace::Chat(path.chat), Some(path.id)));
            let source = InboxSource::Message {
                chat: path.chat,
                message: path.id,
                parent: None,
            };
            self.note_news(InboxReason::MissedCall, source, by, self.now());
        }
        true
    }

    /// Ends a call that did not outlive the application.
    pub(crate) fn close_call(&mut self, id: CallId) {
        if !self.stop_ringing(id) {
            self.end_call(id, CallEnd::Talked);
        }
    }

    /// Whether a colleague may still come to the call of the current member.
    pub fn awaits_others(&self) -> bool {
        self.my_call()
            .is_some_and(|call| call.is_running() && call.is_awaited)
    }

    /// Lets the next colleague come to a talk that the current member began.
    /// Returns false once nobody else will.
    pub fn let_one_join(&mut self) -> bool {
        let Some(call) = self.my_call().filter(|_| self.awaits_others()) else {
            return false;
        };
        let (id, most) = match call.meeting {
            Some(_) => (call.id, COMING_TO_MEETING),
            None => (call.id, COMING),
        };
        let has_room = call.people.len() <= most;
        let chat = call.chat.and_then(|chat| self.conversation(chat));
        let mut invited = chat.map_or_default(|chat: &Conversation| chat.members.clone());
        // Also after it was cancelled: nobody else was asked to come.
        if let Some(meeting) = call.meeting.and_then(|it| self.any_meeting(it)) {
            invited.retain(|it| meeting.people.contains(it));
        }
        let is_free = |id: &MemberId| {
            self.is_reachable(*id)
                && !self.is_talking(*id)
                && self
                    .member(*id)
                    .is_some_and(|it| it.presence == Presence::Open)
        };
        let next = invited.into_iter().filter(|_| has_room).find(is_free);
        if let Some(member) = next {
            self.come_in(id, member);
        } else if let Some(call) = self.call_mut(id) {
            call.is_awaited = false;
        }
        next.is_some()
    }

    /// Hands over whoever promised to call back, once.
    pub fn take_callback(&mut self) -> Option<MemberId> {
        self.company.calls_back.take()
    }

    /// What a call is called: its meeting, or the conversation or room it is in.
    pub fn call_title(&self, id: CallId) -> Option<Arc<str>> {
        let call = self.call(id)?;
        let meeting = call.meeting.and_then(|id| self.any_meeting(id));
        if let Some(meeting) = meeting {
            return Some(meeting.title.clone());
        }
        if let Some(chat) = call.chat.and_then(|chat| self.conversation(chat)) {
            return Some(chat.title().into());
        }
        let mut rooms = self.floor.rooms.iter();
        let room = rooms.find(|room| Some(room.id) == call.room)?;
        Some(room.name.clone())
    }
}
