//! Pinning, saving, and forwarding messages in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Point, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size,
    test::{TestQueryExt, TestWindowExt},
};
use inupm::Shell;
use inupm_domain::{ConversationId, MemberId, MessageId, MessagePath, Workspace, mock};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
/// An open channel the current member has not joined.
const SPORT: ConversationId = ConversationId(6);
const RANI: MemberId = MemberId(2);

/// Entries of the menu of a message, counted from the top.
const PIN: usize = 5;
const SAVE: usize = 6;
const FORWARD: usize = 7;

struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| mock::workspace());
        let shared = workspace.clone();
        let (window, shell) = cx
            .update(|cx| {
                let bounds = Bounds::new(Point::default(), size(px(1440.), px(900.)));
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..WindowOptions::default()
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| Shell::new(shared, window, cx))
                })
            })
            .await
            .expect("open the test window");
        Self {
            window,
            shell,
            workspace,
            cx,
        }
    }

    fn step<R>(&mut self, action: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let result = self
            .cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                action(window, cx)
            })
            .expect("the window stays open");
        self.cx.run_until_parked();
        result
    }

    fn press(&mut self, key: &str) {
        self.step(|window, cx| window.press(key, cx));
    }

    fn input(&mut self, words: &str) {
        self.step(|window, cx| window.input(words, cx));
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.step(|window, cx| window.click(id, cx));
    }

    /// Lets entering elements reach their place.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.step(Window::simulate_next_frame);
            self.cx
                .executor()
                .advance_clock(std::time::Duration::from_millis(250));
            self.cx.run_until_parked();
        }
    }

    fn is_shown(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| window.try_find(id).is_some())
    }

    fn here(&mut self) -> ConversationId {
        self.shell
            .read_with(self.cx, |shell, cx| shell.chat().read(cx).conversation())
    }

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn visit(&mut self, id: ConversationId) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_conversation(id, window, cx));
        });
    }

    /// Types a message and sends it, which works only if the keyboard is in
    /// the composer.
    fn send(&mut self, words: &str) {
        self.input(words);
        self.press("enter");
    }

    /// Picks an entry of the menu of a message.
    fn choose(&mut self, id: MessageId, entry: usize) {
        self.click(("more", id.0));
        self.settle();
        // The menu may open under the pointer, which would pick an entry.
        self.step(|window, cx| window.hover("find-in-chat", cx));
        for _ in 0..entry {
            self.press("down");
        }
        self.press("enter");
        self.settle();
    }

    /// Sends a message in the conversation on screen.
    fn write(&mut self, words: &str) -> MessagePath {
        self.send(words);
        self.settle();
        let chat = self.here();
        self.last(chat)
    }

    fn last(&mut self, chat: ConversationId) -> MessagePath {
        self.data(|data| {
            let messages = &data.conversation(chat).expect("it exists").messages;
            MessagePath::in_chat(chat, messages.last().expect("a message").id)
        })
    }

    fn text(&mut self, path: MessagePath) -> String {
        self.data(|data| {
            let message = data.message_at(path).expect("it is there");
            message.text().into_owned()
        })
    }

    fn pinned(&mut self, chat: ConversationId) -> Vec<MessagePath> {
        self.data(|data| data.pins(chat).map(|(pin, _)| pin.path).collect())
    }

    fn saved(&mut self) -> Vec<MessagePath> {
        self.data(|data| data.saved().map(|(saved, _)| saved.path).collect())
    }

    fn has_panel(&mut self) -> bool {
        self.shell
            .read_with(self.cx, |shell, _| shell.is_panel_open())
    }
}

#[gpui_kit::test]
async fn a_pin_shows_in_the_details_and_returns_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.settle();
    assert!(!app.is_shown("chat-pins"));
    let path = app.write("Alamat gudang baru");
    app.choose(path.id, PIN);
    assert_eq!(app.pinned(DESIGN), [path]);

    app.click("chat-pins");
    app.settle();
    assert!(app.is_shown(("pinned", path.id.0)));
    app.click(("unpin", path.id.0));
    app.settle();
    assert_eq!(app.pinned(DESIGN), []);
    assert!(!app.is_shown(("pinned", path.id.0)));
    app.click("undo-unpin");
    app.settle();
    assert_eq!(app.pinned(DESIGN), [path]);
}

