//! Documents on a server: two people who write at once, what goes away, and
//! what only the server knows.

use gpui_kit::{
    ClipboardItem, ElementId, EntityInputHandler,
    component::{
        WindowExt,
        input::{AnyInputState, Redo, Undo},
    },
    test::TestWindowExt,
};
use inupm_docs::{DocView, Side};
use inupm_domain::{
    ConversationId, DocId, DocVersionId, InboxReason, InboxSource, MessageId, MessagePath,
};
use inupm_inbox::RowWords;
use inupm_protocol::{Capability, Command, DocText, Load, limits};
use inupm_ui::{message_words, text};

use super::{
    own::{answer, click, next, press, refuse, shows, told},
    screen::Seen,
    *,
};
use crate::{Shell, Subject};

const AT: u64 = 1_798_260_612_846;
const PLAN: u64 = 40;
const CARD: u64 = 60;
const BODY: &str = "Satu\nDua\nTiga";

fn version(number: u32, body: &str, by: u64) -> Value {
    json!({ "number": number, "title": "Rencana", "body": body, "by": by, "from": AT,
        "at": AT + u64::from(number) })
}

fn plan(number: u32, body: &str) -> Value {
    json!({
        "record": "doc", "id": PLAN, "home": "channel", "conversation": GENERAL.0, "author": 2,
        "now": version(number, body, 2),
    })
}

fn card(id: u64, link: &Value) -> Value {
    json!({
        "record": "message", "id": id, "conversation": GENERAL.0, "position": id,
        "author": 2, "at": AT, "shares_doc": true, "doc": link,
        "content": { "type": "text", "body": "", "is_edited": false },
    })
}

fn bring(seen: &Seen, from: u64, records: &[Value], cx: &mut TestAppContext) {
    let frame = delivery(from, from + 1, &json!(records));
    seen.heard.hear(News::Frame(LINE, frame), cx);
    Seen::draw(cx);
}

/// In a channel of a server that keeps documents, with one of them.
async fn open(cx: &mut TestAppContext) -> Seen {
    let seen = Seen::open(cx).await;
    seen.heard
        .remote
        .update(cx, |remote, _| remote.phase = Phase::Joining(LINE));
    let ServerFrame::Hello(mut hello) = hello(6) else {
        panic!("a hello");
    };
    hello.capabilities = [&Capability::STEP_1[..], &Capability::STEP_8].concat();
    seen.heard
        .hear(News::Frame(LINE, ServerFrame::Hello(hello)), cx);
    let here = json!({ "frame": "presence", "is_whole": true, "came": [1] });
    let here = News::Frame(LINE, from_value(here).expect("a frame"));
    seen.heard.hear(here, cx);
    bring(&seen, 6, &[plan(3, BODY)], cx);
    seen
}

/// Opens the document and puts the caret at its end.
async fn write(cx: &mut TestAppContext) -> Seen {
    let seen = open(cx).await;
    seen.act(cx, |shell, window, cx| {
        shell.open_doc(DocId(PLAN), window, cx);
    });
    click(&seen, "edit-doc", cx);
    // That it was seen.
    settle(&seen, cx);
    seen
}

fn settle(seen: &Seen, cx: &mut TestAppContext) {
    while is_waiting(seen, cx) {
        answer(&seen.heard, Outcome::Accepted, 7, cx);
    }
}

fn page<R>(seen: &Seen, cx: &mut TestAppContext, read: impl FnOnce(&DocView) -> R) -> R {
    seen.shell.read_with(cx, |shell, cx| {
        read(shell.doc().expect("a document is open").read(cx))
    })
}

fn field<R>(
    seen: &Seen,
    cx: &mut TestAppContext,
    act: impl FnOnce(
        &mut gpui_kit::component::input::TextareaState,
        &mut gpui_kit::Window,
        &mut Context<gpui_kit::component::input::TextareaState>,
    ) -> R,
) -> R {
    cx.update_window(seen.main, |_, window, cx| {
        let Some(AnyInputState::Textarea(field)) = window.focused_input(cx) else {
            panic!("the caret is in the text");
        };
        field.update(cx, |field, cx| act(field, window, cx))
    })
    .expect("the window stays open")
}

