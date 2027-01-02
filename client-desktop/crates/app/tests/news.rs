//! What happens while the application is open: answers, notices, the inbox,
//! people, and being left alone.

#[path = "common/mod.rs"]
mod common;

use std::{cell::Cell, rc::Rc, time::Duration};

use common::TestApp;
use gpui_kit::{TestAppContext, VisualTestContext, component::WindowExt, test::TestWindowExt};
use inupm_domain::{
    Attention, ConversationId, Days, Has, InboxId, InboxReason, InboxSource, MemberId,
    MessageFilter, Workspace, mock,
};
use inupm_inbox::Filter;
use inupm_search::{Edge, SearchKind};
use inupm_settings::{Section, Span};
use inupm_ui::{News, Preferences, cmd};

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const RANI: MemberId = MemberId(2);

impl TestApp<'_> {
    fn with_rani(&mut self) -> ConversationId {
        self.data(|data| data.direct_with(RANI).expect("a chat with Rani"))
    }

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
        self.step(|_, _| ());
    }

    fn notices(&mut self) -> usize {
        self.step(|window, cx| window.notifications(cx).len())
    }

    fn here(&mut self) -> ConversationId {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.active_chat().read(cx).conversation()
        })
    }

    fn open_inbox(&mut self) {
        self.click("inbox");
    }

    fn shown(&mut self) -> Vec<InboxId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.inbox().expect("the inbox").read(cx).shown()
        })
    }

    fn select(&mut self, id: InboxId) {
        self.step(|window, cx| window.click(("inbox-item", id.0), cx));
        self.settle();
    }

    fn settings(&mut self, section: Section) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_settings(Some(section), window, cx);
            });
        });
        self.settle();
    }

    fn found(&mut self) -> (SearchKind, usize, MessageFilter) {
        self.shell.read_with(self.cx, |shell, cx| {
            let page = shell.search().expect("the page").read(cx);
            (page.kind(), page.rows().len(), page.filter())
        })
    }
}

// Answers

#[gpui_kit::test]
async fn a_colleague_types_and_answers(cx: &mut TestAppContext) {
    cx.update(inupm::let_colleagues_answer);
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.step(|window, _| window.activate_window());
    app.visit(rani);
    app.send("Bisa cek denah terbaru?");
    assert!(!app.is_shown("typing"));
    app.wait(1300);
    assert!(app.is_shown("typing"));
    app.wait(2700);
    assert!(!app.is_shown("typing"));
    assert!(app.chat(rani, |chat| {
        chat.messages.last().is_some_and(|it| it.author == RANI)
    }));
    // It was said on screen, so there is nothing to tell.
    assert_eq!(app.notices(), 0);
    // One answer is enough.
    let count = app.chat(rani, |chat| chat.messages.len());
    app.wait(60_000);
    assert_eq!(app.chat(rani, |chat| chat.messages.len()), count);
}

#[gpui_kit::test]
async fn nobody_answers_by_default(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.visit(rani);
    app.send("Halo");
    app.wait(10_000);
    assert_eq!(app.last_message(rani), "Halo");
}

// Notices

#[gpui_kit::test]
async fn a_notice_opens_what_it_tells_about(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.visit(LAUNCH);
    app.change(|data| data.say_by(rani, None, RANI, "Denahnya sudah saya kirim."));
    assert_eq!(app.notices(), 1);
    app.click("open-news");
    assert_eq!(app.here(), rani);
    assert_eq!(app.notices(), 0);
}

