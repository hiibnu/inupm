//! What somebody has for themselves: messages that wait, drafts, and what the
//! window says when a server does not take them.

use gpui_kit::{
    EntityInputHandler,
    component::{WindowExt, input::AnyInputState},
    test::TestWindowExt,
};
use inupm_domain::{DraftPlace, Moment, SendPlace};
use inupm_protocol::Capability;

use super::{
    super::network::Network,
    screen::{Seen, TASK, gained},
    *,
};

const TALK: DraftPlace = DraftPlace::Chat(GENERAL);

pub(super) fn offers() -> Vec<Capability> {
    [&Capability::STEP_5[..], &Capability::STEP_7].concat()
}

pub(super) fn own(records: &[Value]) -> Value {
    json!([{ "scope": "own", "records": records }])
}

/// Everything again, from a server that keeps what is one's own.
pub(super) async fn open(cx: &mut TestAppContext) -> Seen {
    let seen = Seen::open(cx).await;
    let mut everything = all(6);
    everything.capabilities = offers();
    everything
        .scopes
        .extend(from_value::<Vec<_>>(own(&[])).expect("a scope"));
    seen.heard.remote.update(cx, |remote, _| {
        remote.phase = Phase::Asking;
    });
    seen.heard
        .hear(News::Snapshot(company(), Ok(everything)), cx);
    greet(&seen.heard, 6, cx);
    // What this device had alone goes first.
    while seen.heard.remote.read_with(cx, |remote, _| {
        let replica = remote.replica.as_ref().expect("a copy");
        replica.next_batch().is_some()
    }) {
        answer(&seen.heard, Outcome::Accepted, 6, cx);
    }
    seen.heard.events.borrow_mut().clear();
    Seen::draw(cx);
    seen
}

pub(super) fn greet(heard: &Heard, seq: u64, cx: &mut TestAppContext) {
    heard
        .remote
        .update(cx, |remote, _| remote.phase = Phase::Joining(LINE));
    let ServerFrame::Hello(mut hello) = hello(seq) else {
        panic!("a hello");
    };
    hello.capabilities = offers();
    heard.hear(News::Frame(LINE, ServerFrame::Hello(hello)), cx);
}

pub(super) fn next(heard: &Heard, cx: &mut TestAppContext) -> inupm_protocol::Batch {
    heard.remote.update(cx, |remote, _| {
        let replica = remote.replica.as_mut().expect("a copy");
        let batch = replica.next_batch().expect("it was saved").clone();
        replica.leaves(batch.id);
        remote.sending = Sending::Batch(batch.id);
        batch
    })
}

pub(super) fn answer(heard: &Heard, outcome: Outcome, seq: u64, cx: &mut TestAppContext) {
    let id = next(heard, cx).id;
    let answer = Answer {
        id,
        epoch: epoch(),
        outcome,
        replaced: Vec::new(),
        replaced_tags: Vec::new(),
        replaced_sections: Vec::new(),
        seq: inupm_protocol::Seq(seq),
    };
    heard.hear(News::Answer(id, Ok(answer)), cx);
    Seen::draw(cx);
}

pub(super) fn refuse(heard: &Heard, reason: RefusalReason, cx: &mut TestAppContext) {
    let refusal = Refusal { command: 0, reason };
    answer(heard, Outcome::Refused(refusal), 6, cx);
}

pub(super) fn change<T>(
    heard: &Heard,
    cx: &mut TestAppContext,
    act: impl FnOnce(&mut Workspace) -> T,
) -> T {
    let done = heard.workspace.update(cx, |data, cx| {
        cx.notify();
        act(data)
    });
    Seen::draw(cx);
    done
}

pub(super) fn told(seen: &Seen, cx: &mut TestAppContext) -> Vec<String> {
    seen.shell.read_with(cx, crate::Shell::untaken_words)
}

