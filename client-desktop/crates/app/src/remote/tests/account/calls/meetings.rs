//! Planned meetings of a workspace on a server, and the way into their calls.

use std::time::SystemTime;

use inupm_chat::event_text;
use inupm_domain::{CallId, ChatLine, MeetingId, MeetingPlan};

use super::*;

const PLANNED: MeetingId = MeetingId(9_001);

/// In the words of the server.
fn soon(title: &str) -> serde_json::Value {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.expect("a clock").as_millis();
    let at = u64::try_from(now).expect("a small number") + 5 * 60_000;
    json!({ "title": title, "at": at, "minutes": 30, "people": [DEWI_HERE, 1] })
}

impl Run<'_> {
    fn change<R>(&mut self, edit: impl FnOnce(&mut Workspace) -> R) -> R {
        let done = self.workspace.update(self.cx, |data, cx| {
            cx.notify();
            edit(data)
        });
        self.cx.run_until_parked();
        done
    }

    fn plan(&mut self) -> MeetingId {
        self.change(|data| {
            let plan = MeetingPlan {
                title: "Cek rak".into(),
                at: data.now().plus_minutes(5),
                minutes: 30,
                people: Vec::new(),
                room: None,
                note: "".into(),
            };
            data.plan_meeting(GENERAL, plan).expect("a meeting")
        })
    }

    fn join(&mut self, id: MeetingId) {
        let shell = self.shell.clone();
        self.act(|window, cx| {
            shell.update(cx, |shell, cx| shell.join_meeting(id, window, cx));
        });
    }

    fn show(&mut self, id: MeetingId) {
        let shell = self.shell.clone();
        self.act(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_meeting(id, false, window, cx));
        });
        self.settle();
    }

    fn is_at(&mut self, id: Option<MeetingId>) -> bool {
        self.is_talking() && self.data(|data| data.my_call().expect("a call").meeting) == id
    }

    fn line_of(&mut self, id: MeetingId) -> String {
        self.data(|data| {
            let chat = data.conversation(GENERAL).expect("the channel");
            let mut lines = chat.messages.iter();
            let line = lines
                .find(|it| matches!(it.event.as_deref(), Some(ChatLine::Meeting(it)) if *it == id));
            let line = line.expect("a line");
            event_text(line.author, line.event.as_deref().expect("a line"), data).to_string()
        })
    }
}

/// Dewi planned something that begins in five minutes.
async fn invited<'a>(
    cx: &'a mut TestAppContext,
    folder: &Folder,
    server: &FakeServer,
) -> (Run<'a>, News) {
    server.world().has_meetings = true;
    let (mut run, news) = sit_down(cx, folder, server).await;
    server
        .world()
        .meet(RAKIT, PLANNED.0, DEWI_HERE, &soon("Cek rak"));
    run.until("the meeting is there", |run| {
        run.data(|data| data.can_join_meeting(PLANNED))
    });
    (run, news)
}

#[gpui_kit::test]
async fn whoever_goes_to_a_new_meeting_waits_until_the_server_has_it(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("meet"), FakeServer::start());
    server.world().has_meetings = true;
    let (mut run, news) = sit_down(cx, &folder, &server).await;
    // The first try to tell the server of it fails.
    let commands = format!("POST /v1/workspaces/{RAKIT}/commands");
    let failed = json!({ "error": "failed" });
    server.world().plan(&commands, 503, failed);
    let id = run.plan();
    run.join(id);
    assert!(run.is_shown("call-waiting"));
    run.until_later("a call", |run| run.is_at(Some(id)));
    let log = server.world().log.clone();
    let place = |path: &str| log.iter().rposition(|it| it == path).expect("asked");
    assert_eq!(server.world().count(&commands), 2);
    assert!(place(&commands) < place(&path("start")));
    let start = json!({ "conversation": GENERAL.0, "meeting": id.0 });
    assert_eq!(asked(&server, "start"), [start]);

    run.show(id);
    run.click("join-meeting");
    assert!(run.is_shown("call-page") && asked(&server, "start").len() == 1);
    run.click("call-leave");
    assert!(!run.is_shown("call-page"));
    run.until("the server hears it", |_| {
        !asked(&server, "leave").is_empty()
    });
    assert!(news.borrow().is_empty());
}

#[gpui_kit::test]
async fn a_meeting_and_a_call_beside_it_are_kept_apart(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("meet-two"), FakeServer::start());
    let (mut run, news) = invited(cx, &folder, &server).await;
    let (call, meeting) = {
        let mut world = server.world();
        let (state, people) = (Wire::Running, [DEWI_HERE]);
        let call = world.call_at(RAKIT, None, DEWI_HERE, state, &people);
        let id = Some(PLANNED.0);
        (call, world.call_at(RAKIT, id, DEWI_HERE, state, &people))
    };
    run.until("both are there", |run| {
        run.data(|data| data.meeting_call(PLANNED).is_some() && data.call(CallId(call)).is_some())
    });
    run.join(PLANNED);
    run.until("the meeting", |run| run.is_at(Some(PLANNED)));
    assert_eq!(asked(&server, "join"), [json!({ "call": meeting })]);

    // LiveKit gives up, and the way back leads to the same one.
    let seat = run.data(Workspace::call_seat).expect("a seat");
    run.hear(seat, Fact::Line(Line::Ended(End::Lost)));
    let place = CallPlace {
        chat: GENERAL,
        meeting: Some(PLANNED),
    };
    assert_eq!(news.borrow_mut().split_off(0), [CallNews::Lost(place)]);
    run.settle();
    run.click("call-reconnect");
    run.until("the meeting again", |run| run.is_at(Some(PLANNED)));
    run.click("call-leave");

    // Whoever calls in the channel does not mean the meeting.
    run.call();
    run.until("the call", |run| run.is_at(None));
    assert_eq!(run.data(|data| data.my_call().expect("a call").id.0), call);
    run.join(PLANNED);
    run.until("the meeting once more", |run| run.is_at(Some(PLANNED)));
    assert!(news.borrow().is_empty());
}

