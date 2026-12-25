//! Arranging the sidebar in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Point, ScrollDelta,
    TestAppContext, Window, WindowBounds, WindowOptions, point, px, size, test::TestWindowExt,
};
use inupm::{Mode, Shell};
use inupm_domain::{Conversation, ConversationId, MemberId, SectionId, Shelf, Workspace, mock};

const LAUNCH: ConversationId = ConversationId(1);
/// Has unread messages with two mentions.
const OPERATIONS: ConversationId = ConversationId(2);
const DESIGN: ConversationId = ConversationId(3);
/// An open channel the current member has not joined.
const SPORT: ConversationId = ConversationId(6);
const RANI: MemberId = MemberId(2);

/// Entries of the menu of a conversation, counted from the top.
const STAR: usize = 1;
const MARK: usize = 2;
const MUTE: usize = 3;
const MOVE: usize = 4;

struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        Self::open_as_high(cx, 900.).await
    }

    async fn open_as_high(cx: &'a mut TestAppContext, height: f32) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| mock::workspace());
        let shared = workspace.clone();
        let (window, shell) = cx
            .update(|cx| {
                let bounds = Bounds::new(Point::default(), size(px(1440.), px(height)));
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

    fn chat<R>(&mut self, id: ConversationId, read: impl FnOnce(&Conversation) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| {
            read(data.conversation(id).expect("the conversation exists"))
        })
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

    /// Picks an entry of the menu of a conversation.
    fn choose(&mut self, id: ConversationId, entry: usize) {
        self.step(|window, cx| window.right_click(("conversation", id.0), cx));
        self.settle();
        self.pick(entry);
    }

    fn pick(&mut self, entry: usize) {
        for _ in 0..entry {
            self.press("down");
        }
        self.press("enter");
        self.settle();
    }

    /// Moves a conversation to an entry of the second menu.
    fn move_to(&mut self, id: ConversationId, entry: usize) {
        self.move_through(id, MOVE, entry);
    }

    /// Entries that cannot be used are passed over, so the way there differs.
    fn move_through(&mut self, id: ConversationId, way: usize, entry: usize) {
        self.step(|window, cx| window.right_click(("conversation", id.0), cx));
        self.settle();
        for _ in 0..way {
            self.press("down");
        }
        self.press("right");
        self.settle();
        // The first entry is chosen already.
        self.pick(entry - 1);
    }

    fn new_section(&mut self, name: &str) -> SectionId {
        self.click("channels-menu");
        self.settle();
        self.pick(3);
        self.input(name);
        self.press("enter");
        self.settle();
        self.data(|data| data.sections().last().expect("a new section").id)
    }

    fn shelf(&mut self, id: ConversationId) -> Shelf {
        self.data(|data| data.shelf(data.conversation(id).expect("it exists")))
    }

    fn top(&mut self, id: ConversationId) -> f32 {
        self.step(|window, _| {
            let row = window.find(("conversation", id.0));
            f32::from(row.bounds().origin.y)
        })
    }

    fn last_message(&mut self, id: ConversationId) -> Option<String> {
        self.chat(id, |chat| {
            chat.messages.last().map(|message| message.body.to_string())
        })
    }
}

#[gpui_kit::test]
async fn a_star_moves_a_conversation_to_the_top(cx: &mut TestAppContext) {
    let mut app = TestApp::open_as_high(cx, 1000.).await;
    let rani = app.data(|data| data.direct_with(RANI).expect("a chat"));
    app.choose(rani, STAR);
    assert_eq!(app.shelf(rani), Shelf::Starred);
    assert!(app.top(rani) < app.top(LAUNCH));
    // The menu gave the keyboard back to the composer.
    app.send("Siap");
    assert_eq!(app.last_message(LAUNCH).as_deref(), Some("Siap"));

    app.choose(rani, STAR);
    assert_eq!(app.shelf(rani), Shelf::Chats);
}

#[gpui_kit::test]
async fn stepping_follows_the_order_on_screen(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.choose(DESIGN, STAR);
    app.press("alt-up");
    assert_eq!(app.here(), DESIGN);
    app.press("alt-down");
    assert_eq!(app.here(), LAUNCH);
}

#[gpui_kit::test]
async fn a_mark_by_hand_lasts_until_the_next_visit(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.choose(LAUNCH, MARK);
    assert!(app.chat(LAUNCH, Conversation::has_news));
    app.visit(DESIGN);
    assert!(app.chat(LAUNCH, Conversation::has_news));
    app.visit(LAUNCH);
    app.visit(DESIGN);
    assert!(!app.chat(LAUNCH, Conversation::has_news));

    // The office is something else to look at as well.
    app.choose(DESIGN, MARK);
    let shell = app.shell.clone();
    for mode in [Mode::Office, Mode::Work] {
        app.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.set_mode(mode, false, window, cx));
        });
        assert!(app.chat(DESIGN, Conversation::is_unread));
    }
    app.visit(LAUNCH);
    assert!(!app.chat(DESIGN, Conversation::is_unread));
}

