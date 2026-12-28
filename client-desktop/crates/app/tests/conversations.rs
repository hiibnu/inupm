//! Finding, starting, and leaving conversations in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Point, ScrollDelta,
    TestAppContext, Window, WindowBounds, WindowOptions, point, px, size, test::TestWindowExt,
};
use inupm::{Choice, Shell};
use inupm_channels::{ChannelsView, Shown};
use inupm_domain::{
    Conversation, ConversationId, ConversationKind, Hit, MemberId, MessageFilter, MessageId,
    Workspace, mock,
};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
/// Private, and the current member is in it.
const FINANCE: ConversationId = ConversationId(4);
/// Open channels the current member has not joined.
const SPORT: ConversationId = ConversationId(6);
const HELP: ConversationId = ConversationId(7);
const FINISHED: ConversationId = ConversationId(9);
/// Private, and the current member must not know about it.
const BOARD: ConversationId = ConversationId(10);
const GROUP: ConversationId = ConversationId(120);
const RANI: MemberId = MemberId(2);
/// Have no chat with the current member yet.
const LESTARI: MemberId = MemberId(9);
const TIO: MemberId = MemberId(13);

struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        Self::open_at(1440., cx).await
    }

    async fn open_at(width: f32, cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| mock::workspace());
        let shared = workspace.clone();
        let (window, shell) = cx
            .update(|cx| {
                let bounds = Bounds::new(Point::default(), size(px(width), px(900.)));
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

    fn has_row(&mut self, id: ConversationId) -> bool {
        self.is_shown(("conversation", id.0))
    }

    fn here(&mut self) -> ConversationId {
        self.shell
            .read_with(self.cx, |shell, cx| shell.chat().read(cx).conversation())
    }

    fn shown_details(&mut self) -> Option<ConversationId> {
        self.shell
            .read_with(self.cx, |shell, _| shell.shown_details())
    }

    fn chat<R>(&mut self, id: ConversationId, read: impl FnOnce(&Conversation) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| {
            read(data.conversation(id).expect("the conversation exists"))
        })
    }

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn channels<R>(&mut self, read: impl FnOnce(&ChannelsView) -> R) -> R {
        self.shell.read_with(self.cx, |shell, cx| {
            read(shell.channels().expect("the page was opened").read(cx))
        })
    }

    fn choices(&mut self, words: &str) -> Vec<Choice> {
        self.press(cmd!("k"));
        self.input(words);
        let choices = self.shell.read_with(self.cx, |shell, cx| {
            let switcher = shell.switcher().expect("the switcher is open");
            switcher.read(cx).choices().collect()
        });
        self.press(cmd!("k"));
        self.settle();
        choices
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

    fn type_keys(&mut self, words: &str) {
        for letter in words.chars() {
            match letter {
                ' ' => self.press("space"),
                _ => self.press(&letter.to_string()),
            }
        }
    }

    fn last_message(&mut self, id: ConversationId) -> Option<String> {
        self.chat(id, |chat| {
            chat.messages.last().map(|message| message.body.to_string())
        })
    }
}

#[gpui_kit::test]
async fn a_new_channel_opens_ready_to_write(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("channels-menu");
    app.settle();
    app.press("down");
    app.press("enter");
    app.settle();
    // Without a name nothing happens, and the keyboard stays in the field.
    app.press("enter");
    assert!(app.is_shown("confirm-form"));
    app.input("Sif Malam");
    app.press("enter");
    app.settle();
    assert!(!app.is_shown("confirm-form"));

    let id = app.here();
    assert_eq!(app.chat(id, Conversation::title), "#sif-malam");
    assert!(app.has_row(id));
    app.send("Halo semua");
    assert_eq!(app.last_message(id).as_deref(), Some("Halo semua"));
}

#[gpui_kit::test]
async fn a_name_in_use_keeps_the_form_open(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let count = app.data(|data| data.conversations().len());
    app.press(cmd!("shift-l"));
    app.click("create-channel");
    app.input("Peluncuran Q1");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("confirm-form"));
    assert_eq!(app.data(|data| data.conversations().len()), count);
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("confirm-form"));
    // The keyboard is back in the field of the page.
    app.input("olahraga");
    assert_eq!(app.channels(|page| page.rows().to_vec()), [SPORT]);
}

