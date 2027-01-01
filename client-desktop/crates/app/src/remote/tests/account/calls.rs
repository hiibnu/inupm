//! Calls, as far as this device decides about them: the media are put in by
//! hand, because no test may open a microphone.

mod meetings;
mod sharing;

use std::{cell::RefCell, rc::Rc};

use inupm_domain::{CallState, MemberId};
use inupm_media::{End, Fact, Line, Person, Quality, Trouble};
use inupm_protocol::{CallSeat, CallState as Wire};

use super::{super::server::CALL, *};
use crate::{
    calls::trouble_words,
    remote::{CallNews, CallPlace, RemoteEvent},
};

const DEWI_HERE: u64 = 2;
const HERE: CallPlace = CallPlace {
    chat: GENERAL,
    meeting: None,
};

type News = Rc<RefCell<Vec<CallNews>>>;

fn path(what: &str) -> String {
    format!("POST /v1/workspaces/{RAKIT}/calls/{what}")
}

/// Rani in the channel, on a server with calls.
async fn sit_down<'a>(
    cx: &'a mut TestAppContext,
    folder: &Folder,
    server: &FakeServer,
) -> (Run<'a>, News) {
    {
        let mut world = server.world();
        world.is_talking = true;
        world.has_calls = true;
        offices(&mut world);
    }
    let mut run = Run::open(cx, folder, server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.until("the channel can be called", |run| {
        run.data(|data| data.can_call(GENERAL))
    });
    let news = News::default();
    let (told, remote) = (Rc::clone(&news), run.cx.update(|cx| remote::current(cx)));
    run.cx.update(|cx| {
        let remote = remote.expect("a server");
        cx.subscribe(&remote, move |_, event: &RemoteEvent, _| {
            if let RemoteEvent::Call(news) = event {
                told.borrow_mut().push(*news);
            }
        })
        .detach();
    });
    (run, news)
}

impl Run<'_> {
    fn call(&mut self) {
        let shell = self.shell.clone();
        self.act(|window, cx| {
            shell.update(cx, |shell, cx| shell.call_in(GENERAL, window, cx));
        });
    }

    fn is_talking(&mut self) -> bool {
        self.data(|data| {
            data.my_call()
                .is_some_and(|it| it.state == CallState::Running)
        })
    }

    fn talk(&mut self) -> CallSeat {
        self.call();
        self.until("a call", Self::is_talking);
        self.data(Workspace::call_seat).expect("a seat")
    }

    fn hear(&mut self, seat: CallSeat, fact: Fact) {
        self.remote(|remote, cx| remote.hear_fact(seat, fact, cx));
    }

    fn is_muted(&mut self) -> bool {
        self.data(|data| {
            let me = data.my_call().and_then(|it| it.caller(data.me()));
            me.expect("in a call").is_muted
        })
    }
}

fn asked(server: &FakeServer, what: &str) -> Vec<serde_json::Value> {
    let world = server.world();
    let all = world.asked.iter().filter(|it| it.0 == what);
    all.map(|it| it.1.clone()).collect()
}

fn person(seat: CallSeat) -> Person {
    Person {
        seat,
        is_muted: false,
        has_camera: false,
        has_hand_up: false,
        is_sharing: false,
        quality: Quality::Good,
    }
}

fn dewi() -> CallSeat {
    format!("{DEWI_HERE}-90").parse().expect("a seat")
}

#[gpui_kit::test]
async fn a_call_shows_at_once_and_begins_with_the_answer(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call"), FakeServer::start());
    let (mut run, news) = sit_down(cx, &folder, &server).await;
    server.world().hold(&path("start"));
    run.call();
    assert!(run.is_shown("call-waiting") && !run.is_talking());
    // Once is enough, however often someone clicks.
    run.call();
    server.release();
    run.until("a call", Run::is_talking);
    assert_eq!(asked(&server, "start").len(), 1);
    assert!(run.is_shown("call-mute") && run.is_shown("call-devices"));

    let seat = run.data(Workspace::call_seat).expect("a seat");
    run.click("call-leave");
    assert!(!run.is_shown("call-page"));
    run.until("the server hears it", |_| {
        !asked(&server, "leave").is_empty()
    });
    assert_eq!(asked(&server, "leave")[0]["seat"], json!(seat));
    run.until("the call is over", |run| {
        run.data(|data| data.call_in_chat(GENERAL).is_none())
    });
    assert!(news.borrow().is_empty(), "whoever leaves knows");
}