#[gpui_kit::test]
async fn news_arrives_after_the_window_was_closed(cx: &mut TestAppContext) {
    let (hidden, waiting) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (hides, counts) = (hidden.clone(), waiting.clone());
    cx.update(|cx| {
        inupm::let_main_window_hide(cx, move |_, _| hides.set(hides.get() + 1));
        inupm::let_count_show(cx, move |count| counts.set(count));
    });
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    let mut window = VisualTestContext::from_window(app.window, app.cx);
    assert!(!window.simulate_close());
    assert_eq!(hidden.get(), 1);

    let told = app.cx.shown_system_notifications().len();
    app.change(|data| data.say_by(rani, None, RANI, "Denahnya sudah saya kirim."));
    assert_eq!(app.cx.shown_system_notifications().len(), told + 1);
    // One conversation counts once, whatever is said in it, until it is read.
    let count = waiting.get();
    assert!(count > 0);
    app.change(|data| data.say_by(rani, None, RANI, "Yang kedua juga."));
    assert_eq!(waiting.get(), count);
    app.step(|window, _| window.activate_window());
    app.visit(rani);
    assert_eq!(waiting.get(), count - 1);
    // It stays open, and the window is behind others when more comes.
    window.deactivate_window();
    app.change(|data| data.say_by(rani, None, RANI, "Sudah dilihat?"));
    assert_eq!(waiting.get(), count);
    // Something said elsewhere does not take it out of the count.
    app.change(|data| data.say_by(LAUNCH, None, RANI, "Halo semua"));
    assert_eq!(waiting.get(), count);
    app.step(|window, _| window.activate_window());
    app.settle();
    assert_eq!(waiting.get(), count - 1);
    // Someone who wants to be left alone sees no count either.
    app.cx
        .update(|cx| Preferences::change(cx, |it| it.news = News::Nothing));
    app.settle();
    assert_eq!(waiting.get(), 0);
}

#[gpui_kit::test]
async fn a_missed_call_counts_once_until_someone_sees_it(cx: &mut TestAppContext) {
    let waiting = Rc::new(Cell::new(0));
    let counts = waiting.clone();
    cx.update(|cx| inupm::let_count_show(cx, move |count| counts.set(count)));
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.step(|window, _| window.activate_window());
    app.visit(rani);
    app.visit(LAUNCH);
    let count = waiting.get();
    let miss = |data: &mut Workspace| {
        let id = data.ring_by(RANI).expect("a call");
        assert!(data.stop_ringing(id));
    };
    app.change(miss);
    assert_eq!((waiting.get(), app.notices()), (count + 1, 1));
    app.click("open-news");
    assert_eq!(app.here(), rani);
    assert_eq!(waiting.get(), count);
    // Whoever has the conversation in front of them sees the line at once.
    app.change(miss);
    assert_eq!((waiting.get(), app.notices()), (count, 0));
}

#[gpui_kit::test]
async fn the_keyboard_reaches_the_latest_notice_and_can_reply(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.visit(LAUNCH);
    app.change(|data| data.say_by(rani, None, RANI, "Jadi jam berapa?"));
    app.press(cmd!("shift-i"));
    app.settle();
    assert_eq!((app.here(), app.notices()), (rani, 0));
    app.send("Jam dua");
    assert_eq!(app.last_message(rani), "Jam dua");
}

#[gpui_kit::test]
async fn preferences_and_attention_keep_notices_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.visit(LAUNCH);
    app.change(|data| {
        data.set_attention(rani, Attention::Nothing);
        data.say_by(rani, None, RANI, "Satu");
    });
    assert_eq!(app.notices(), 0);
    app.change(|data| data.set_attention(rani, Attention::All));
    app.cx.update(|cx| {
        Preferences::change(cx, |it| it.news = News::Nothing);
    });
    app.change(|data| data.say_by(rani, None, RANI, "Dua"));
    assert_eq!(app.notices(), 0);
}

#[gpui_kit::test]
async fn a_quiet_hour_collects_and_then_tells_at_once(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.visit(LAUNCH);
    app.press(cmd!("shift-m"));
    let me = app.data(Workspace::me);
    assert!(app.data(|data| data.quiet_until(me).is_some()));
    for chat in [rani, DESIGN, ConversationId(2)] {
        app.change(|data| data.say_by(chat, None, RANI, "Ada kabar"));
    }
    assert_eq!(app.notices(), 0);
    let held = app.data(Workspace::held_count);
    assert!(held >= 1);
    app.press(cmd!("shift-m"));
    app.settle();
    assert!(app.data(|data| data.quiet_until(me).is_none()));
    assert!((1..=2).contains(&app.notices()));
}