#[gpui_kit::test]
async fn people_are_chosen_without_the_mouse(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("n"));
    app.settle();
    app.input("lestari");
    app.press("enter");
    app.input("rani");
    app.press("enter");
    // Backspace takes back the last one, and Enter without a name starts.
    app.press("backspace");
    app.press("enter");
    app.settle();

    let id = app.here();
    assert_eq!(
        app.chat(id, |chat| chat.kind),
        ConversationKind::Direct(LESTARI)
    );
    app.send("Halo");
    assert_eq!(app.last_message(id).as_deref(), Some("Halo"));

    app.press(cmd!("n"));
    app.settle();
    // The arrows mark the first row, and Enter picks it.
    app.press("down");
    app.press("down");
    app.press("enter");
    app.press("down");
    app.press("enter");
    app.press("enter");
    app.settle();
    let id = app.here();
    assert_eq!(app.chat(id, |chat| chat.kind), ConversationKind::Group);
    assert_eq!(app.chat(id, |chat| chat.members.len()), 3);
}

#[gpui_kit::test]
async fn a_chat_needs_someone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("n"));
    app.settle();
    app.click("confirm-form");
    assert!(app.is_shown("confirm-form"));
    // The keyboard returned to the field.
    app.input("lestari");
    app.press("enter");
    app.press("enter");
    app.settle();
    assert!(!app.is_shown("confirm-form"));
}

#[gpui_kit::test]
async fn an_empty_chat_is_listed_only_while_it_matters(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("k"));
    app.input("lestari");
    app.press("enter");
    app.settle();
    let id = app.here();
    assert!(app.has_row(id));
    app.visit(LAUNCH);
    assert!(!app.has_row(id));

    app.visit(id);
    app.input("Belum selesai");
    app.visit(LAUNCH);
    assert!(app.has_row(id));
}

#[gpui_kit::test]
async fn a_channel_can_be_read_before_joining(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    assert!(!app.has_row(SPORT));
    app.press(cmd!("shift-l"));
    app.input("futsal");
    assert_eq!(app.channels(ChannelsView::selected), Some(SPORT));
    app.press("enter");
    app.settle();

    assert_eq!(app.here(), SPORT);
    assert!(app.has_row(SPORT));
    assert!(!app.is_shown("composer"));
    // Typing before joining does nothing, not even with the space.
    app.type_keys("halo semua");
    assert!(!app.data(|data| data.can_write(SPORT)));
    app.press("tab");
    app.press("enter");
    app.settle();
    assert!(app.data(|data| data.can_write(SPORT)));
    app.send("Saya jadi kiper");
    assert_eq!(app.last_message(SPORT).as_deref(), Some("Saya jadi kiper"));
}

#[gpui_kit::test]
async fn the_page_lists_and_joins_channels(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("shift-l"));
    let rows = app.channels(|page| page.rows().to_vec());
    assert!(rows.contains(&LAUNCH) && rows.contains(&FINANCE) && rows.contains(&SPORT));
    assert!(!rows.contains(&FINISHED) && !rows.contains(&BOARD));
    assert!(!rows.contains(&GROUP));

    app.click("channels-archived");
    assert_eq!(app.channels(|page| page.rows().to_vec()), [FINISHED]);

    app.click("channels-new");
    let first = app.channels(|page| page.rows()[0]);
    assert_eq!(first, HELP);
    app.press(cmd!("enter"));
    assert!(app.data(|data| data.can_write(HELP)));
    let selected = app.channels(ChannelsView::selected);
    assert!(selected.is_some() && selected != Some(HELP));
    app.click(("join-channel", SPORT.0));
    assert!(app.data(|data| data.can_write(SPORT)));
    // The keyboard stays in the field.
    app.input("xyz");
    assert!(app.channels(|page| page.rows().is_empty()));
    app.press("escape");
    assert!(!app.channels(|page| page.rows().is_empty()));

    let page = app
        .shell
        .read_with(app.cx, |shell, _| shell.channels().cloned());
    app.step(|_, cx| {
        page.expect("the page")
            .update(cx, |page, cx| page.show(Shown::Open, cx));
    });
    assert!(app.channels(|page| page.rows().len()) >= rows.len());
}

