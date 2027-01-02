//! Faults that a review of chats, threads, documents, and calls found, in the
//! real interface.

#[path = "common/mod.rs"]
mod common;

use std::{fs, time::Duration};

use common::TestApp;
use gpui_kit::{AppContext, TestAppContext, Window, WindowOptions, test::TestWindowExt};
use inupm::Shell;
use inupm_docs::DocView;
use inupm_domain::{
    ConversationId, Destination, DocHome, DocId, DraftPlace, MessageId, MessagePath, TaskId,
};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const OPERATIONS: ConversationId = ConversationId(2);
const DESIGN: ConversationId = ConversationId(3);

impl TestApp<'_> {
    fn doc<R>(&mut self, read: impl FnOnce(&DocView) -> R) -> R {
        self.shell.read_with(self.cx, |shell, cx| {
            read(shell.doc().expect("a document is open").read(cx))
        })
    }

    fn body(&mut self, id: DocId) -> String {
        self.data(|data| data.doc(id).expect("it exists").body().to_string())
    }

    fn draft(&mut self, place: DraftPlace) -> Option<String> {
        self.data(|data| data.draft(place).map(|draft| draft.text.to_string()))
    }

    fn typed(&mut self) -> String {
        self.shell.read_with(self.cx, |shell, cx| {
            let composer = shell.chat().read(cx).composer().read(cx);
            composer.draft(cx).to_string()
        })
    }

    fn thread(&mut self) -> (ConversationId, MessageId) {
        self.chat(LAUNCH, |chat| {
            let mut messages = chat.messages.iter();
            let parent = messages.find(|it| it.is_said() && !it.replies.is_empty());
            (LAUNCH, parent.expect("a thread").id)
        })
    }
}

#[gpui_kit::test]
async fn a_pause_after_a_space_keeps_the_title(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.press(cmd!("3"));
    app.settle();
    app.press(cmd!("enter"));
    app.settle();
    let id = app.doc(DocView::id);
    app.input("Rencana ");
    app.settle();
    app.input("rilis");
    app.settle();
    let title = app.data(|data| data.doc(id).expect("it").title().to_string());
    assert_eq!(title, "Rencana rilis");
}

#[gpui_kit::test]
async fn words_stay_when_a_document_closes_for_writing(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.press(cmd!("3"));
    app.settle();
    app.press(cmd!("enter"));
    app.settle();
    let id = app.doc(DocView::id);
    app.input("Catatan");
    app.press("enter");
    app.input("Satu");
    app.settle();
    app.workspace.update(app.cx, |data, cx| {
        data.set_archived(LAUNCH, true).expect("archived");
        cx.notify();
    });
    app.settle();
    assert_eq!(app.body(id), "Satu");
    assert!(!app.doc(DocView::is_editing), "nobody can write there");
}

#[gpui_kit::test]
async fn files_go_where_they_were_chosen(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let path = std::env::temp_dir().join(format!("inupm-review-{}.txt", std::process::id()));
    fs::write(&path, "denah").expect("write a file");
    app.visit(OPERATIONS);
    let (shell, dropped) = (app.shell.clone(), path.clone());
    let window = app.window;
    app.cx
        .update_window(window, |_, window, cx| {
            let composer = shell.read(cx).chat().read(cx).composer().clone();
            composer.update(cx, |it, cx| it.attach_paths(vec![dropped], window, cx));
            shell.update(cx, |shell, cx| shell.open_conversation(DESIGN, window, cx));
        })
        .expect("the window");
    app.cx.run_until_parked();
    app.settle();
    // An error means it is gone already.
    _ = fs::remove_file(&path);
    let count = |app: &mut TestApp, chat| {
        app.data(|data| {
            let draft = data.draft(DraftPlace::Chat(chat));
            draft.map_or(0, |draft| draft.files.len())
        })
    };
    assert_eq!(count(&mut app, DESIGN), 0);
    assert_eq!(count(&mut app, OPERATIONS), 1);
}