#[gpui_kit::test]
async fn a_weekly_schedule_and_keywords_are_set_in_the_settings(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.settings(Section::Notifications);
    app.click("quiet-schedule");
    let days = |app: &mut TestApp| {
        app.data(|data| data.quiet_hours().map(|hours| hours.days.iter().count()))
    };
    assert_eq!(days(&mut app), Some(5));
    app.click(("quiet-day", 5u64));
    assert_eq!(days(&mut app), Some(6));
    app.click("quiet-schedule");
    assert_eq!(days(&mut app), None);

    let before = app.data(|data| data.keywords().to_vec());
    app.click(("remove-keyword", 0usize));
    assert_eq!(app.data(|data| data.keywords().len()), before.len() - 1);
    app.click("undo-keyword");
    assert_eq!(app.data(|data| data.keywords().to_vec()), before);
}

#[gpui_kit::test]
async fn a_conversation_is_muted_for_an_hour_from_its_details(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    for chat in [DESIGN, rani] {
        app.visit(chat);
        app.click("chat-details");
        app.click("conversation-news");
        // The last entry but one, whatever levels stand above it.
        app.press("up");
        app.press("up");
        app.press("enter");
        app.settle();
        assert!(app.chat(chat, |chat| chat.muted_until().is_some()));
    }
    app.visit(LAUNCH);
    app.change(|data| data.say_by(rani, None, RANI, "Satu"));
    assert_eq!(app.notices(), 0);
}

#[gpui_kit::test]
async fn the_sidebar_offers_the_same_levels(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_menu(("conversation", DESIGN.0));
    // Star, mark as unread, then the notifications.
    for _ in 0..3 {
        app.press("down");
    }
    app.press("right");
    app.press("down");
    app.press("down");
    app.press("enter");
    app.settle();
    assert_eq!(
        app.chat(DESIGN, inupm_domain::Conversation::attention),
        Attention::Nothing
    );
}

// The inbox

#[gpui_kit::test]
async fn an_item_is_put_off_and_comes_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_inbox();
    let all = app.shown();
    app.select(all[0]);
    app.press("h");
    app.settle();
    // The first entry is an hour from now.
    app.pick(1);
    assert!(!app.shown().contains(&all[0]));
    assert!(app.data(|data| data.next_wake() <= 60));
    app.click("undo-clear");
    assert_eq!(app.shown(), all);

    app.select(all[0]);
    app.press("h");
    app.settle();
    app.pick(1);
    app.click("inbox-later");
    assert_eq!(
        app.shell.read_with(app.cx, |shell, cx| {
            shell.inbox().expect("the inbox").read(cx).filter()
        }),
        Filter::Later
    );
    assert!(app.shown().contains(&all[0]));
    app.select(all[0]);
    app.press("h");
    app.settle();
    app.click("inbox-all");
    assert!(app.shown().contains(&all[0]));
}

#[gpui_kit::test]
async fn a_comment_lands_in_the_inbox_and_opens_its_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let task = app.data(|data| {
        let mine = data.tasks().find(|task| task.owner == data.me());
        mine.expect("a task of mine").id
    });
    app.change(|data| data.comment_by(task, None, RANI, "Ini masih menunggu apa?", Vec::new()));
    let item = app.data(|data| {
        let mut items = data.inbox();
        let item = items.find(|it| {
            it.reason == InboxReason::Comment
                && matches!(it.source, InboxSource::Comment(id, _) if id == task)
        });
        item.expect("an item").id
    });
    app.open_inbox();
    app.select(item);
    let shown = app.shell.read_with(app.cx, inupm::Shell::shown_task);
    assert_eq!(shown, Some(task));
}

#[gpui_kit::test]
async fn an_empty_inbox_says_so(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_inbox();
    let all = app.shown();
    app.change(|data| {
        let ids: Vec<_> = data.inbox().map(|item| item.id).collect();
        data.set_inbox_cleared(&ids, true);
    });
    assert!(!all.is_empty() && app.shown().is_empty());
}

