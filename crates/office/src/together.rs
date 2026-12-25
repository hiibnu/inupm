//! Keeps the figures and the calls together. Whoever is in the call of a room is
//! in that room, and walking into a room joins its call.

use gpui_kit::{App, Context, Window};
use inupm_domain::{Connection, MemberId, RoomId};

use crate::OfficeView;

impl OfficeView {
    /// Whether the current member is in the room of the call they are in.
    pub(crate) fn is_in_own_call(&self, cx: &App) -> bool {
        let here = self.situation().0;
        let call = self.workspace.read(cx).my_call();
        here.is_some() && call.is_some_and(|call| call.is_running() && call.room == here)
    }

    /// The room of the call that the current member is in.
    pub fn call_room(&self, cx: &App) -> Option<RoomId> {
        self.workspace.read(cx).my_call()?.room
    }

    /// Tells the calls that the current member walked from one room to another.
    pub(crate) fn follow_steps(&mut self, before: Option<RoomId>, cx: &mut Context<Self>) {
        let now = self.situation().0;
        if now == before {
            return;
        }
        let is_offline = self.workspace.read(cx).connection() == Connection::Offline;
        self.waits_in = now.filter(|_| is_offline);
        let is_changed = self.workspace.update(cx, |data, cx| {
            let has_left = before.is_some_and(|room| data.leave_room(room));
            let has_joined = now.is_some_and(|room| data.enter_room(room).is_some());
            if has_left || has_joined {
                cx.notify();
            }
            has_left || has_joined
        });
        if is_changed {
            // The figure is where it should be already.
            let me = self.workspace.read(cx).me();
            let own = own_room(&self.workspace.read(cx).seated(), me);
            self.seated.retain(|(member, _)| *member != me);
            self.seated.extend(own.map(|room| (me, room)));
            self.world.set_own_room(own);
        }
    }

    /// Lets everyone walk to the room of their call, or back to their desk. Out
    /// of sight they are just there.
    pub(crate) fn follow_calls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if data.connection() != Connection::Offline
            && self.waits_in.take().is_some()
            && data.my_call().is_none()
        {
            self.follow_steps(None, cx);
        }
        let data = self.workspace.read(cx);
        let (now, me) = (data.seated(), data.me());
        if now != self.seated {
            let before = std::mem::replace(&mut self.seated, now.clone());
            self.world.set_own_room(own_room(&now, me));
            for &(member, old) in &before {
                if own_room(&now, member).is_some() {
                    continue;
                }
                if member != me {
                    self.move_to(member, None);
                } else if self.situation().0 == Some(old) {
                    if self.is_shown() {
                        self.world.walk_to_my_desk();
                    } else {
                        self.world.place(me, None);
                    }
                }
            }
            for &(member, room) in &now {
                if own_room(&before, member) == Some(room) {
                    continue;
                }
                if member == me && self.is_shown() {
                    self.world.enter(room);
                } else {
                    self.move_to(member, Some(room));
                }
            }
            self.follow_me();
            self.wake(window, cx);
        }
        self.follow_talk(cx);
    }

    fn move_to(&mut self, member: MemberId, room: Option<RoomId>) {
        if self.is_shown() {
            self.world.send(member, room);
        } else {
            self.world.place(member, room);
        }
    }
}

fn own_room(seated: &[(MemberId, RoomId)], member: MemberId) -> Option<RoomId> {
    let own = seated.iter().find(|(id, _)| *id == member);
    own.map(|(_, room)| *room)
}