pub(super) fn shows(seen: &Seen, id: &'static str, cx: &mut TestAppContext) -> bool {
    cx.update_window(seen.main, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .expect("the window stays open")
}

pub(super) fn click(seen: &Seen, id: &'static str, cx: &mut TestAppContext) {
    cx.update_window(seen.main, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .expect("the window stays open");
    Seen::draw(cx);
}

pub(super) fn press(
    seen: &Seen,
    cx: &mut TestAppContext,
    act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
) {
    cx.update_window(seen.main, |_, window, cx| act(window, cx))
        .expect("the window stays open");
    Seen::draw(cx);
}

fn words(heard: &Heard, cx: &mut TestAppContext) -> String {
    heard.workspace.read_with(cx, |data, _| {
        data.draft(TALK).map_or_default(|it| it.text.to_string())
    })
}

fn written(seen: &Seen, cx: &mut TestAppContext) -> String {
    seen.shell.read_with(cx, |shell, cx| {
        let composer = shell.active_chat().read(cx).composer().read(cx);
        composer.draft(cx).to_string()
    })
}

fn draft(version: u64, text: &str, others: &[(u64, &str)]) -> Value {
    let others: Vec<_> = others
        .iter()
        .map(|(version, text)| json!({ "version": version, "text": text }))
        .collect();
    json!([{
        "record": "draft", "place": { "place": "conversation", "id": GENERAL.0 },
        "version": version, "text": text, "written_at": 1_798_260_612_846_u64,
        "others": others,
    }])
}

fn plan(heard: &Heard, text: &str, cx: &mut TestAppContext) -> inupm_domain::ScheduledId {
    let id = change(heard, cx, |data| {
        let at: Moment = data.now().plus_minutes(60);
        data.schedule(SendPlace::chat(GENERAL), text, at)
    });
    id.expect("it waits")
}

fn scheduled(id: inupm_domain::ScheduledId, body: &str, problem: Option<&str>) -> Value {
    let mut record = json!({
        "record": "scheduled", "message": id.on_wire(), "conversation": GENERAL.0,
        "body": body, "at": 4_102_444_800_000_u64,
    });
    if let Some(problem) = problem {
        record["problem"] = json!(problem);
    }
    json!([record])
}

/// Requests go to an address where nobody answers, and what the network says
/// about that is left alone.
pub(super) fn connect(heard: &Heard, cx: &mut TestAppContext) -> impl Sized + use<> {
    heard.remote.update(cx, |remote, _| {
        let session = from_value(json!("ab".repeat(32))).expect("a session");
        let (network, news) = Network::start(&remote.address, session).expect("a thread");
        remote.network = Some(network);
        news
    })
}

/// Fault b: a snapshot could hold a batch whose answer got lost, and nothing in
/// it would say so.
#[gpui_kit::test]
async fn the_batch_in_doubt_is_settled_before_everything_is_loaded(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    change(heard, cx, |data| {
        data.post(GENERAL, "Sekali").expect("said")
    });
    let batch = next(heard, cx);
    let _news = connect(heard, cx);
    // The answer never came, and the server cannot go on from this copy.
    heard.remote.update(cx, |remote, _| {
        remote.sending = Sending::Nothing;
        remote.is_known = true;
        remote.phase = Phase::Joining(LINE);
    });
    let ServerFrame::Hello(mut hello) = hello(9) else {
        panic!("a hello");
    };
    hello.capabilities = offers();
    hello.resume = Resume::Reload;
    heard.hear(News::Frame(LINE, ServerFrame::Hello(hello)), cx);
    heard.remote.read_with(cx, |remote, _| {
        assert!(matches!(remote.phase, Phase::Settling(id) if id == batch.id));
    });
    let answer = Answer {
        id: batch.id,
        epoch: epoch(),
        outcome: Outcome::Accepted,
        replaced: Vec::new(),
        replaced_tags: Vec::new(),
        replaced_sections: Vec::new(),
        seq: inupm_protocol::Seq(7),
    };
    heard.hear(News::Answer(batch.id, Ok(answer)), cx);
    heard.remote.read_with(cx, |remote, _| {
        assert!(matches!(remote.phase, Phase::Asking));
    });
    let mut everything = all(9);
    everything.capabilities = offers();
    let inupm_protocol::Command::SendMessage(sent) = &batch.commands[0] else {
        panic!("{batch:?}");
    };
    let said = json!([{
        "record": "message", "id": sent.id, "conversation": GENERAL.0, "position": 1,
        "author": 1, "at": 1_798_260_612_846_u64,
        "content": { "type": "text", "body": "Sekali", "is_edited": false },
    }]);
    let said: Vec<inupm_protocol::Record> = from_value(said).expect("a message");
    everything.scopes[1].records.extend(said);
    everything
        .scopes
        .extend(from_value::<Vec<_>>(own(&[])).expect("a scope"));
    heard.hear(News::Snapshot(company(), Ok(everything)), cx);
    assert_eq!(heard.said(cx), 1);
    heard.remote.read_with(cx, |remote, _| {
        assert_eq!(remote.replica.as_ref().expect("a copy").waiting(), 0);
    });
}

/// A file was gone, so the batch never arrived. Asking for it without end would
/// keep the snapshot away.
#[gpui_kit::test]
async fn a_batch_that_never_arrived_holds_nothing_up(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    change(heard, cx, |data| data.post(GENERAL, "Nanti").expect("said"));
    let id = next(heard, cx).id;
    let _news = connect(heard, cx);
    heard
        .remote
        .update(cx, |remote, _| remote.phase = Phase::Settling(id));
    let state = from_value(json!({ "id": 5, "missing": [0] })).expect("a state");
    let file = 5_u64.try_into().expect("an ID");
    heard.hear(News::NotWhole(id, file, Ok(state)), cx);
    heard.remote.read_with(cx, |remote, _| {
        assert!(matches!(remote.phase, Phase::Asking));
        assert_eq!(remote.replica.as_ref().expect("a copy").waiting(), 1);
    });
    assert_eq!(heard.said(cx), 1);
}

#[gpui_kit::test]
async fn a_draft_goes_after_a_rest_and_when_the_window_is_left(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    change(heard, cx, |data| data.set_draft(TALK, "Belum selesai"));
    let waiting = |cx: &mut TestAppContext| {
        heard.remote.read_with(cx, |remote, _| {
            let is_resting = remote.resting.is_some();
            (
                remote.replica.as_ref().expect("a copy").waiting(),
                is_resting,
            )
        })
    };
    assert_eq!(waiting(cx), (0, true));
    // The rest is counted by the real clock, the timer by that of the test.
    let begin = std::time::Instant::now();
    let rest = Duration::from_secs(inupm_protocol::limits::DRAFT_REST);
    while begin.elapsed() <= rest {
        std::thread::sleep(rest.saturating_sub(begin.elapsed()) + Duration::from_millis(5));
    }
    assert_eq!(waiting(cx), (0, true));
    cx.executor().advance_clock(rest);
    cx.run_until_parked();
    assert_eq!(waiting(cx), (1, false));
    answer(heard, Outcome::Accepted, 7, cx);
    change(heard, cx, |data| data.set_draft(TALK, "Belum selesai juga"));
    assert!(waiting(cx).1);
    seen.act(cx, crate::Shell::finish);
    heard.workspace.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let (_, is_resting) = waiting(cx);
    assert!(!is_resting);
    let batch = next(heard, cx);
    assert!(
        matches!(&batch.commands[..], [inupm_protocol::Command::SetDraft { text, .. }]
            if text == "Belum selesai juga"),
        "{batch:?}"
    );
}

#[gpui_kit::test]
async fn words_from_another_device_come_without_touching_unsent_ones(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    let bring = |from: u64, record: &Value, cx: &mut TestAppContext| {
        let frame = json!({
            "frame": "delivery", "from": from, "to": from + 1, "records": record,
        });
        heard.hear(News::Frame(LINE, from_value(frame).expect("one")), cx);
        Seen::draw(cx);
    };
    bring(6, &draft(7, "satu dua", &[]), cx);
    assert_eq!(written(&seen, cx), "satu dua");
    // The caret stays in the middle.
    seen.act(cx, |shell, window, cx| {
        let composer = shell.active_chat().read(cx).composer().clone();
        composer.update(cx, |composer, cx| composer.focus(window, cx));
    });
    press(&seen, cx, |window, cx| {
        for _ in 0..4 {
            window.press("left", cx);
        }
    });
    bring(7, &draft(8, "satu dua tiga", &[]), cx);
    assert_eq!(written(&seen, cx), "satu dua tiga");
    press(&seen, cx, |window, cx| window.input("!", cx));
    assert_eq!(written(&seen, cx), "satu! dua tiga");
    change(heard, cx, |data| data.set_draft(TALK, "punya saya"));
    bring(8, &draft(9, "punya ponsel", &[]), cx);
    assert_eq!(written(&seen, cx), "punya saya");
}

/// The field does not report a word before it is complete.
#[gpui_kit::test]
async fn a_word_that_is_being_composed_is_not_replaced(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let compose = |words: &'static str, cx: &mut TestAppContext| {
        press(&seen, cx, |window, cx| {
            let Some(AnyInputState::Textarea(field)) = window.focused_input(cx) else {
                panic!("the caret is in the field");
            };
            field.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, words, None, window, cx);
            });
        });
    };
    seen.act(cx, |shell, window, cx| {
        let composer = shell.active_chat().read(cx).composer().clone();
        composer.update(cx, |composer, cx| composer.focus(window, cx));
    });
    Seen::draw(cx);
    compose("nihon", cx);
    let elsewhere = json!({
        "frame": "delivery", "from": 6, "to": 7, "records": draft(7, "ponsel", &[]),
    });
    let elsewhere = News::Frame(LINE, from_value(elsewhere).expect("a frame"));
    seen.heard.hear(elsewhere, cx);
    Seen::draw(cx);
    assert_eq!(written(&seen, cx), "nihon");
    compose("", cx);
    assert_eq!(words(&seen.heard, cx), "", "it was given up");
}