fn typed(seen: &Seen, cx: &mut TestAppContext) -> String {
    field(seen, cx, |field, _, _| field.value().to_string())
}

fn put_caret(seen: &Seen, at: usize, cx: &mut TestAppContext) {
    field(seen, cx, |field, _, cx| {
        field.set_selected_range(at..at, cx);
    });
}

fn input(seen: &Seen, words: &str, cx: &mut TestAppContext) {
    cx.update_window(seen.main, |_, window, cx| window.input(words, cx))
        .expect("the window stays open");
    cx.run_until_parked();
}

fn undo(seen: &Seen, cx: &mut TestAppContext) {
    press(seen, cx, |window, cx| {
        window.dispatch_action(Box::new(Undo), cx);
    });
}

fn redo(seen: &Seen, cx: &mut TestAppContext) {
    press(seen, cx, |window, cx| {
        window.dispatch_action(Box::new(Redo), cx);
    });
}

fn rest(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_millis(2_100));
    cx.run_until_parked();
    Seen::draw(cx);
}

/// Whether there is something that the server did not hear of.
fn is_waiting(seen: &Seen, cx: &mut TestAppContext) -> bool {
    seen.heard.remote.read_with(cx, |remote, _| {
        let replica = remote.replica.as_ref().expect("a copy");
        replica.next_batch().is_some()
    })
}