#[gpui_kit::test]
async fn reading_from_the_menu_needs_no_visit(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.choose(OPERATIONS, MARK);
    assert_eq!(app.here(), LAUNCH);
    assert!(!app.chat(OPERATIONS, Conversation::is_unread));
    assert_eq!(app.data(|data| data.unread_mentions(OPERATIONS)), 0);
}

#[gpui_kit::test]
async fn the_button_in_a_row_opens_its_menu_only(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.step(|window, cx| window.hover(("conversation", DESIGN.0), cx));
    app.click("nav-conversation-3-menu");
    app.settle();
    assert_eq!(app.here(), LAUNCH);
    for _ in 0..MUTE {
        app.press("down");
    }
    app.press("right");
    app.settle();
    // The first entry is chosen already; the second leaves only mentions.
    app.pick(1);
    assert!(app.chat(DESIGN, inupm_domain::Conversation::is_muted));
    assert_eq!(app.here(), LAUNCH);
    app.send("Siap");
    assert_eq!(app.last_message(LAUNCH).as_deref(), Some("Siap"));
}

#[gpui_kit::test]
async fn sections_are_made_filled_and_emptied(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let section = app.new_section("Tim gudang");
    // Its own section, then the home of a channel.
    app.move_to(DESIGN, 1);
    assert_eq!(app.shelf(DESIGN), Shelf::Section(section));
    assert!(app.top(DESIGN) < app.top(LAUNCH));
    app.move_to(DESIGN, 2);
    assert_eq!(app.shelf(DESIGN), Shelf::Channels);

    // From the menu of a conversation, it goes along.
    app.move_to(DESIGN, 3);
    app.press("enter");
    assert!(app.is_shown("confirm-form"));
    app.input("tim gudang");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("confirm-form"));
    app.input(" 2");
    app.press("enter");
    app.settle();
    let last = app.data(|data| data.sections()[1].clone());
    assert_eq!(&*last.name, "tim gudang 2");
    assert_eq!(app.shelf(DESIGN), Shelf::Section(last.id));
}

#[gpui_kit::test]
async fn a_section_is_renamed_moved_and_deleted(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let first = app.new_section("Satu");
    let second = app.new_section("Dua");
    app.move_to(DESIGN, 1);
    let menu = |app: &mut TestApp, entry| {
        app.click(("section-menu", first.0));
        app.settle();
        app.pick(entry);
    };
    menu(&mut app, 1);
    app.input("Tiga");
    app.press("enter");
    app.settle();
    assert_eq!(&*app.data(|data| data.sections()[0].name.clone()), "Tiga");

    // Up is not possible, so the next entry is down.
    menu(&mut app, 2);
    assert_eq!(app.data(|data| data.sections()[0].id), second);

    // Now down is not possible. The three ways to sort come before the end.
    menu(&mut app, 6);
    assert_eq!(app.data(|data| data.sections().len()), 1);
    assert_eq!(app.shelf(DESIGN), Shelf::Channels);
    app.click("undo-delete-section");
    app.settle();
    assert_eq!(app.shelf(DESIGN), Shelf::Section(first));
    assert_eq!(app.data(|data| data.sections()[1].id), first);
}

