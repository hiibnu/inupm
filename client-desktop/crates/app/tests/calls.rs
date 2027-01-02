//! Calls, planned meetings, and the moving pictures beside the emoji.

#[path = "common/mod.rs"]
mod common;

use std::time::Duration;

use common::TestApp;
use gpui_kit::{TestAppContext, component::WindowExt};
use inupm_domain::{
    Call, CallEnd, CallState, ChatLine, Connection, ConversationId, DraftPlace, Meeting, MeetingId,
    MemberId, Presence, RoomId, Scope, Workspace, mock,
};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const OPERATIONS: ConversationId = ConversationId(2);
const RANI: MemberId = MemberId(2);
const SITI: MemberId = MemberId(5);

impl TestApp<'_> {
    fn change<R>(&mut self, edit: impl FnOnce(&mut Workspace) -> R) -> R {
        let result = self.workspace.update(self.cx, |data, cx| {
            cx.notify();
            edit(data)
        });
        self.cx.run_until_parked();
        self.settle();
        result
    }

    fn wait(&mut self, millis: u64) {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(millis));
        self.cx.run_until_parked();
        self.settle();
    }

    fn with(&mut self, member: MemberId) -> ConversationId {
        self.data(|data| data.direct_with(member).expect("a chat"))
    }

    /// Starts a call from the menu in the header.
    fn call(&mut self, chat: ConversationId) {
        self.visit(chat);
        self.click("chat-call");
        self.settle();
        self.pick(1);
        self.settle();
    }

    fn state(&mut self) -> Option<CallState> {
        self.data(|data| data.my_call().map(|call| call.state))
    }

    fn people(&mut self) -> usize {
        self.data(|data| data.my_call().map_or(0, |call| call.people.len()))
    }

    fn notices(&mut self) -> usize {
        self.step(|window, cx| window.notifications(cx).len())
    }

    fn speaker(&mut self) -> Option<MemberId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.call_view().and_then(|view| view.read(cx).speaker(cx))
        })
    }

    fn end(&mut self, chat: ConversationId) -> Option<CallEnd> {
        self.data(|data| {
            let chat = data.conversation(chat)?;
            let mut lines = chat.messages.iter().rev();
            let call = lines.find_map(|message| match message.event.as_deref() {
                Some(ChatLine::Call(id)) => data.call(*id),
                _ => None,
            })?;
            match call.state {
                CallState::Over(end) => Some(end),
                _ => None,
            }
        })
    }

    fn ahead(&mut self) -> Vec<Meeting> {
        self.data(|data| data.meetings_ahead(LAUNCH).into_iter().cloned().collect())
    }

    fn panel(&mut self) -> Option<MeetingId> {
        self.shell
            .read_with(self.cx, |shell, _| shell.shown_meeting())
    }

    fn undo(&mut self, id: &'static str) {
        self.click(id);
        self.settle();
    }

    fn open_mine(&mut self) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_tasks(Scope::Mine, window, cx));
        });
        self.settle();
        self.click("layout-calendar");
        self.settle();
    }

    /// Lets the character get where it goes.
    fn walk(&mut self) {
        for _ in 0..80 {
            self.wait(100);
        }
    }

    /// Knocks at a meeting room from the list of the office, and goes in.
    fn enter_first_room(&mut self) {
        for _ in 0..2 {
            self.click(("room-entry", 1_u64));
            self.walk();
        }
    }

    /// Goes to a few minutes before the meeting of today.
    fn soon(&mut self) -> MeetingId {
        let meeting = self.ahead().remove(0);
        self.change(|data| mock::skip(data, meeting.at.minutes_since(data.now()) - 8));
        meeting.id
    }

    fn open_gifs(&mut self) {
        self.click("emoji-button");
        self.settle();
        self.click("panel-gif");
        self.settle();
    }

    fn last_file(&mut self) -> Option<String> {
        self.chat(LAUNCH, |chat| {
            let last = chat.messages.last()?;
            let file = last.files.first()?;
            (last.body.is_empty() && last.files.len() == 1).then(|| file.name.to_string())
        })
    }
}

// Calls