fn is_there(seen: &Seen, id: impl Into<ElementId>, cx: &mut TestAppContext) -> bool {
    let id = id.into();
    cx.update_window(seen.main, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .expect("the window stays open")
}

fn state(seen: &Seen, cx: &mut TestAppContext) -> String {
    cx.update_window(seen.main, |_, window, cx| {
        window.render_frame(cx);
        window
            .find("doc-state")
            .label()
            .unwrap_or_default()
            .to_string()
    })
    .expect("the window stays open")
}

fn written(batch: &inupm_protocol::Batch) -> (&DocText, &DocText) {
    let [Command::WriteDoc { from, to, .. }] = &batch.commands[..] else {
        panic!("{batch:?}");
    };
    (from, to)
}

#[gpui_kit::test]
async fn two_people_write_and_both_keep_their_words(cx: &mut TestAppContext) {
    let seen = write(cx).await;
    // In the second line.
    put_caret(&seen, 8, cx);
    input(&seen, " ekor", cx);
    bring(&seen, 7, &[plan(4, "Nol\nSatu\nDua\nTiga, empat")], cx);
    assert_eq!(typed(&seen, cx), "Nol\nSatu\nDua ekor\nTiga, empat");
    let caret = field(&seen, cx, |field, _, _| field.selected_range());
    assert_eq!(caret, 17..17, "behind what was just typed");
    assert!(!is_waiting(&seen, cx), "it goes out after a rest");

    rest(cx);
    assert!(
        state(&seen, cx).contains(&*text("doc.saving")),
        "it is on its way"
    );
    let batch = next(&seen.heard, cx);
    let (from, to) = written(&batch);
    assert_eq!(from.body, "Nol\nSatu\nDua\nTiga, empat");
    assert_eq!(to.body, "Nol\nSatu\nDua ekor\nTiga, empat");
    answer(&seen.heard, Outcome::Accepted, 9, cx);
    let new = plan(5, "Nol\nSatu\nDua ekor\nTiga, empat");
    bring(&seen, 8, &[new], cx);
    assert!(state(&seen, cx).contains(&*text("doc.saved")));

    // Undo is about one's own words, and never takes away those of others.
    undo(&seen, cx);
    assert_eq!(typed(&seen, cx), "Nol\nSatu\nDua\nTiga, empat");
    undo(&seen, cx);
    assert_eq!(typed(&seen, cx), "Nol\nSatu\nDua\nTiga, empat");
}

#[gpui_kit::test]
async fn undo_leaves_the_words_of_others_after_done_and_edit(cx: &mut TestAppContext) {
    let seen = write(cx).await;
    let theirs = format!("{BODY}\nmilik Rani");
    bring(&seen, 7, &[plan(4, &theirs)], cx);
    click(&seen, "finish-doc", cx);
    click(&seen, "edit-doc", cx);
    undo(&seen, cx);
    assert_eq!(typed(&seen, cx), theirs);
    rest(cx);
    assert!(!is_waiting(&seen, cx));
}

#[gpui_kit::test]
async fn redo_brings_back_what_undo_took_beside_others(cx: &mut TestAppContext) {
    let seen = write(cx).await;
    input(&seen, " panjang", cx);
    bring(&seen, 7, &[plan(4, &format!("Nol\n{BODY}"))], cx);
    let all = format!("Nol\n{BODY} panjang");
    assert_eq!(typed(&seen, cx), all);
    for _ in 0..2 {
        undo(&seen, cx);
        assert_eq!(typed(&seen, cx), format!("Nol\n{BODY}"));
        redo(&seen, cx);
        assert_eq!(typed(&seen, cx), all);
    }
    redo(&seen, cx);
    assert_eq!(typed(&seen, cx), all, "there is no more");
    undo(&seen, cx);
    input(&seen, " lain", cx);
    let other = typed(&seen, cx);
    redo(&seen, cx);
    assert_eq!(typed(&seen, cx), other, "typing ends it");
}

#[gpui_kit::test]
async fn the_caret_stays_where_it_is_on_screen(cx: &mut TestAppContext) {
    let seen = write(cx).await;
    let lines = (0..200).map(|ix| format!("baris {ix}\n"));
    let long: String = lines.collect();
    bring(&seen, 7, &[plan(4, &long)], cx);
    put_caret(&seen, long.find("baris 100").expect("it"), cx);
    let caret = |cx: &mut TestAppContext| {
        Seen::draw(cx);
        Seen::draw(cx);
        field(&seen, cx, |field, _, _| {
            let row = field
                .display_map()
                .offset_to_display_row(field.cursor(), false);
            let row = u16::try_from(row).expect("a few");
            f32::from(
                field.scroll_offset().y + field.line_height().expect("drawn") * f32::from(row),
            )
        })
    };
    // Somewhere in the middle of the screen.
    field(&seen, cx, |field, _, cx| {
        let y = field.line_height().expect("drawn") * -92.;
        field.set_scroll_offset(gpui_kit::Point::new(gpui_kit::px(0.), y), cx);
    });
    let before = caret(cx);
    let new = "baru\n".repeat(60);
    bring(&seen, 8, &[plan(5, &format!("{new}{long}"))], cx);
    assert!((caret(cx) - before).abs() < 1., "{before} {}", caret(cx));
    // Also where the reader looks at something else.
    field(&seen, cx, |field, _, cx| {
        let y = field.line_height().expect("drawn") * -70.;
        field.set_scroll_offset(gpui_kit::Point::new(gpui_kit::px(0.), y), cx);
    });
    let before = caret(cx);
    bring(&seen, 9, &[plan(6, &long)], cx);
    assert!((caret(cx) - before).abs() < 1., "{before} {}", caret(cx));
}

#[gpui_kit::test]
async fn too_many_words_come_back_when_the_document_is_deleted(cx: &mut TestAppContext) {
    let seen = write(cx).await;
    field(&seen, cx, |field, window, cx| {
        field.insert("kata\n".repeat(limits::DOC / 5), window, cx);
    });
    let words = format!("Rencana\n{}", typed(&seen, cx)).trim().to_owned();
    click(&seen, "doc-menu", cx);
    // The last entry.
    press(&seen, cx, |window, cx| window.press("up", cx));
    press(&seen, cx, |window, cx| window.press("enter", cx));
    assert_eq!(told(&seen, cx), [words]);
    seen.heard.workspace.read_with(cx, |data, _| {
        assert!(data.doc(DocId(PLAN)).is_none());
    });
}

#[gpui_kit::test]
async fn a_comment_keeps_the_line_that_goes_while_it_is_written(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    seen.act(cx, |shell, window, cx| {
        shell.open_doc(DocId(PLAN), window, cx);
    });
    settle(&seen, cx);
    for key in ["down", "down", "down", "c"] {
        press(&seen, cx, |window, cx| window.press(key, cx));
    }
    input(&seen, "Soal tiga", cx);
    bring(&seen, 7, &[plan(4, "Satu\nDua")], cx);
    assert!(is_there(&seen, "doc-comment-about", cx));
    press(&seen, cx, |window, cx| window.press("enter", cx));
    let batch = next(&seen.heard, cx);
    let [Command::CommentDoc { passage, body, .. }] = &batch.commands[..] else {
        panic!("{batch:?}");
    };
    let passage = passage.as_ref().expect("the words");
    assert_eq!((body.as_str(), &*passage.text), ("Soal tiga", "Tiga"));
}

#[gpui_kit::test]
async fn a_row_shows_the_words_of_whoever_it_names(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let mut doc = plan(4, BODY);
    doc["now"]["title"] = json!("");
    let said = json!({
        "record": "doc_comment", "id": 41, "doc": PLAN, "home": "channel",
        "conversation": GENERAL.0, "author": 2, "at": AT, "body": "Tolong cek",
        "answers": [{ "author": 1, "at": AT + 1_000, "body": "Saya libur" }],
    });
    bring(&seen, 7, &[doc, said], cx);
    seen.heard.workspace.read_with(cx, |data, _| {
        let doc = data.doc(DocId(PLAN)).expect("it");
        let comment = doc.comments().next().expect("one");
        let sample = inupm_domain::mock::workspace();
        let sample = sample.inbox_rows(|_| true).swap_remove(0);
        let words = |at, from| {
            let mut row = sample.clone();
            row.lead.reason = InboxReason::Mention;
            row.lead.source = InboxSource::DocComment(doc.id, comment.id);
            (row.lead.at, row.lead.from) = (at, from);
            RowWords::of(&row, data)
        };
        let first = words(comment.at, comment.author);
        assert_eq!(first.preview, "Tolong cek");
        assert!(
            first.event.contains(&*text("doc.untitled")),
            "{}",
            first.event
        );
        let answer = &comment.answers[0];
        assert_eq!(words(answer.at, answer.author).preview, "Saya libur");
    });
}

#[gpui_kit::test]
async fn a_letter_that_is_composed_is_left_alone(cx: &mut TestAppContext) {
    let seen = write(cx).await;
    let end = BODY.len();
    field(&seen, cx, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, "に", None, window, cx);
    });
    bring(&seen, 7, &[plan(4, "Nol\nSatu\nDua\nTiga")], cx);
    rest(cx);
    assert_eq!(typed(&seen, cx), format!("{BODY}に"), "nothing moves");
    let marked = field(&seen, cx, |field, _, _| field.is_composing());
    assert!(marked);
    assert!(!is_waiting(&seen, cx));
    field(&seen, cx, |field, window, cx| {
        field.replace_text_in_range(None, "二", window, cx);
    });
    rest(cx);
    assert_eq!(typed(&seen, cx), "Nol\nSatu\nDua\nTiga二");
    let caret = field(&seen, cx, |field, _, _| field.selected_range().start);
    assert_eq!(caret, end + "Nol\n".len() + "二".len());
    let batch = next(&seen.heard, cx);
    assert_eq!(written(&batch).1.body, "Nol\nSatu\nDua\nTiga二");
}