#[gpui_kit::test]
async fn other_words_stand_above_the_field_until_someone_decides(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    let frame = delivery(6, 7, &draft(7, "utama", &[(5, "dari ponsel"), (6, "lagi")]));
    heard.hear(News::Frame(LINE, frame), cx);
    Seen::draw(cx);
    assert!(shows(&seen, "other-words", cx));
    click(&seen, "insert-other", cx);
    assert_eq!(words(heard, cx), "utama\ndari ponsel");
    assert_eq!(written(&seen, cx), "utama\ndari ponsel");
    assert!(shows(&seen, "other-words", cx), "the second one is there");
    click(&seen, "remove-other", cx);
    assert!(!shows(&seen, "other-words", cx));
    assert_eq!(words(heard, cx), "utama\ndari ponsel");
}

/// Fault e: each of them can be read, copied, and put away by itself.
#[gpui_kit::test]
async fn refused_words_stand_below_each_other(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    for text in ["Usul pertama", "Usul kedua"] {
        change(heard, cx, |data| data.post(GENERAL, text).expect("said"));
        refuse(heard, RefusalReason::Unavailable, cx);
    }
    assert_eq!(told(&seen, cx), ["Usul pertama", "Usul kedua"]);
    let places = cx
        .update_window(seen.main, |_, window, cx| {
            window.render_frame(cx);
            [1_u64, 2].map(|id| {
                let row = window.find(("refused", id)).bounds();
                let copy = window.within(("refused", id)).find("copy-refused");
                (row, copy.bounds())
            })
        })
        .expect("the window stays open");
    let [(first, copy_first), (second, copy_second)] = places;
    assert!(first.bottom() <= second.top(), "{first:?} {second:?}");
    assert!(first.contains(&copy_first.center()));
    assert!(second.contains(&copy_second.center()));
    cx.update_window(seen.main, |_, window, cx| {
        window.within(("refused", 1_u64)).click("copy-refused", cx);
    })
    .expect("the window stays open");
    Seen::draw(cx);
    assert_eq!(told(&seen, cx), ["Usul kedua"]);
    heard.remote.read_with(cx, |remote, _| {
        let left = remote.replica.as_ref().expect("a copy").unsent();
        let left: Vec<_> = left.iter().map(|it| it.text.as_str()).collect();
        assert_eq!(left, ["Usul kedua"]);
    });
}

