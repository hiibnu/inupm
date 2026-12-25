//! A talk that is going on, one that is over, and what is planned.

use std::sync::Arc;

use super::{ME, TODAY};
use crate::{
    CallEnd, CallId, CallState, ChatLine, ConversationId, MeetingPlan, MemberId, Message,
    MessageId, Moment, RoomId, Workspace,
};

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const NEWS: ConversationId = ConversationId(5);
const RANI: MemberId = MemberId(2);
const YOHANES: MemberId = MemberId(4);
const FARHAN: MemberId = MemberId(8);
const CLARA: MemberId = MemberId(15);
const HENDRA: MemberId = MemberId(16);

pub(super) fn set_calls(data: &mut Workspace) {
    talk_now(data);
    talk_before(data);
    let day = |days: u32, hour, minute| Moment::new(TODAY + days, hour, minute);
    let review = MeetingPlan {
        title: "Tinjau alur penerimaan barang".into(),
        at: day(0, 13, 30),
        minutes: 45,
        people: [1, 3, 6, 2].map(MemberId).to_vec(),
        room: Some(RoomId(3)),
        note: "Kita putuskan versi mana yang dicoba tim gudang minggu depan.".into(),
    };
    plan(data, LAUNCH, ME, Moment::new(TODAY - 1, 16, 20), review);
    let everyone = MeetingPlan {
        title: "Rapat semua tim".into(),
        at: day(3, 10, 0),
        minutes: 60,
        people: [16].into_iter().chain(1..=15).map(MemberId).collect(),
        room: Some(RoomId(1)),
        note: "".into(),
    };
    plan(data, NEWS, HENDRA, Moment::new(TODAY - 1, 16, 46), everyone);
    let packaging = MeetingPlan {
        title: "Revisi kemasan".into(),
        at: day(4, 9, 0),
        minutes: 30,
        people: [3, 1, 7, 15].map(MemberId).to_vec(),
        room: Some(RoomId(2)),
        note: "".into(),
    };
    let at = Moment::new(TODAY - 1, 15, 55);
    plan(data, DESIGN, MemberId(3), at, packaging);
}

/// Three colleagues sit in the first room and talk.
fn talk_now(data: &mut Workspace) {
    let place = (Some(LAUNCH), Some(RoomId(1)));
    let id = data.open_call(place, None, (YOHANES, CallState::Running));
    let at = Moment::new(TODAY, 9, 50);
    let line = tell(data, LAUNCH, YOHANES, at, ChatLine::Call(id));
    edit(data, id, |call| (call.started, call.line) = (at, line));
    for who in [FARHAN, CLARA] {
        data.come_in(id, who);
    }
    edit(data, id, |call| {
        for caller in &mut call.people {
            caller.is_muted = caller.member == FARHAN;
            caller.has_camera = caller.member != FARHAN;
            // They were free before.
            caller.before = Some(crate::Presence::Open);
        }
    });
}

fn talk_before(data: &mut Workspace) {
    let Some(chat) = data.direct_with(RANI) else {
        return;
    };
    let place = (Some(chat), None);
    let state = CallState::Over(CallEnd::Talked);
    let id = data.open_call(place, None, (RANI, state));
    let at = Moment::new(TODAY - 1, 15, 10);
    let line = tell(data, chat, RANI, at, ChatLine::Call(id));
    edit(data, id, |call| {
        (call.started, call.line) = (at, line);
        call.ended = Some(at.plus_minutes(12));
        call.guests.push(ME);
        call.people.clear();
    });
}

fn edit(data: &mut Workspace, id: CallId, change: impl FnOnce(&mut crate::Call)) {
    if let Some(call) = data.calls.iter_mut().find(|call| call.id == id) {
        change(call);
    }
}

fn plan(data: &mut Workspace, chat: ConversationId, by: MemberId, at: Moment, plan: MeetingPlan) {
    let id = data.add_meeting(chat, by, plan);
    let line = tell(data, chat, by, at, ChatLine::Meeting(id));
    if let Some(meeting) = data.meetings.last_mut() {
        meeting.line = line;
    }
}

fn tell(
    data: &mut Workspace,
    chat: ConversationId,
    by: MemberId,
    at: Moment,
    event: ChatLine,
) -> Option<MessageId> {
    let id = MessageId(data.next_message);
    let mut line = Message::new(id, by, at, "");
    line.event = Some(Arc::new(event));
    let messages = &mut data.conversation_mut(chat)?.messages;
    let ix = messages.partition_point(|other| other.at <= at);
    messages.insert(ix, line);
    data.next_message += 1;
    Some(id)
}