// People

#[gpui_kit::test]
async fn a_face_in_the_chat_leads_to_the_profile(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    let id = app.change(|data| data.say_by(LAUNCH, None, RANI, "Saya di gudang."));
    assert!(id.is_some());
    app.visit(rani);
    app.visit(LAUNCH);
    app.click(("sender", id.expect("a message").id.0));
    let person = |app: &mut TestApp| app.shell.read_with(app.cx, |shell, _| shell.shown_person());
    assert_eq!(person(&mut app), Some(RANI));
    assert!(app.is_shown("settings.phone") && app.is_shown("person.local_time"));
    // From there to the office, and to writing.
    app.click("send-message");
    assert_eq!(app.here(), rani);
}

#[gpui_kit::test]
async fn the_own_contact_is_edited_in_the_settings(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.settings(Section::Profile);
    app.click("settings.phone");
    app.press(cmd!("a"));
    app.input("0812 0000 1111");
    let phone = app.data(|data| {
        let me = data.member(data.me()).expect("me");
        me.contact.phone.to_string()
    });
    assert_eq!(phone, "0812 0000 1111");
}

#[gpui_kit::test]
async fn a_status_ends_at_a_chosen_time(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.settings(Section::Status);
    app.click("settings.suggest_focus");
    let until = app.data(|data| data.now().plus_minutes(90));
    let page = app.shell.read_with(app.cx, |shell, _| {
        shell.settings().expect("the page").clone()
    });
    page.update(app.cx, |page, cx| page.set_span(Span::Until(until), cx));
    app.settle();
    app.click("set-status");
    let status = app.data(|data| data.status(data.me()).cloned().expect("a status"));
    assert_eq!(status.until, Some(until));
    // And the calendar opens from the button.
    app.click("settings.span_until");
    assert!(app.is_shown("calendar"));
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("calendar"));
}

// Search

#[gpui_kit::test]
async fn a_search_is_limited_and_finds_comments(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let task = app.data(|data| data.tasks().next().expect("a task").id);
    app.change(|data| data.comment_by(task, None, RANI, "Zebra lewat di pintu 3", Vec::new()));
    app.press(cmd!("shift-f"));
    app.settle();
    app.input("zebra");
    app.press(cmd!("4"));
    app.settle();
    let (kind, count, _) = app.found();
    assert_eq!((kind, count), (SearchKind::Comments, 1));
    app.press("enter");
    app.settle();
    let shown = app.shell.read_with(app.cx, inupm::Shell::shown_task);
    assert_eq!(shown, Some(task));

    // What led somewhere is offered again.
    app.press(cmd!("shift-f"));
    app.settle();
    app.press("escape");
    app.press(cmd!("1"));
    app.settle();
    assert!(app.is_shown(("recent-search", 0usize)));
    app.click("forget-searches");
    assert!(!app.is_shown(("recent-search", 0usize)));
    app.click("undo-forget");
    app.click(("recent-search", 0usize));
    app.press(cmd!("4"));
    app.settle();
    assert_eq!(app.found().1, 1);
}

#[gpui_kit::test]
async fn days_and_content_are_filters(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("shift-f"));
    app.settle();
    app.click("search-when");
    app.pick(2);
    let (_, today, filter) = app.found();
    assert_eq!(filter.days, Some(Days::Today));
    app.click("search-when");
    app.pick(3);
    assert!(app.found().1 > today);
    let page = app
        .shell
        .read_with(app.cx, |shell, _| shell.search().expect("the page").clone());
    app.step(|window, cx| {
        page.update(cx, |page, cx| {
            page.set_day(Edge::First, mock::TODAY, window, cx);
        });
    });
    app.settle();
    assert_eq!(app.found().1, today);
    app.click("search-has");
    app.pick(2);
    assert_eq!(app.found().2.has, Some(Has::File));
}