#[gpui_kit::test]
async fn a_pinned_reply_leads_to_its_thread(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let path = app.data(|data| {
        let mut messages = data
            .conversation(LAUNCH)
            .expect("it exists")
            .messages
            .iter();
        let parent = messages
            .find(|message| message.replies.len() > 1)
            .expect("a thread");
        MessagePath {
            chat: LAUNCH,
            parent: Some(parent.id),
            id: parent.replies[1].id,
        }
    });
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            assert!(workspace.pin(path));
            cx.notify();
        });
    });
    app.visit(LAUNCH);
    app.settle();
    app.click("chat-pins");
    app.settle();
    app.click(("pinned", path.id.0));
    app.settle();
    let shown = app.shell.read_with(app.cx, Shell::shown_thread);
    assert_eq!(shown, path.parent.map(|parent| (LAUNCH, parent)));
}

#[gpui_kit::test]
async fn a_direct_chat_lists_its_pins_too(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let chat = app.data(|data| data.direct_with(RANI).expect("a chat"));
    app.visit(chat);
    app.settle();
    let path = app.write("Nomor telepon vendor");
    app.choose(path.id, PIN);
    app.click("chat-pins");
    app.settle();
    assert!(app.is_shown(("pinned", path.id.0)));
}

#[gpui_kit::test]
async fn a_saved_message_is_found_again_and_removed(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let before = app.saved();
    app.visit(DESIGN);
    app.settle();
    let path = app.write("Baca nanti");
    app.choose(path.id, SAVE);
    let mut all = vec![path];
    all.extend(&before);
    assert_eq!(app.saved(), all);

    app.visit(LAUNCH);
    app.click("saved");
    app.settle();
    app.press("down");
    app.press("e");
    app.settle();
    assert_eq!(app.saved(), before);
    app.press(cmd!("z"));
    app.settle();
    assert_eq!(app.saved(), all);
    assert!(!app.is_shown("undo-remove"));

    app.press("enter");
    app.settle();
    assert_eq!(app.here(), DESIGN);
    assert!(app.is_shown(("message", path.id.0)));
}

#[gpui_kit::test]
async fn removing_the_last_saved_message_leaves_a_hint_and_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let [path] = app.saved()[..] else {
        panic!("one saved message in the sample data");
    };
    app.click("saved");
    app.settle();
    app.press("down");
    app.press("e");
    app.settle();
    assert!(!app.is_shown(("saved-item", path.id.0)));
    app.click("undo-remove");
    app.settle();
    assert!(app.is_shown(("saved-item", path.id.0)));
}

#[gpui_kit::test]
async fn a_message_is_forwarded_with_a_note(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.settle();
    let source = app.write("Truk datang jam 8");
    app.choose(source.id, FORWARD);
    app.input("desain");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("chosen-destination"));
    app.input("Untuk besok");
    app.press("enter");
    app.settle();

    let sent = app.last(DESIGN);
    assert_eq!(app.text(sent), "Untuk besok\nTruk datang jam 8");
    // The reader stays where they were, with the keyboard in the composer.
    assert_eq!(app.here(), LAUNCH);
    let next = app.write("Sudah saya teruskan");
    assert_eq!(app.text(next), "Sudah saya teruskan");

    app.visit(DESIGN);
    app.settle();
    app.click(format!("quote-{}", sent.id.0));
    app.settle();
    assert_eq!(app.here(), LAUNCH);
}

#[gpui_kit::test]
async fn forwarding_waits_for_a_destination_and_can_be_undone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.settle();
    let source = app.write("Stok sudah cocok");
    let before = app.last(DESIGN);
    app.choose(source.id, FORWARD);
    app.click("confirm-form");
    app.settle();
    assert!(app.is_shown("confirm-form"));
    app.click(("forward-to", DESIGN.0));
    app.settle();
    app.click("change-destination");
    app.settle();
    assert!(!app.is_shown("chosen-destination"));
    app.click(("forward-to", DESIGN.0));
    app.settle();
    app.click("confirm-form");
    app.settle();
    assert!(!app.is_shown("confirm-form"));
    let sent = app.last(DESIGN);
    assert_ne!(sent, before);
    assert_eq!(app.text(sent), "Stok sudah cocok");
    app.click("undo-forward");
    app.settle();
    assert_eq!(app.last(DESIGN), before);
}