#[gpui_kit::test]
async fn joining_a_call_shows_it_and_leaving_goes_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.click("chat-call");
    app.settle();
    assert!(app.is_shown("call-page"));
    assert_eq!(app.people(), 4);
    assert!(!app.is_shown("call-bar"), "the page says all of it");
    let me = app.data(Workspace::me);
    let is_talking = |data: &Workspace| {
        data.member(me)
            .is_some_and(|it| it.presence == Presence::InConversation)
    };
    assert!(app.data(is_talking));

    app.click("call-leave");
    app.settle();
    assert!(!app.is_shown("call-page"));
    assert_eq!(app.state(), None);
    assert!(!app.data(is_talking));
    // The others go on without me.
    assert!(app.data(|data| data.call_in_chat(LAUNCH).is_some()));
    // Nothing leads to the page of a call that was left.
    app.press(cmd!("]"));
    app.settle();
    assert!(!app.is_shown("call-page"));
}

#[gpui_kit::test]
async fn the_bar_stays_while_working_elsewhere(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.click("chat-call");
    app.settle();
    app.visit(OPERATIONS);
    assert!(app.is_shown("call-bar"));
    app.click("call-bar-mute");
    let is_muted = |data: &Workspace| {
        let call = data.my_call().expect("a call");
        call.caller(data.me()).expect("in it").is_muted
    };
    assert!(app.data(is_muted));
    app.press(cmd!("shift-y"));
    assert!(!app.data(is_muted));
    app.press(cmd!("shift-j"));
    app.settle();
    assert!(app.is_shown("call-page"));
    for key in ["m", "v", "h"] {
        app.press(key);
    }
    let me = app.data(|data| {
        let call = data.my_call().expect("a call");
        call.caller(data.me()).expect("in it").clone()
    });
    assert!(me.is_muted && me.has_camera && me.has_hand_up);
    app.visit(OPERATIONS);
    app.press(cmd!("shift-e"));
    app.settle();
    assert_eq!(app.state(), None);
    assert!(!app.is_shown("call-bar"));
}

#[gpui_kit::test]
async fn a_colleague_picks_up(cx: &mut TestAppContext) {
    cx.update(inupm::let_colleagues_answer);
    let mut app = TestApp::open(cx).await;
    let rani = app.with(RANI);
    app.call(rani);
    assert_eq!(app.state(), Some(CallState::Ringing));
    app.wait(3000);
    assert_eq!(app.state(), Some(CallState::Running));
    assert_eq!(app.people(), 2);
    app.click("call-leave");
    app.settle();
    assert_eq!(app.end(rani), Some(CallEnd::Talked));
}

#[gpui_kit::test]
async fn nobody_picks_up_and_the_call_ends_by_itself(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with(RANI);
    app.call(rani);
    app.wait(3000);
    app.wait(10_000);
    assert_eq!(app.state(), None);
    assert!(!app.is_shown("call-page"));
    assert_eq!(app.end(rani), Some(CallEnd::Unanswered));
}

#[gpui_kit::test]
async fn whoever_was_asked_calls_back(cx: &mut TestAppContext) {
    cx.update(inupm::let_colleagues_answer);
    let mut app = TestApp::open(cx).await;
    app.wait(30_000);
    assert_eq!(app.notices(), 0, "nobody calls out of nowhere");
    let siti = app.with(SITI);
    app.call(siti);
    app.wait(3000);
    app.wait(10_000);
    assert_eq!(app.end(siti), Some(CallEnd::Unanswered));
    let line = app.chat(siti, |chat| {
        let mut lines = chat.messages.iter().rev();
        let line = lines.find(|it| matches!(it.event.as_deref(), Some(ChatLine::Call(_))));
        line.expect("the call").id
    });
    app.click(("call-back", line.0));
    app.settle();
    for _ in 0..12 {
        app.wait(1000);
        if app.data(|data| data.incoming_call().is_some()) {
            break;
        }
    }
    assert!(app.data(|data| data.incoming_call().is_some()));
    assert!(app.is_shown("answer-call"));
    app.press(cmd!("shift-j"));
    app.settle();
    assert_eq!(app.state(), Some(CallState::Running));
    assert!(app.is_shown("call-page"));
    assert!(!app.is_shown("answer-call"));
}