#[gpui_kit::test]
async fn a_channel_nobody_joined_has_no_menu(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(SPORT);
    app.step(|window, cx| window.right_click(("conversation", SPORT.0), cx));
    app.settle();
    assert!(!app.is_shown("popup-menu"));
    assert!(!app.is_shown("nav-conversation-6-menu"));
}

#[gpui_kit::test]
async fn an_empty_chat_keeps_the_place_it_was_given(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let section = app.new_section("Tim gudang");
    let shell = app.shell.clone();
    let start = |app: &mut TestApp, member| {
        app.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.write_to(MemberId(member), window, cx));
        });
        app.settle();
        app.here()
    };
    // A new row may be below the end of the sidebar.
    let to_end = |app: &mut TestApp| {
        app.step(|window, cx| {
            let end = ScrollDelta::Pixels(point(px(0.), px(-2000.)));
            window.scroll(("conversation", LAUNCH.0), end, cx);
        });
        app.settle();
    };
    let starred = start(&mut app, 7);
    to_end(&mut app);
    app.choose(starred, STAR);
    let placed = start(&mut app, 8);
    // Without messages it cannot be marked as unread.
    app.move_through(placed, MOVE - 1, 1);
    let plain = start(&mut app, 9);
    app.visit(LAUNCH);
    assert_eq!(app.shelf(placed), Shelf::Section(section));
    assert!(app.is_shown(("conversation", starred.0)));
    assert!(app.is_shown(("conversation", placed.0)));
    assert!(!app.is_shown(("conversation", plain.0)));
}

#[gpui_kit::test]
async fn a_name_that_is_too_long_is_not_cut(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("channels-menu");
    app.settle();
    app.pick(3);
    app.input("Koordinasi pengiriman gudang Surabaya dan Malang");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("confirm-form"));
    assert!(app.data(|data| data.sections().is_empty()));
}

#[gpui_kit::test]
async fn the_list_follows_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    for name in ["Satu", "Dua", "Tiga", "Empat", "Lima"] {
        app.new_section(name);
    }
    // The last row, far below the edge of the window.
    let last = app.data(|data| {
        let chats = data
            .visible_conversations()
            .filter(|chat| !chat.is_channel() && chat.is_started());
        chats.last().expect("a chat").id
    });
    let height = app.step(|window, _| f32::from(window.viewport_size().height));
    assert!(app.top(last) > height);
    let mut is_in_sight = false;
    for _ in 0..60 {
        app.press("tab");
        app.settle();
        is_in_sight |= app.top(last) + 40. < height;
    }
    assert!(is_in_sight);
}

#[gpui_kit::test]
async fn the_list_follows_the_keyboard_back_up(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    for name in ["Satu", "Dua", "Tiga", "Empat", "Lima"] {
        app.new_section(name);
    }
    let edge = app.step(|window, _| f32::from(window.find("search").bounds().bottom()));
    app.click("search");
    app.settle();
    app.press("escape");
    app.settle();
    let is_hidden = |app: &mut TestApp| app.top(LAUNCH) < edge;
    let mut tabs = 0;
    while !is_hidden(&mut app) {
        app.press("tab");
        app.settle();
        tabs += 1;
        assert!(tabs < 60, "the list never moved");
    }
    for _ in 0..tabs {
        app.press("shift-tab");
        app.settle();
        if !is_hidden(&mut app) {
            return;
        }
    }
    panic!("the row stayed above the edge");
}

#[gpui_kit::test]
async fn a_row_that_moves_with_the_keyboard_stays_in_sight(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    for name in ["Satu", "Dua", "Tiga", "Empat", "Lima"] {
        app.new_section(name);
    }
    let edge = app.step(|window, _| f32::from(window.find("search").bounds().bottom()));
    let mut starred = None;
    // The menu opens only once a conversation has the keyboard.
    for _ in 0..60 {
        app.press("tab");
        app.settle();
        if app.top(LAUNCH) > edge {
            continue;
        }
        app.press("shift-f10");
        app.settle();
        if app.is_shown("popup-menu") {
            app.pick(STAR);
            starred = app.data(|data| {
                let mut chats = data.visible_conversations();
                chats.find(|chat| chat.mine.is_starred).map(|chat| chat.id)
            });
            break;
        }
    }
    let starred = starred.expect("a star");
    assert!(app.top(starred) >= edge);
}