#[gpui_kit::test]
async fn a_meeting_that_nobody_can_enter_says_why(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("meet-no"), FakeServer::start());
    let (mut run, news) = invited(cx, &folder, &server).await;
    let start = path("start");
    let answers = [
        (200, json!({ "result": "full" }), CallNews::MeetingFull),
        (
            404,
            json!({ "error": "unavailable" }),
            CallNews::MeetingShut,
        ),
        (503, json!({ "error": "failed" }), CallNews::Failing),
    ];
    for (status, body, why) in answers {
        server.world().plan(&start, status, body);
        run.join(PLANNED);
        run.until("an answer", |_| !news.borrow().is_empty());
        assert_eq!(news.borrow_mut().split_off(0), [why]);
        assert!(!run.is_shown("call-page"));
    }
    assert_eq!(server.world().count(&start), 3, "never by itself");
}

/// Also what the application does on a system where it cannot call.
#[gpui_kit::test]
async fn without_calls_a_meeting_is_planned_and_told_but_has_no_way_in(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("meet-plan"), FakeServer::start());
    {
        let mut world = server.world();
        world.is_talking = true;
        world.has_meetings = true;
        offices(&mut world);
    }
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    assert!(!run.is_shown("chat-call"));
    run.click("chat-meeting");
    assert!(run.is_shown("meeting-when") && !run.is_shown("meeting-room"));
    run.press("escape");

    server
        .world()
        .meet(RAKIT, PLANNED.0, DEWI_HERE, &soon("Cek rak"));
    run.until("the reminder", |run| run.is_shown("show-reminder"));
    assert!(!run.is_shown("join-reminder"));
    assert!(!run.is_shown(("meeting-join", PLANNED.0)));
    run.click("show-reminder");
    assert!(run.is_shown("meeting-panel") && !run.is_shown("join-meeting"));
    assert!(run.line_of(PLANNED).contains("Cek rak"));

    // Dewi changes it, and then calls it off.
    server
        .world()
        .meet(RAKIT, PLANNED.0, DEWI_HERE, &soon("Cek gudang"));
    run.until("the change", |run| {
        run.line_of(PLANNED).contains("Cek gudang")
    });
    let mut plan = soon("Cek gudang");
    plan["is_cancelled"] = json!(true);
    server.world().meet(RAKIT, PLANNED.0, DEWI_HERE, &plan);
    run.until("it is off", |run| !run.is_shown("meeting-panel"));
    let words = inupm_ui::text_with("line.no_meeting", "title", "Cek gudang");
    assert_eq!(run.line_of(PLANNED), *words);
    assert!(
        !words.contains("Dewantari"),
        "it may have been someone else"
    );

    // One's own goes the same way.
    let id = run.plan();
    run.show(id);
    run.click("cancel-meeting");
    run.until("the server hears it", |_| {
        let world = server.world();
        world.batches.iter().any(|(_, batch)| {
            batch["commands"][0] == json!({ "command": "cancel_meeting", "meeting": id.0 })
        })
    });
    assert!(run.data(|data| data.meeting(id).is_none()));
}

#[gpui_kit::test]
async fn a_room_is_set_up_and_taken_for_a_meeting(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("meet-room"), FakeServer::start());
    {
        // With calls, the way to plan is in the menu of the button that calls.
        let mut world = server.world();
        world.is_talking = true;
        world.has_meetings = true;
        offices(&mut world);
    }
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.click("chat-meeting");
    assert!(!run.is_shown("meeting-room"), "there is none yet");
    run.press("escape");

    let shell = run.shell.clone();
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_settings(Some(inupm_settings::Section::Rooms), window, cx);
        });
    });
    run.settle();
    run.click("new-room");
    run.click("confirm-form");
    assert!(run.is_shown("confirm-form"), "it needs a name");
    run.write("Aula");
    run.click("confirm-form");
    let rooms = |run: &mut Run<'_>| run.data(Workspace::bookable_rooms);
    run.until("the server has it", |run| {
        let world = server.world();
        let mut sent = world.batches.iter().map(|(_, batch)| &batch["commands"][0]);
        let is_sent = sent.any(|it| it["command"] == "create_room" && it["name"] == "Aula");
        drop(world);
        is_sent && rooms(run).len() == 1
    });
    let room = rooms(&mut run)[0].0;
    run.click(("delete-room", room.0));
    assert_eq!(rooms(&mut run), []);
    run.click("undo-room");
    assert_eq!(rooms(&mut run).len(), 1);

    let plan = |data: &Workspace| MeetingPlan {
        title: "Cek rak".into(),
        at: data.now().plus_minutes(60),
        minutes: 30,
        people: Vec::new(),
        room: Some(room),
        note: "".into(),
    };
    let id = run.change(|data| data.plan_meeting(GENERAL, plan(data)).expect("free"));
    run.until("the server has the meeting", |_| {
        let world = server.world();
        let mut sent = world.batches.iter().map(|(_, batch)| &batch["commands"][0]);
        sent.any(|it| it["command"] == "plan_meeting" && it["room"] == json!(room.0))
    });
    let taken = run.data(|data| data.meeting_rooms(&plan(data), None));
    assert_eq!(taken, [(room, false)]);
    run.show(id);
    assert!(run.is_shown("meeting-panel"));
}