#[gpui_kit::test]
async fn undo_never_brings_the_words_of_another_place(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(OPERATIONS);
    app.input("rahasia operasional");
    app.visit(DESIGN);
    app.press(cmd!("z"));
    app.press(cmd!("z"));
    app.press(cmd!("z"));
    assert!(!app.typed().contains("rahasia"), "{}", app.typed());
    assert_eq!(
        app.draft(DraftPlace::Chat(OPERATIONS)).as_deref(),
        Some("rahasia operasional")
    );
}

#[gpui_kit::test]
async fn a_second_window_sends_the_newest_words(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    let workspace = app.workspace.clone();
    let (other, _) = app
        .cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| {
                    let mut shell = Shell::new(workspace, window, cx);
                    shell.open_conversation(DESIGN, window, cx);
                    shell
                })
            })
        })
        .await
        .expect("open another window");
    app.cx.run_until_parked();
    app.input("Halo");
    app.input(" semua orang");
    app.cx
        .update_window(other, |_, window, cx| {
            window.render_frame(cx);
            window.click("send", cx);
        })
        .expect("the window");
    app.cx.run_until_parked();
    assert_eq!(app.last_message(DESIGN), "Halo semua orang");
}

#[gpui_kit::test]
async fn a_reply_for_later_does_not_decide_about_the_next(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    let (chat, parent) = app.thread();
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_thread(chat, parent, true, window, cx);
        });
    });
    app.settle();
    app.click("also-in-chat");
    app.input("Menyusul besok");
    app.step(|window, cx| {
        let mut panel = window.within("thread");
        panel.click("send-later", cx);
    });
    app.settle();
    app.pick(1);
    assert!(app.data(|data| {
        let mut waiting = data.all_scheduled().into_iter();
        waiting.any(|it| it.place.is_also_in_chat && &*it.text == "Menyusul besok")
    }));
    let replies = app.data(|data| data.message(chat, parent).expect("it").replies.len());
    let count = app.chat(LAUNCH, |chat| chat.messages.len());
    app.send("Untuk utas saja");
    let now = app.data(|data| data.message(chat, parent).expect("it").replies.len());
    assert_eq!(now, replies + 1);
    assert_eq!(app.chat(LAUNCH, |chat| chat.messages.len()), count);
}

#[gpui_kit::test]
async fn a_comment_stays_with_its_line_while_the_text_moves(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.press(cmd!("3"));
    app.settle();
    app.press("enter");
    app.settle();
    let id = app.doc(DocView::id);
    for _ in 0..3 {
        app.press("down");
    }
    let at = app.doc(DocView::selected).expect("a line");
    let before = app.body(id);
    let line = inupm_domain::page::parts(&before)[at].text.clone();
    app.press("c");
    app.settle();
    app.input("Sampai kapan?");
    // Someone writes a line above in another window.
    app.workspace.update(app.cx, |data, cx| {
        let title = data.doc(id).expect("it").title().to_string();
        data.write_doc(id, &title, &format!("Baris baru\n\n{before}"));
        cx.notify();
    });
    app.settle();
    app.press("enter");
    app.settle();
    let about = app.data(|data| {
        let doc = data.doc(id).expect("it");
        let last = doc.comments().max_by_key(|it| it.id).expect("a comment");
        last.passage.as_ref().map(|it| it.text.to_string())
    });
    assert_eq!(about, Some(line));
}

#[gpui_kit::test]
async fn emoji_and_marks_around_the_caret_are_safe(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    for words in [
        "👩‍👩‍👧‍👦",
        "e\u{301}",
        " 🇮🇩",
        "*tebal 👍🏽*",
        "_",
        "👍🏽",
        "_ @",
        "🙂",
        " :sen",
        "é",
    ] {
        app.input(words);
        for key in [
            "left",
            "left",
            "right",
            "backspace",
            cmd!("b"),
            cmd!("i"),
            "end",
        ] {
            app.press(key);
        }
    }
    app.press(cmd!("a"));
    for key in [
        cmd!("shift-8"),
        cmd!("shift-7"),
        cmd!("b"),
        cmd!("e"),
        cmd!("shift-x"),
    ] {
        app.press(key);
    }
    app.step(Window::render_frame);
    app.cx.executor().advance_clock(Duration::from_secs(1));
    app.press("end");
    app.press("enter");
    app.settle();
}