#[gpui_kit::test]
async fn a_call_is_declined_with_a_button_or_a_key(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with(RANI);
    app.visit(OPERATIONS);
    app.change(|data| data.ring_by(RANI));
    app.click("decline-call");
    app.settle();
    assert_eq!(app.end(rani), Some(CallEnd::Declined));
    assert!(!app.is_shown("decline-call"));

    app.change(|data| data.ring_by(RANI));
    app.press(cmd!("shift-e"));
    app.settle();
    assert!(app.data(|data| data.incoming_call().is_none()));
    assert!(!app.is_shown("decline-call"));

    // It does not ring for ever either.
    app.change(|data| data.ring_by(RANI));
    app.wait(26_000);
    assert_eq!(app.end(rani), Some(CallEnd::Unanswered));
    assert!(!app.is_shown("decline-call"));
}

#[gpui_kit::test]
async fn people_speak_only_while_the_page_is_seen(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.step(|window, _| window.activate_window());
    app.visit(LAUNCH);
    app.click("chat-call");
    app.settle();
    assert!(app.speaker().is_some());
    app.visit(OPERATIONS);
    assert_eq!(app.speaker(), None);
}

#[gpui_kit::test]
async fn a_call_keeps_its_chat_notes_and_tasks(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.click("chat-call");
    app.settle();
    let call = app.data(|data| data.my_call().expect("a call").id);

    app.click("call-chat");
    app.settle();
    app.send("Tautan denahnya menyusul");
    let path = app.data(|data| data.call(call).and_then(Call::path).expect("a line"));
    let is_said = app.chat(LAUNCH, |chat| {
        let line = chat.messages.iter().find(|it| it.id == path.id);
        let replies = line.map(|line| line.replies.len());
        replies.is_some_and(|count| count > 0)
    });
    assert!(is_said, "the chat of a call is its thread");

    app.click("call-task");
    app.settle();
    app.input("Kirim denah ke vendor");
    app.click("create-task");
    app.settle();
    assert_eq!(app.data(|data| data.call_tasks(call).count()), 1);

    app.press(cmd!("shift-j"));
    app.settle();
    app.click("call-notes");
    app.settle();
    assert!(app.data(|data| data.call_notes(call).is_some()));
    assert!(
        app.is_shown("call-bar"),
        "the call goes on beside the notes"
    );
}

#[gpui_kit::test]
async fn calling_again_starts_a_new_call(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with(RANI);
    app.visit(rani);
    let line = app.chat(rani, |chat| {
        let line = chat.messages.iter().find(|it| it.event.is_some());
        line.expect("the call of yesterday").id
    });
    app.click(("call-again", line.0));
    app.settle();
    assert_eq!(app.state(), Some(CallState::Ringing));
}

#[gpui_kit::test]
async fn a_profile_and_the_palette_start_calls_too(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with(RANI);
    app.visit(rani);
    app.click("chat-details");
    app.settle();
    app.click("call-person");
    app.settle();
    assert_eq!(app.state(), Some(CallState::Ringing));
    app.press(cmd!("shift-e"));
    app.settle();

    app.visit(LAUNCH);
    app.press(cmd!("k"));
    app.settle();
    let words = app.data(|_| inupm_ui::text("switcher.call"));
    app.input(&words);
    app.settle();
    app.press("enter");
    app.settle();
    assert_eq!(app.people(), 4);
}

#[gpui_kit::test]
async fn walking_into_a_room_is_the_same_call(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("shift-o"));
    app.settle();
    app.press("l");
    app.enter_first_room();
    let place = app.data(|data| data.my_call().map(|it| (it.chat, it.room)));
    assert_eq!(place, Some((Some(LAUNCH), Some(RoomId(1)))));
    app.press(cmd!("shift-j"));
    app.settle();
    assert!(app.is_shown("call-page"));
    app.click("call-leave");
    app.settle();
    assert_eq!(app.state(), None);
}

#[gpui_kit::test]
async fn a_call_is_answered_out_of_an_open_menu(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_menu(("conversation", OPERATIONS.0));
    app.change(|data| data.ring_by(RANI));
    app.press(cmd!("shift-j"));
    app.settle();
    assert_eq!(app.state(), Some(CallState::Running));
    assert!(app.is_shown("call-page"));
    // The keyboard is on the page, not in the menu that was open.
    app.press("m");
    assert!(app.data(|data| {
        let call = data.my_call().expect("a call");
        call.caller(data.me()).is_some_and(|it| it.is_muted)
    }));
}