#[gpui_kit::test]
async fn letters_act_on_the_focused_message(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.settle();
    let path = app.write("Lewat keyboard");
    // Back from the composer to the last control of the message.
    for _ in 0..12 {
        if app.is_shown("confirm-form") {
            break;
        }
        app.press("shift-tab");
        app.press("f");
        app.settle();
    }
    assert!(app.is_shown("confirm-form"));
    app.press("escape");
    app.settle();
    app.press("p");
    app.press("s");
    app.settle();
    assert_eq!(app.pinned(DESIGN), [path]);
    assert!(app.saved().contains(&path));
}

#[gpui_kit::test]
async fn a_visitor_can_save_and_forward_but_not_pin(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(SPORT);
    app.settle();
    let path = app.last(SPORT);
    // Without pinning, saving comes right after the reply.
    let label = inupm_ui::text("keep.pin");
    app.click(("more", path.id.0));
    app.settle();
    assert!(app.step(|window, _| window.try_find_by_label(&label).is_none()));
    let save = inupm_ui::text("keep.save");
    assert!(app.step(|window, _| window.try_find_by_label(&save).is_some()));
    app.press("escape");
    app.settle();
    assert!(!app.has_panel());
}

#[gpui_kit::test]
async fn unpinning_with_the_keyboard_or_menu_offers_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.settle();
    let path = app.write("Catat ini");
    app.choose(path.id, PIN);
    let before = app.pinned(LAUNCH);
    app.choose(path.id, PIN);
    assert!(!app.pinned(LAUNCH).contains(&path));
    app.click("undo-unpin");
    app.settle();
    assert_eq!(app.pinned(LAUNCH), before);
}

#[gpui_kit::test]
async fn many_pins_wait_behind_a_button(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.settle();
    let paths: Vec<_> = ["satu", "dua", "tiga", "empat"]
        .into_iter()
        .map(|words| app.write(words))
        .collect();
    let workspace = app.workspace.clone();
    let pins = paths.clone();
    app.step(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            for path in pins {
                assert!(workspace.pin(path));
            }
            cx.notify();
        });
    });
    app.settle();
    app.click("chat-pins");
    app.settle();
    assert!(!app.is_shown(("pinned", paths[0].id.0)));
    app.click("all-pins");
    app.settle();
    assert!(app.is_shown(("pinned", paths[0].id.0)));
    assert!(!app.is_shown("all-pins"));
}

/// Forwards a message to the design channel and goes there.
fn forward_to_design(app: &mut TestApp, note: &str) -> MessagePath {
    app.visit(LAUNCH);
    app.settle();
    let source = app.write("Stok sudah cocok");
    app.choose(source.id, FORWARD);
    app.input("desain");
    app.press("enter");
    app.settle();
    if !note.is_empty() {
        app.input(note);
    }
    app.press("enter");
    app.settle();
    app.visit(DESIGN);
    app.settle();
    app.last(DESIGN)
}

#[gpui_kit::test]
async fn the_note_of_a_forwarded_message_can_be_taken_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let sent = forward_to_design(&mut app, "Salah");
    assert_eq!(app.text(sent), "Salah\nStok sudah cocok");
    app.press("up");
    app.settle();
    app.press(cmd!("a"));
    app.press("backspace");
    app.press("enter");
    app.settle();
    assert!(!app.is_shown("message-editor"));
    assert_eq!(app.text(sent), "Stok sudah cocok");
}

#[gpui_kit::test]
async fn enter_closes_an_untouched_change_without_words(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let sent = forward_to_design(&mut app, "");
    app.press("up");
    app.settle();
    assert!(app.is_shown("message-editor"));
    app.press("enter");
    app.settle();
    let next = app.write("Pesan baru");
    assert_ne!(next, sent);
    assert_eq!(app.text(next), "Pesan baru");
    assert_eq!(app.text(sent), "Stok sudah cocok");
}