#[gpui_kit::test]
async fn two_windows_with_one_document_do_not_undo_each_other(cx: &mut TestAppContext) {
    let seen = write(cx).await;
    seen.act(cx, |shell, window, cx| {
        shell.open_apart(Subject::Doc(DocId(PLAN)), window, cx);
    });
    let windows = cx.update(|cx| cx.windows());
    let other = windows.into_iter().find(|it| *it != seen.main);
    let other = other.expect("another window");
    input(&seen, " di sini", cx);
    cx.update_window(other, |_, window, cx| {
        window.render_frame(cx);
        window.click("edit-doc", cx);
    })
    .expect("the window stays open");
    cx.run_until_parked();
    cx.update_window(other, |_, window, cx| {
        window.render_frame(cx);
        let Some(AnyInputState::Textarea(field)) = window.focused_input(cx) else {
            panic!("the caret is in the text");
        };
        field.update(cx, |field, cx| field.set_selected_range(4..4, cx));
        window.input(" di sana", cx);
    })
    .expect("the window stays open");
    rest(cx);
    rest(cx);
    let both = "Satu di sana\nDua\nTiga di sini";
    seen.heard.workspace.read_with(cx, |data, _| {
        assert_eq!(&**data.doc(DocId(PLAN)).expect("it").body(), both);
    });
    assert_eq!(typed(&seen, cx), both);
}