#[gpui_kit::test]
async fn details_show_and_add_people(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(FINANCE);
    app.click("chat-details");
    app.settle();
    assert_eq!(app.shown_details(), Some(FINANCE));
    assert!(!app.is_shown(("member", RANI.0)));

    app.click("add-people");
    app.settle();
    app.input("rani");
    app.press("enter");
    app.press("enter");
    app.settle();
    assert!(app.chat(FINANCE, |chat| chat.members.contains(&RANI)));
    assert!(app.is_shown(("member", RANI.0)));

    // The details close with their conversation.
    app.visit(LAUNCH);
    app.settle();
    assert_eq!(app.shown_details(), None);
    assert!(!app.is_shown("leave-channel"));

    app.visit(GROUP);
    app.click("chat-details");
    app.settle();
    assert_eq!(app.shown_details(), Some(GROUP));
    // Everyone in a group can bring others along, and go.
    assert!(app.is_shown("leave-channel") && app.is_shown("add-people"));
    app.click("chat-details");
    app.settle();
    assert_eq!(app.shown_details(), None);
}

#[gpui_kit::test]
async fn an_archived_channel_can_be_reopened(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("chat-details");
    app.settle();
    app.click("archive-channel");
    app.settle();
    assert!(!app.data(|data| data.can_write(LAUNCH)));
    assert!(!app.is_shown("composer"));
    app.click("open-to-write");
    app.settle();
    app.send("Dibuka lagi");
    assert_eq!(app.last_message(LAUNCH).as_deref(), Some("Dibuka lagi"));
}

#[gpui_kit::test]
async fn leaving_a_private_channel_can_be_undone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(FINANCE);
    app.click("chat-details");
    app.settle();
    app.click("leave-channel");
    app.settle();
    assert_eq!(app.here(), LAUNCH);
    assert!(!app.has_row(FINANCE));
    assert_eq!(app.shown_details(), None);
    let choices = app.choices("keuangan");
    assert!(!choices.contains(&Choice::Go(Hit::Channel(FINANCE))));
    // History does not lead back, and the keyboard is in the composer.
    app.press(cmd!("["));
    assert_eq!(app.here(), LAUNCH);
    app.visit(FINANCE);
    assert_eq!(app.here(), LAUNCH);

    app.click("undo-leave");
    app.settle();
    assert_eq!(app.here(), FINANCE);
    app.send("Kembali");
    assert_eq!(app.last_message(FINANCE).as_deref(), Some("Kembali"));
}

#[gpui_kit::test]
async fn leaving_an_open_channel_stays_on_the_page(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("chat-details");
    app.settle();
    app.click("leave-channel");
    app.settle();
    assert_eq!(app.here(), LAUNCH);
    assert!(app.is_shown("open-to-write") && !app.is_shown("composer"));
    // Letters reach no hidden composer.
    let count = app.chat(LAUNCH, |chat| chat.messages.len());
    app.send("Tidak terkirim");
    app.settle();
    assert_eq!(app.chat(LAUNCH, |chat| chat.messages.len()), count);
}

#[gpui_kit::test]
async fn a_thread_in_a_closed_channel_has_no_composer(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let parent: MessageId = app.chat(LAUNCH, |chat| {
        let mut messages = chat.messages.iter();
        let message = messages.find(|message| !message.replies.is_empty());
        message.expect("a thread").id
    });
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_thread(LAUNCH, parent, true, window, cx);
        });
    });
    app.settle();
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_archived(LAUNCH, true);
            cx.notify();
        });
    });
    app.settle();
    let replies = |chat: &Conversation| {
        let mut messages = chat.messages.iter();
        let message = messages.find(|message| message.id == parent);
        message.map_or(0, |message| message.replies.len())
    };
    let before = app.chat(LAUNCH, replies);
    app.send("Balasan");
    assert_eq!(app.chat(LAUNCH, replies), before);
    // The bar in the thread has the keyboard.
    app.press("tab");
    app.press("enter");
    app.settle();
    app.send("Balasan");
    assert_eq!(app.chat(LAUNCH, replies), before + 1);
    // Shortcuts still work.
    app.press(cmd!("shift-l"));
    assert!(app.channels(|page| !page.rows().is_empty()));
}

#[gpui_kit::test]
async fn the_switcher_finds_groups_and_channels_to_join(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let choices = app.choices("agus");
    assert!(choices.contains(&Choice::Go(Hit::Group(GROUP))));
    assert!(
        app.choices("olahraga")
            .contains(&Choice::Go(Hit::Channel(SPORT)))
    );
    assert!(
        !app.choices("direksi")
            .contains(&Choice::Go(Hit::Channel(BOARD)))
    );
}