/// The server only says that a place cannot be used. The device knows more.
#[gpui_kit::test]
async fn words_for_an_archived_place_say_so(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    heard.hear(News::Frame(LINE, gained(6)), cx);
    // Two changes, because one batch is refused as a whole.
    change(heard, cx, |data| {
        data.post(GENERAL, "Usul saya").expect("said");
    });
    assert!(change(heard, cx, |data| data.comment(TASK, "Sudah dihitung")));
    let mut frame = serde_json::to_value(gained(7)).expect("JSON");
    frame["gained"].as_array_mut().expect("scopes").remove(0);
    frame["gained"][0]["records"][0]["is_archived"] = json!(true);
    let mut channel = serde_json::to_value(all(6)).expect("JSON")["scopes"]
        .as_array()
        .expect("scopes")
        .iter()
        .find(|it| it["scope"] == "conversation")
        .expect("the channel")
        .clone();
    channel["records"][0]["is_archived"] = json!(true);
    frame["gained"]
        .as_array_mut()
        .expect("scopes")
        .push(channel);
    let frame = from_value(frame).expect("a delivery");
    heard.hear(News::Frame(LINE, frame), cx);
    Seen::draw(cx);
    for _ in 0..2 {
        refuse(heard, RefusalReason::Unavailable, cx);
    }
    assert_eq!(told(&seen, cx), ["Usul saya", "Sudah dihitung"]);
    let titles = seen.shell.read_with(cx, crate::Shell::untaken_titles);
    let reasons = ["channel.is_archived", "project.is_archived"].map(inupm_ui::text);
    for (title, reason) in titles.iter().zip(&reasons) {
        assert!(title.ends_with(reason.as_ref()), "{title}");
    }
}