// Meetings

#[gpui_kit::test]
async fn a_meeting_is_planned_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    let before = app.ahead().len();
    app.press(cmd!("k"));
    app.settle();
    let words = app.data(|_| inupm_ui::text("meeting.plan"));
    app.input(&words);
    app.settle();
    app.press("enter");
    app.settle();
    assert!(app.is_shown("meeting-form"));

    // It needs a title, and says so.
    app.click("confirm-form");
    app.settle();
    assert!(app.is_shown("meeting-problem"));
    app.input("Uji label printer");
    app.press("enter");
    app.settle();
    assert!(!app.is_shown("meeting-form"));
    let ahead = app.ahead();
    assert_eq!(ahead.len(), before + 1);
    let new = ahead.iter().find(|it| &*it.title == "Uji label printer");
    assert!(new.is_some_and(|it| it.minutes == 30 && it.people.len() == 1));

    app.undo("undo-meeting");
    assert_eq!(app.ahead().len(), before);
}

#[gpui_kit::test]
async fn escape_closes_the_calendar_before_the_form(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.click("chat-call");
    app.settle();
    app.click("call-leave");
    app.settle();
    app.click("chat-details");
    app.settle();
    app.click("plan-meeting");
    app.settle();
    app.click("meeting-when");
    app.settle();
    app.press("escape");
    app.settle();
    assert!(app.is_shown("meeting-form"));
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("meeting-form"));
}

#[gpui_kit::test]
async fn a_meeting_is_changed_and_cancelled_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.click("chat-details");
    app.settle();
    let meeting = app.ahead().remove(0);
    app.click(("meeting", meeting.id.0));
    app.settle();
    assert_eq!(app.panel(), Some(meeting.id));

    app.click("edit-meeting");
    app.settle();
    app.press(cmd!("a"));
    app.input("Tinjau alur baru");
    app.press("enter");
    app.settle();
    assert_eq!(&*app.ahead()[0].title, "Tinjau alur baru");

    app.click("cancel-meeting");
    app.settle();
    assert_eq!(app.panel(), None, "nothing is left to show");
    assert!(app.ahead().iter().all(|it| it.id != meeting.id));

    // In any order.
    app.undo("undo-cancel-meeting");
    assert_eq!(&*app.ahead()[0].title, "Tinjau alur baru");
    app.undo("undo-meeting");
    assert_eq!(app.ahead()[0].title, meeting.title);
}

#[gpui_kit::test]
async fn my_tasks_show_my_meetings_in_the_calendar(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_mine();
    let mine = app.data(|data| {
        let mine = data.my_meetings();
        mine.iter().map(|it| it.id).collect::<Vec<_>>()
    });
    assert_ne!(mine, [MeetingId(0); 0]);
    for id in &mine {
        assert!(app.is_shown(("calendar-meeting", id.0)));
    }
    app.click("calendar-by-week");
    app.settle();
    app.click(("calendar-meeting", mine[0].0));
    app.settle();
    assert_eq!(app.panel(), Some(mine[0]));
}

#[gpui_kit::test]
async fn a_reminder_leads_into_the_meeting(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.soon();
    assert!(app.is_shown("join-reminder"));
    app.click("join-reminder");
    app.settle();
    let call = app.data(|data| data.my_call().and_then(|call| call.meeting));
    assert_eq!(call, Some(id));
    assert!(app.is_shown("call-page"));
    // Once is enough.
    app.change(|_| ());
    assert!(!app.is_shown("join-reminder"));
}

#[gpui_kit::test]
async fn cancelling_takes_the_reminder_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.soon();
    app.click("show-reminder");
    app.settle();
    assert_eq!(app.panel(), Some(id));
    app.click("cancel-meeting");
    app.settle();
    assert_eq!(app.step(|window, cx| window.notifications(cx).len()), 1);
    app.undo("undo-cancel-meeting");
    assert!(app.data(|data| data.meeting(id).is_some()));
}

// Moving pictures