#[gpui_kit::test]
async fn whoever_does_not_wait_gives_the_seat_back(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-cancel"), FakeServer::start());
    let (mut run, news) = sit_down(cx, &folder, &server).await;
    server.world().hold(&path("start"));
    run.call();
    run.click("call-leave");
    assert!(!run.is_shown("call-page"));
    server.release();
    run.until("the seat is free again", |_| {
        !asked(&server, "leave").is_empty()
    });
    assert!(!run.is_talking() && news.borrow().is_empty());
}

#[gpui_kit::test]
async fn a_call_that_cannot_begin_says_why(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-no"), FakeServer::start());
    let (mut run, news) = sit_down(cx, &folder, &server).await;
    let answers = [
        (200, json!({ "result": "full" }), CallNews::Full),
        (404, json!({ "error": "unavailable" }), CallNews::NotHere),
        (
            429,
            json!({ "error": "too_many", "wait": 9 }),
            CallNews::TooMany,
        ),
        (503, json!({ "error": "failed" }), CallNews::Failing),
    ];
    for (status, body, why) in answers {
        server.world().plan(&path("start"), status, body);
        run.call();
        run.until("an answer", |_| !news.borrow().is_empty());
        assert_eq!(news.borrow_mut().split_off(0), [why]);
        assert!(!run.is_shown("call-page"));
    }
    assert_eq!(server.world().count(&path("start")), 4, "never by itself");
}

#[gpui_kit::test]
async fn a_call_rings_and_is_answered_or_not(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-ring"), FakeServer::start());
    let (mut run, news) = sit_down(cx, &folder, &server).await;
    let ring = |server: &FakeServer| {
        let mut world = server.world();
        world.call(RAKIT, DEWI_HERE, Wire::Ringing, &[DEWI_HERE]);
    };
    ring(&server);
    run.until("it rings", |run| run.is_shown("decline-call"));
    run.click("decline-call");
    run.until("the caller hears it", |_| {
        !asked(&server, "decline").is_empty()
    });
    run.until("it is over", |run| {
        run.data(|data| data.call_in_chat(GENERAL).is_none())
    });
    assert!(!run.is_shown("decline-call"));

    ring(&server);
    run.until("it rings again", |run| run.is_shown("answer-call"));
    // Whoever could not come is still called.
    let failed = json!({ "error": "failed" });
    server.world().plan(&path("join"), 503, failed);
    server.world().hold(&path("join"));
    run.click("answer-call");
    assert!(run.is_shown("call-waiting") && !run.is_shown("answer-call"));
    server.release();
    run.until("it rings on", |run| run.is_shown("answer-call"));
    assert_eq!(news.borrow_mut().split_off(0), [CallNews::Failing]);
    run.click("answer-call");
    run.until("a call", Run::is_talking);
    assert_eq!(asked(&server, "join")[0], json!({ "call": CALL + 1 }));
    assert!(asked(&server, "start").is_empty(), "nobody is rung back");
    run.data(|data| assert_eq!(data.my_call().expect("a call").people.len(), 2));

    // Dewi hangs up.
    let mut world = server.world();
    world.call(RAKIT, DEWI_HERE, Wire::Talked, &[]);
    drop(world);
    run.until("it ends", |run| !run.is_talking());
    assert_eq!(*news.borrow(), [CallNews::Over]);
    assert!(!run.is_shown("call-page"));
}