#[gpui_kit::test]
async fn a_change_that_came_after_sending_is_a_draft_again(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    let id = plan(heard, "Rapat jam 9", cx);
    answer(heard, Outcome::Accepted, 7, cx);
    let waits = scheduled(id, "Rapat jam 9", None);
    heard.hear(News::Frame(LINE, delivery(6, 7, &waits)), cx);
    change(heard, cx, |data| data.edit_scheduled(id, "Rapat jam 10"));
    refuse(heard, RefusalReason::Unavailable, cx);
    assert_eq!(words(heard, cx), "Rapat jam 10");
    assert_eq!(told(&seen, cx), Vec::<String>::new());
    heard.remote.read_with(cx, |remote, _| {
        assert_eq!(remote.replica.as_ref().expect("a copy").unsent(), []);
    });
}

#[gpui_kit::test]
async fn what_could_not_be_sent_is_told_once_with_its_words(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    let id = plan(heard, "Selamat pagi", cx);
    answer(heard, Outcome::Accepted, 7, cx);
    let record = |problem| scheduled(id, "Selamat pagi", problem);
    heard.hear(News::Frame(LINE, delivery(6, 7, &record(None))), cx);
    Seen::draw(cx);
    assert_eq!(told(&seen, cx), Vec::<String>::new());
    let closed = record(Some("closed"));
    heard.hear(News::Frame(LINE, delivery(7, 8, &closed)), cx);
    Seen::draw(cx);
    assert_eq!(told(&seen, cx), ["Selamat pagi"]);
    for button in ["copy-refused", "move-refused", "delete-refused"] {
        assert!(shows(&seen, button, cx), "{button}");
    }
    heard.workspace.update(cx, |_, cx| cx.notify());
    Seen::draw(cx);
    assert_eq!(told(&seen, cx), ["Selamat pagi"], "once");
    click(&seen, "delete-refused", cx);
    assert_eq!(told(&seen, cx), Vec::<String>::new());
    heard.workspace.read_with(cx, |data, _| {
        assert!(data.scheduled(id).is_none());
    });
}