#[gpui_kit::test]
async fn words_for_a_document_that_went_away_come_back(cx: &mut TestAppContext) {
    let seen = write(cx).await;
    input(&seen, " dan empat", cx);
    let gone = json!({ "frame": "delivery", "from": 7, "to": 8,
        "removed": [{ "record": "doc", "id": PLAN }] });
    let gone = News::Frame(LINE, from_value(gone).expect("a frame"));
    seen.heard.hear(gone, cx);
    Seen::draw(cx);
    assert!(shows(&seen, "doc-gone", cx));
    let words = format!("Rencana\n{BODY} dan empat");
    assert_eq!(told(&seen, cx), [words.as_str()]);
    seen.heard.remote.read_with(cx, |remote, _| {
        let kept = remote.replica.as_ref().expect("a copy").unsent();
        assert_eq!(kept[0].text, words, "also after a restart");
    });
    click(&seen, "copy-refused", cx);
    let copied = cx.read_from_clipboard();
    assert_eq!(copied, Some(ClipboardItem::new_string(words)));
    assert_eq!(told(&seen, cx).len(), 0);
    assert!(!is_waiting(&seen, cx));
}

#[gpui_kit::test]
async fn refused_words_come_back_and_too_many_stay_in_the_field(cx: &mut TestAppContext) {
    let seen = write(cx).await;
    input(&seen, " dan empat", cx);
    rest(cx);
    refuse(&seen.heard, RefusalReason::Full, cx);
    assert_eq!(told(&seen, cx), [format!("Rencana\n{BODY} dan empat")]);
    let titles = seen.shell.read_with(cx, Shell::untaken_titles);
    assert!(
        titles[0].contains(&*text("server.why_doc_room")),
        "{titles:?}"
    );
    assert_eq!(typed(&seen, cx), BODY);

    field(&seen, cx, |field, window, cx| {
        field.insert("kata\n".repeat(limits::DOC / 5), window, cx);
    });
    rest(cx);
    press(&seen, cx, |window, cx| window.press("escape", cx));
    assert!(
        page(&seen, cx, DocView::is_editing),
        "it can be made shorter"
    );
    assert!(!is_waiting(&seen, cx));
    let most = limits::DOC.to_string();
    assert!(state(&seen, cx).contains(&most));
}

#[gpui_kit::test]
async fn what_was_written_without_a_connection_is_not_called_saved(cx: &mut TestAppContext) {
    let seen = write(cx).await;
    let line = News::Closed(LINE, Failure::Unreachable);
    seen.heard.hear(line, cx);
    input(&seen, " dan empat", cx);
    rest(cx);
    assert!(is_waiting(&seen, cx));
    let waits = text("chat.waits_for_connection");
    assert!(state(&seen, cx).contains(&*waits), "{}", state(&seen, cx));
    click(&seen, "finish-doc", cx);
    assert!(state(&seen, cx).contains(&*waits));
}