#[gpui_kit::test]
async fn a_call_goes_on_with_another_device(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-else"), FakeServer::start());
    let (mut run, news) = sit_down(cx, &folder, &server).await;
    let seat = run.talk();
    run.hear(seat, Fact::Line(Line::Ended(End::Removed)));
    assert!(!run.is_talking() && !run.is_shown("call-page"));
    run.pass(Duration::from_secs(2));
    // The late leaving of this one could already have ended it, on this server
    // that has only one device.
    assert_eq!(news.borrow().len(), 1);

    let seat = run.talk();
    news.borrow_mut().clear();
    run.hear(seat, Fact::Line(Line::Ended(End::Lost)));
    assert_eq!(*news.borrow(), [CallNews::Lost(HERE)]);
    run.settle();
    assert!(run.is_shown("call-reconnect"));
    run.click("call-reconnect");
    run.until("a call again", Run::is_talking);
    let next = run.data(Workspace::call_seat).expect("a seat");
    assert_ne!(next, seat);
    // What the old stay still says counts for nothing.
    run.hear(seat, Fact::Line(Line::Ended(End::Lost)));
    assert!(run.is_talking());
}

#[gpui_kit::test]
async fn a_call_outlasts_this_server(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-down"), FakeServer::start());
    let (mut run, news) = sit_down(cx, &folder, &server).await;
    let seat = run.talk();
    run.hear(seat, Fact::Line(Line::Connected));
    server.set_down(true);
    run.until_later("no connection", |run| {
        run.data(|data| data.connection() == Connection::Offline)
    });
    assert!(run.is_talking() && run.is_shown("call-page"));
    run.click("call-mute");
    assert!(run.is_muted());
    server.set_down(false);
    run.live();
    assert!(run.is_talking() && news.borrow().is_empty());
    assert_eq!(run.data(Workspace::call_seat), Some(seat));
    assert_eq!(asked(&server, "leave").len(), 0);
}

#[gpui_kit::test]
async fn a_click_is_not_undone_by_what_was_said_before_it(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-mute"), FakeServer::start());
    let (mut run, _) = sit_down(cx, &folder, &server).await;
    let seat = run.talk();
    let mut me = person(seat);
    run.hear(seat, Fact::Line(Line::Connected));
    run.hear(seat, Fact::People(vec![me, person(dewi())]));
    run.click("call-mute");
    run.hear(seat, Fact::People(vec![me]));
    assert!(run.is_muted(), "that is from before the click");
    me.is_muted = true;
    run.hear(seat, Fact::People(vec![me]));
    me.is_muted = false;
    run.hear(seat, Fact::People(vec![me]));
    assert!(!run.is_muted(), "and this is from after it");

    // A camera that the system refuses is off again, and the page says where to go.
    run.click("call-camera");
    run.hear(seat, Fact::Trouble(Trouble::CameraRefused));
    let has_camera = run.data(|data| {
        let me = data.my_call().and_then(|it| it.caller(data.me()));
        me.expect("in a call").has_camera
    });
    assert!(!has_camera);
    assert_eq!(
        run.label("call-state"),
        *text(trouble_words(Trouble::CameraRefused))
    );

    // One that is not muted any more but was not taken is muted again, also if
    // nothing else says that it did not work.
    run.click("call-mute");
    me.is_muted = true;
    run.hear(seat, Fact::People(vec![me]));
    run.click("call-mute");
    run.hear(seat, Fact::Trouble(Trouble::MicrophoneFailed));
    run.hear(seat, Fact::People(vec![me]));
    assert!(run.is_muted(), "nobody hears them");
    run.hear(seat, Fact::Line(Line::Reconnecting));
    assert!(
        run.label("call-state")
            .contains(&*text("call.reconnecting"))
    );
}