#[gpui_kit::test]
async fn a_profile_starts_a_chat(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(FINANCE);
    app.click("chat-details");
    app.settle();
    app.step(|window, cx| {
        let down = ScrollDelta::Pixels(point(px(0.), px(-400.)));
        window.scroll("add-people", down, cx);
    });
    app.click(("member", TIO.0));
    app.settle();
    app.click("send-message");
    app.settle();
    let id = app.here();
    assert_eq!(
        app.chat(id, |chat| chat.kind),
        ConversationKind::Direct(TIO)
    );
    app.send("Halo");
    assert_eq!(app.last_message(id).as_deref(), Some("Halo"));
}

#[gpui_kit::test]
async fn back_leads_somewhere_else_after_leaving(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(ConversationId(2));
    app.visit(FINANCE);
    app.click("chat-details");
    app.settle();
    app.click("leave-channel");
    app.settle();
    assert_eq!(app.here(), ConversationId(2));
    app.press(cmd!("["));
    assert_eq!(app.here(), LAUNCH);
}

#[gpui_kit::test]
async fn an_open_edit_gives_the_keyboard_up_when_the_channel_closes(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press("up");
    app.settle();
    app.click("chat-details");
    app.settle();
    app.click("archive-channel");
    app.settle();
    // The bar has the keyboard, and its button is the next stop.
    app.press("tab");
    app.press("enter");
    app.settle();
    assert!(app.data(|data| data.can_write(LAUNCH)));
}

#[gpui_kit::test]
async fn a_floating_panel_does_not_cover_the_way_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open_at(1000., cx).await;
    for action in ["archive-channel", "leave-channel"] {
        app.click("chat-details");
        app.settle();
        app.click(action);
        app.settle();
        assert_eq!(app.shown_details(), None);
        app.click("open-to-write");
        app.settle();
        assert!(app.data(|data| data.can_write(LAUNCH)));
    }
}

#[gpui_kit::test]
async fn arrows_go_on_from_the_person_that_was_clicked(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("n"));
    app.settle();
    app.click(("person", 4_u64));
    app.press("down");
    app.press("enter");
    app.press("enter");
    app.settle();
    let id = app.here();
    let members = [1, 4, 5].map(MemberId);
    assert_eq!(app.chat(id, |chat| chat.members.clone()), members);
}

#[gpui_kit::test]
async fn an_empty_result_offers_only_what_works(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("shift-l"));
    app.click("channels-new");
    // The member is in this one already.
    app.input("desain");
    assert!(!app.is_shown("create-named-channel"));
    app.click("show-elsewhere");
    assert_eq!(
        app.channels(ChannelsView::selected),
        Some(ConversationId(3))
    );
    app.press("escape");
    // Taken by a channel nobody may hear about from here.
    app.input("rapat-direksi");
    assert!(!app.is_shown("create-named-channel") && !app.is_shown("show-elsewhere"));
    app.press("escape");
    app.input("sif-malam");
    assert!(app.is_shown("create-named-channel"));
}

#[gpui_kit::test]
async fn details_of_a_direct_chat_belong_to_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let direct = app.data(|data| data.direct_with(RANI).expect("a chat"));
    app.visit(direct);
    app.click("chat-details");
    app.settle();
    assert_eq!(app.shown_details(), Some(direct));
    // The chat is on screen, so there is nothing to open.
    assert!(!app.is_shown("send-message"));
    app.visit(LAUNCH);
    app.settle();
    assert_eq!(app.shown_details(), None);
}

#[gpui_kit::test]
async fn search_forgets_a_private_channel_someone_left(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let filter = MessageFilter {
        place: Some(FINANCE),
        ..MessageFilter::default()
    };
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_search(Some(("truk".into(), filter)), window, cx);
        });
    });
    app.visit(FINANCE);
    app.click("chat-details");
    app.settle();
    app.click("leave-channel");
    app.settle();
    app.press(cmd!("shift-f"));
    let place = app.shell.read_with(app.cx, |shell, cx| {
        shell.search().expect("the page").read(cx).filter().place
    });
    assert_eq!(place, None);
}

#[gpui_kit::test]
async fn a_group_without_messages_is_not_found(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let workspace = app.workspace.clone();
    let id = app.step(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.start_chat(&[LESTARI, TIO])
        })
    });
    let id = id.expect("a chat");
    assert!(!app.choices("lestari").contains(&Choice::Go(Hit::Group(id))));
}