#[gpui_kit::test]
async fn older_versions_come_when_somebody_looks(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let asked = |cx: &mut TestAppContext| {
        seen.heard.remote.update(cx, |remote, _| {
            let replica = remote.replica.as_mut().expect("a copy");
            let all = std::iter::from_fn(|| replica.next_load());
            all.filter(|it| matches!(it.1, Load::DocVersions { .. }))
                .collect::<Vec<_>>()
        })
    };
    let give = |request: u32, versions: &[Value], has_older: bool, cx: &mut TestAppContext| {
        let page = json!({ "frame": "page", "request": request, "at": 7,
            "versions": versions, "has_older": has_older });
        let page = News::Frame(LINE, from_value(page).expect("a page"));
        seen.heard.hear(page, cx);
        Seen::draw(cx);
    };
    seen.act(cx, |shell, window, cx| {
        shell.open_doc(DocId(PLAN), window, cx);
    });
    settle(&seen, cx);
    click(&seen, "doc-history", cx);
    assert_eq!(page(&seen, cx, DocView::side), Some(Side::History));
    assert!(shows(&seen, "rest-to-come", cx));
    let first = asked(cx);
    let [(request, Load::DocVersions { before: None, .. })] = &first[..] else {
        panic!("{first:?}");
    };
    let two = [version(3, BODY, 2), version(2, "Satu\nDua", 2)];
    give(*request, &two, true, cx);
    assert!(!shows(&seen, "rest-to-come", cx));
    assert!(is_there(&seen, ("doc-version", 2_u64), cx));
    click(&seen, "more-versions", cx);
    let more = asked(cx);
    let [
        (
            request,
            Load::DocVersions {
                before: Some(2), ..
            },
        ),
    ] = &more[..]
    else {
        panic!("{more:?}");
    };
    give(*request, &[version(1, "Satu", 1)], false, cx);
    assert!(!shows(&seen, "more-versions", cx));

    press(&seen, cx, |window, cx| {
        window.click(("doc-version", 1_u64), cx);
    });
    click(&seen, "restore-version", cx);
    let batch = next(&seen.heard, cx);
    let [Command::WriteDoc { to, restores, .. }] = &batch.commands[..] else {
        panic!("{batch:?}");
    };
    assert_eq!((&*to.body, *restores), ("Satu", Some(1)));
    click(&seen, "undo-restore-doc", cx);
    seen.heard.workspace.read_with(cx, |data, _| {
        let doc = data.doc(DocId(PLAN)).expect("it");
        assert_eq!(&**doc.body(), BODY);
        assert_ne!(doc.now().id, DocVersionId(3), "it is one more version");
    });
}

#[gpui_kit::test]
async fn a_card_says_no_more_than_the_reader_may_know(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let here = json!({ "doc": PLAN, "home": "channel", "conversation": GENERAL.0,
        "was": "Rencana" });
    let gone = json!({ "doc": 41, "home": "channel", "conversation": GENERAL.0,
        "was": "Catatan lama" });
    let cards = [
        card(CARD, &here),
        card(CARD + 1, &gone),
        card(CARD + 2, &Value::Null),
    ];
    bring(&seen, 7, &cards, cx);
    assert!(is_there(&seen, ("doc-slip", PLAN), cx));
    for id in [CARD + 1, CARD + 2] {
        assert!(is_there(&seen, ("doc-gone", id), cx));
    }
    assert!(!is_there(&seen, ("doc-slip", 41_u64), cx));
    seen.heard.workspace.read_with(cx, |data, _| {
        let words = |id| {
            let path = MessagePath::in_chat(ConversationId(GENERAL.0), MessageId(id));
            message_words(data.message_at(path).expect("a card")).into_owned()
        };
        assert_eq!(words(CARD), "Rencana");
        assert_eq!(words(CARD + 1), "Catatan lama");
        assert_eq!(words(CARD + 2), *text("doc.unseen"));
        let path = MessagePath::in_chat(GENERAL, MessageId(CARD + 2));
        assert!(data.quote_of(path).is_none(), "there is nothing to pass on");
    });
}