#[gpui_kit::test]
async fn an_idle_call_paints_nothing(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-idle"), FakeServer::start());
    let (mut run, _) = sit_down(cx, &folder, &server).await;
    server
        .world()
        .call(RAKIT, DEWI_HERE, Wire::Running, &[DEWI_HERE]);
    run.until("a call to join", |run| {
        run.data(|data| data.call_in_chat(GENERAL).is_some())
    });
    let seat = run.talk();
    run.hear(seat, Fact::Line(Line::Connected));
    let people = Fact::People(vec![person(seat), person(dewi())]);
    run.hear(seat, people.clone());
    run.hear(seat, Fact::Speaking(vec![dewi()]));
    let speakers = run.data(Workspace::speakers);
    assert_eq!(speakers, [MemberId(DEWI_HERE)]);
    run.hear(seat, Fact::Speaking(Vec::new()));
    run.settle();

    let paints = Rc::new(RefCell::new(0));
    let shell = run.shell.clone();
    run.cx.update(|cx| {
        let view = shell.read(cx).call_view().expect("the page").clone();
        let counted = Rc::clone(&paints);
        cx.observe(&shell, move |_, _| *counted.borrow_mut() += 1)
            .detach();
        let counted = Rc::clone(&paints);
        cx.observe(&view, move |_, _| *counted.borrow_mut() += 1)
            .detach();
    });
    run.pass(Duration::from_secs(20));
    assert_eq!(*paints.borrow(), 0);
}

/// Names of 60 letters without a space, and more people than tiles.
#[gpui_kit::test]
async fn long_names_and_many_people_stay_within_their_tiles(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-many"), FakeServer::start());
    let (mut run, _) = sit_down(cx, &folder, &server).await;
    {
        let mut world = server.world();
        let name = "Wolfeschlegel".repeat(5);
        let others: Vec<_> = (0..23)
            .map(|at| {
                world.add_member(
                    RAKIT,
                    &format!("{at}@kantor.example"),
                    &name[..60],
                    "member",
                )
            })
            .collect();
        world.call(RAKIT, DEWI_HERE, Wire::Running, &others);
    }
    run.until("a call to join", |run| {
        run.data(|data| data.call_in_chat(GENERAL).is_some())
    });
    let seat = run.talk();
    run.hear(seat, Fact::Line(Line::Connected));
    let names_are_within = |run: &mut Run| {
        run.settle();
        assert!(run.label("more-callers").contains("17"));
        let connecting = run.label(("caller", 5_u64));
        assert!(connecting.contains(&*text("call.is_connecting")));
        assert!(
            !connecting.contains(&*text("call.is_muted")),
            "nobody knows"
        );
        for member in 3_u64..10 {
            let (tile, name) = run.act(|window, _| {
                let tile = window.find(("caller", member)).bounds();
                (tile, window.find(("caller-name", member)).bounds())
            });
            assert!(name.left() > tile.left() && name.right() < tile.right());
        }
    };
    names_are_within(&mut run);
    let sharing = Person {
        is_sharing: true,
        ..person("3-90".parse().expect("a seat"))
    };
    run.hear(seat, Fact::People(vec![person(seat), sharing]));
    assert!(run.is_shown("shared-screen"));
    names_are_within(&mut run);
}

/// Sound and picture end with whatever they belong to.
#[gpui_kit::test]
async fn nothing_of_a_call_outlasts_its_workspace(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-out"), FakeServer::start());
    let (mut run, news) = sit_down(cx, &folder, &server).await;
    let has_stay = |run: &mut Run| run.remote(|remote, _| remote.stay().is_some());
    let first = run.talk();
    assert!(has_stay(&mut run));
    run.switch(TOKO);
    run.arrive(TOKO);
    assert!(!has_stay(&mut run));
    // Late words of it change nothing.
    run.hear(first, Fact::People(vec![person(first), person(dewi())]));
    run.hear(first, Fact::Trouble(Trouble::NoCamera));
    run.hear(first, Fact::Line(Line::Ended(End::Lost)));
    assert!(news.borrow().is_empty() && !run.is_shown("call-page"));

    run.switch(RAKIT);
    run.arrive(RAKIT);
    run.live();
    run.until("the channel can be called", |run| {
        run.data(|data| data.can_call(GENERAL))
    });
    let second = run.talk();
    assert_ne!(first, second);
    run.sign_out();
    run.until("signed out", Run::is_out);
    assert!(!has_stay(&mut run));
    run.hear(second, Fact::Line(Line::Ended(End::Removed)));
    run.pass(Duration::from_secs(2));
    assert!(news.borrow().is_empty());
}