/// Its buttons would delete a message that goes out after all.
#[gpui_kit::test]
async fn a_notice_goes_once_another_device_gave_it_a_new_time(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    let id = plan(heard, "Selamat pagi", cx);
    answer(heard, Outcome::Accepted, 7, cx);
    let gone = scheduled(id, "Selamat pagi", Some("gone"));
    heard.hear(News::Frame(LINE, delivery(6, 7, &gone)), cx);
    Seen::draw(cx);
    assert_eq!(told(&seen, cx), ["Selamat pagi"]);
    let again = scheduled(id, "Selamat pagi", None);
    heard.hear(News::Frame(LINE, delivery(7, 8, &again)), cx);
    Seen::draw(cx);
    assert_eq!(told(&seen, cx), Vec::<String>::new());
}

/// It is told once, and from then on the page of drafts has the words.
#[gpui_kit::test]
async fn one_without_a_place_is_a_row_that_can_be_deleted(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    let id = plan(heard, "Selamat pagi", cx);
    answer(heard, Outcome::Accepted, 7, cx);
    let mut gone = scheduled(id, "Selamat pagi", Some("gone"));
    gone[0]["conversation"] = json!(4_711);
    heard.hear(News::Frame(LINE, delivery(6, 7, &gone)), cx);
    Seen::draw(cx);
    click(&seen, "drafts", cx);
    let row = cx.update_window(seen.main, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(("waiting", id.0)).is_some()
    });
    assert!(row.expect("the window stays open"));
}

/// Sending took place while someone deleted it.
#[gpui_kit::test]
async fn one_that_was_deleted_too_late_can_be_found(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let heard = &seen.heard;
    let id = plan(heard, "Selamat pagi", cx);
    let message = id.on_wire().expect("an ID");
    answer(heard, Outcome::Accepted, 7, cx);
    let waits = scheduled(id, "Selamat pagi", None);
    heard.hear(News::Frame(LINE, delivery(6, 7, &waits)), cx);
    change(heard, cx, |data| data.cancel_scheduled(id).expect("gone"));
    let mut said = self::message(message.get());
    said[0]["author"] = json!(1);
    heard.hear(News::Frame(LINE, delivery(7, 8, &said)), cx);
    refuse(heard, RefusalReason::Unavailable, cx);
    assert!(shows(&seen, "show-sent", cx));
}

/// Fault c: a copy that this version cannot show says that it needs the server.
#[gpui_kit::test]
fn a_copy_of_another_version_needs_a_connection(cx: &mut TestAppContext) {
    let heard = Heard::online(cx);
    heard.remote.update(cx, |remote, _| {
        assert!(!remote.has_old_copy());
        let copy = remote.replica.as_ref().expect("a copy").to_bytes();
        let mut copy: Value = serde_json::from_slice(&copy.expect("bytes")).expect("a file");
        copy["records"] = json!(inupm_protocol::SHOWN_FROM - 1);
        let copy = serde_json::to_vec(&copy).expect("bytes");
        remote.replica = Some(Replica::read(&copy).expect("still a copy"));
        assert!(remote.has_old_copy());
    });
}