#[gpui_kit::test]
async fn a_gif_goes_out_at_once_and_leaves_the_draft(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.input("Belum selesai");
    app.open_gifs();
    app.press("right");
    app.press("enter");
    app.settle();
    assert_eq!(app.last_file().as_deref(), Some("terima-kasih.gif"));
    assert!(!app.is_shown("emoji-panel"));
    let place = DraftPlace::Chat(LAUNCH);
    let draft = app.data(|data| data.draft(place).map(|it| it.text.to_string()));
    assert_eq!(draft.as_deref(), Some("Belum selesai"));
    // The keyboard is back in the field.
    app.input(" nanti");
    app.press("enter");
    app.settle();
    assert_eq!(app.last_message(LAUNCH), "Belum selesai nanti");
}

#[gpui_kit::test]
async fn a_gif_is_found_by_what_it_is_for(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.open_gifs();
    app.input("kopi");
    app.settle();
    app.press("enter");
    app.settle();
    assert_eq!(app.last_file().as_deref(), Some("rehat.gif"));

    app.open_gifs();
    app.input("tidak ada yang begini");
    app.settle();
    app.press("enter");
    assert!(app.is_shown("emoji-panel"), "there is nothing to send");
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("emoji-panel"));
}

#[gpui_kit::test]
async fn a_reaction_is_never_a_gif(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.input("Sudah rilis");
    app.press("enter");
    app.settle();
    let id = app.chat(LAUNCH, |chat| chat.messages.last().expect("said").id);
    app.click(("add-reaction", id.0));
    app.settle();
    app.click("react-more");
    app.settle();
    assert!(app.is_shown("emoji-panel") && !app.is_shown("panel-gif"));
}

// Without a connection

#[gpui_kit::test]
async fn a_lost_connection_ends_the_call_and_says_so(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.click("chat-call");
    app.settle();
    assert!(app.is_shown("call-page"));
    app.change(|data| data.set_connection(Connection::Offline));
    assert_eq!(app.state(), None);
    assert!(!app.is_shown("call-page"));
    assert_eq!(app.notices(), 1);
    // The others go on, but the way in is only a menu now.
    assert!(app.data(|data| data.call_in_chat(LAUNCH).is_some()));
    app.click("chat-call");
    app.settle();
    assert_eq!(app.state(), None);
    app.press("escape");
    app.change(|data| data.set_connection(Connection::Online));
    app.click("chat-call");
    app.settle();
    assert_eq!(app.state(), Some(CallState::Running));
}

#[gpui_kit::test]
async fn nobody_rings_without_a_connection(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.change(|data| data.ring_by(RANI)).expect("she calls");
    assert!(app.is_shown("answer-call"));
    app.change(|data| data.set_connection(Connection::Offline));
    assert!(!app.is_shown("answer-call"));
    assert_eq!(
        app.data(|data| data.incoming_call().map(|call| call.id)),
        None
    );
    assert!(app.notices() > 0);
}

#[gpui_kit::test]
async fn a_reminder_stays_until_the_connection_is_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.soon();
    app.change(|data| data.set_connection(Connection::Offline));
    assert!(app.is_shown("show-reminder") && !app.is_shown("join-reminder"));
    app.change(|data| data.set_connection(Connection::Online));
    app.click("join-reminder");
    app.settle();
    let call = |app: &mut TestApp| app.data(|data| data.my_call().and_then(|call| call.meeting));
    assert_eq!(call(&mut app), Some(id));

    app.change(|data| data.set_connection(Connection::Offline));
    assert_eq!(call(&mut app), None);
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_meeting(id, true, window, cx));
    });
    app.settle();
    assert!(!app.is_shown("join-meeting"));
    app.change(|data| data.set_connection(Connection::Online));
    app.click("join-meeting");
    app.settle();
    assert_eq!(call(&mut app), Some(id));
}

#[gpui_kit::test]
async fn a_room_entered_offline_becomes_a_call_with_the_connection(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("shift-o"));
    app.settle();
    app.press("l");
    app.enter_first_room();
    assert!(app.state().is_some());
    // The end of the call sends the character back to the desk.
    app.change(|data| data.set_connection(Connection::Offline));
    app.walk();
    assert_eq!(app.state(), None);
    app.enter_first_room();
    assert_eq!(app.state(), None);
    app.change(|data| data.set_connection(Connection::Online));
    let room = app.data(|data| data.my_call().and_then(|call| call.room));
    assert_eq!(room, Some(RoomId(1)));
}