#[gpui_kit::test]
async fn a_card_on_the_threads_page_shows_what_a_message_brings(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let to = Destination::Conversation(DESIGN);
    let (doc, task, quoted) = app.workspace.update(app.cx, |data, cx| {
        let home = DocHome::Channel(DESIGN);
        let doc = data.create_doc(home, "Panduan", "Isi").expect("a document");
        let about_task = data.share_task(TaskId(214), to, "").expect("shared");
        let mut first = data.conversation(OPERATIONS).expect("it").messages.iter();
        let first = first.rfind(|it| it.is_posted()).expect("a message").id;
        let quote = data.quote_of(MessagePath::in_chat(OPERATIONS, first));
        let quoted = data.forward(quote.expect("a quote"), to, "").expect("sent");
        let about_doc = data.share_doc(doc, to, "").expect("shared");
        for path in [about_task, quoted, about_doc] {
            data.reply(DESIGN, path.id, "Terima kasih");
        }
        cx.notify();
        (doc, about_task, quoted)
    });
    let shell = app.shell.clone();
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.open_threads(window, cx)));
    app.settle();
    assert!(app.is_shown(("doc-slip", doc.0)));
    let has_task = app.step(|window, _| {
        let card = window.within(("thread", task.id.0));
        card.try_find(("task-slip", 214_u64)).is_some()
    });
    assert!(has_task);
    assert!(app.is_shown(gpui_kit::SharedString::from(format!(
        "quote-{}",
        quoted.id.0
    ))));
    app.click(("doc-slip", doc.0));
    assert_eq!(app.doc(DocView::id), doc);
}

#[gpui_kit::test]
async fn a_change_to_a_message_that_was_sent_meanwhile_is_not_lost(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    let id = app.workspace.update(app.cx, |data, cx| {
        let at = data.now().plus_minutes(5);
        data.set_draft(DraftPlace::Chat(DESIGN), "Rapat jam tiga");
        cx.notify();
        let place = inupm_domain::SendPlace::chat(DESIGN);
        data.schedule_draft(place, at).expect("it waits")
    });
    app.click("drafts");
    app.settle();
    app.click(("waiting", id.0));
    app.input(" sore");
    app.workspace.update(app.cx, |data, cx| {
        data.send_scheduled(id).expect("sent");
        cx.notify();
    });
    app.press("enter");
    app.settle();
    assert_eq!(app.last_message(DESIGN), "Rapat jam tiga");
    let draft = app.draft(DraftPlace::Chat(DESIGN));
    assert_eq!(draft.as_deref(), Some("Rapat jam tiga sore"));
}

#[gpui_kit::test]
async fn words_beside_a_conversation_stay_out_of_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.input("Untuk peluncuran");
    app.open_menu(("conversation", DESIGN.0));
    app.pick(5);
    app.input("Untuk desain 👩‍👩‍👧‍👦");
    let main = app.draft(DraftPlace::Chat(LAUNCH));
    assert_eq!(main.as_deref(), Some("Untuk peluncuran"));
    let beside = app.draft(DraftPlace::Chat(DESIGN));
    assert_eq!(beside.as_deref(), Some("Untuk desain 👩‍👩‍👧‍👦"));
    app.press("enter");
    app.settle();
    assert_eq!(app.last_message(DESIGN), "Untuk desain 👩‍👩‍👧‍👦");
    assert_eq!(app.draft(DraftPlace::Chat(DESIGN)), None);
    let main = app.draft(DraftPlace::Chat(LAUNCH));
    assert_eq!(main.as_deref(), Some("Untuk peluncuran"));
}
