//! The inbox of a server in the window: its pages, the numbers, and what is
//! said aloud.

use gpui_kit::{component::WindowExt, test::TestWindowExt};
use inupm_domain::{InboxId, InboxList, MemberId};
use inupm_protocol::{Command, InboxFilter, Load, Page, limits};
use inupm_ui::cmd;

use super::{
    own::{change, click, greet, offers, own, shows},
    screen::Seen,
    *,
};
/// A channel that is not on screen.
const ASIDE: u64 = 2;
const DEWI: u64 = 2;
const FIRST: u64 = 1_798_260_612_846;

/// What the server has, in the order in which it happened. Each is a name in a
/// message of its own.
#[derive(Clone, Default)]
struct Post {
    count: u64,
    read: u64,
    is_silent: bool,
}

impl Post {
    fn of(count: u64) -> Self {
        Self {
            count,
            ..Self::default()
        }
    }

    fn message(number: u64) -> Value {
        json!({
            "record": "message", "id": 1_000 + number, "conversation": ASIDE,
            "position": 100 + number, "author": DEWI, "at": FIRST + number * 1_000,
            "content": { "type": "text", "body": format!("@Rani kata {number}"),
                "is_edited": false },
        })
    }

    fn item(&self, number: u64) -> Value {
        json!({
            "record": "inbox_item", "id": 5_000 + number, "reason": "mention",
            "source": { "about": "message", "conversation": ASIDE, "message": 1_000 + number },
            "from": DEWI, "at": FIRST + number * 1_000, "shown_at": FIRST + number * 1_000,
            "raised": 6 + number, "is_read": number <= self.read,
        })
    }

    fn counts(&self) -> Value {
        let some = json!({ "rows": self.count, "unread": self.count - self.read });
        let none = json!({ "rows": 0, "unread": 0 });
        json!({ "record": "inbox_counts", "all": some, "mentions": some, "tasks": none,
            "later": none })
    }

    fn page(&self, load: &Load) -> Value {
        match load {
            Load::Inbox { filter, before } => {
                let is_empty = !matches!(filter, InboxFilter::All | InboxFilter::Mentions);
                let end = before.map_or(self.count + 1, |it| it.item.get() - 5_000);
                let rows = limits::INBOX_ROWS as u64;
                let from = end.saturating_sub(rows).max(1);
                let shown = if is_empty { 1..1 } else { from..end };
                let next = (from > 1 && !is_empty)
                    .then(|| json!({ "at": FIRST + from * 1_000, "item": 5_000 + from }));
                let mut inbox = json!({ "filter": filter });
                if let Some(next) = next {
                    inbox["next"] = next;
                }
                let words = shown.clone().map(Self::message);
                let records: Vec<_> = words.chain(shown.map(|it| self.item(it))).collect();
                json!({ "inbox": inbox, "records": records })
            }
            Load::Messages { messages } => {
                let numbers = messages.iter().filter_map(|it| it.get().checked_sub(1_000));
                let records: Vec<_> = numbers.map(Self::message).collect();
                json!({ "records": records })
            }
            _ => json!({}),
        }
    }

    /// Answers whatever the application asks for, except for parts of
    /// conversations.
    fn serve(&self, heard: &Heard, cx: &mut TestAppContext) {
        loop {
            let asked = heard.remote.update(cx, |remote, _| {
                let replica = remote.replica.as_mut().expect("a copy");
                let mut asked = Vec::new();
                while let Some(load) = replica.next_load() {
                    asked.push(load);
                }
                (replica.cursor(), asked)
            });
            let (at, mut asked) = asked;
            asked.retain(|it| matches!(it.1, Load::Inbox { .. } | Load::Messages { .. }));
            if asked.is_empty() || self.is_silent {
                break;
            }
            for (request, load) in asked {
                let mut page = self.page(&load);
                page["request"] = json!(request);
                page["at"] = json!(at);
                let page: Page = from_value(page).expect("a page");
                heard.hear(News::Frame(LINE, ServerFrame::Page(page)), cx);
            }
        }
        Seen::draw(cx);
    }

    /// What happened from one number to the other comes in one delivery.
    fn deliver(&self, from: u64, heard: &Heard, cx: &mut TestAppContext) {
        let cursor = cursor(heard, cx);
        let new = from + 1..=self.count;
        let words = new.clone().map(Self::message);
        let mut records: Vec<_> = words.chain(new.map(|it| self.item(it))).collect();
        records.push(self.counts());
        let to = (6 + self.count).max(cursor);
        heard.hear(News::Frame(LINE, delivery(cursor, to, &json!(records))), cx);
        self.serve(heard, cx);
    }

    fn snapshot(&self) -> Snapshot {
        let mut everything = all(6 + self.count);
        everything.capabilities = offers();
        let aside = json!([{ "scope": "conversation", "id": ASIDE, "records": [{
            "record": "conversation", "id": ASIDE, "kind": "channel",
            "name": "rahasia", "description": "", "members": [1, 2],
            "managers": [2], "posting": "everyone", "is_private": true,
            "is_archived": false,
        }] }]);
        for scopes in [aside, own(&[self.counts()])] {
            let scopes: Vec<_> = from_value(scopes).expect("scopes");
            everything.scopes.extend(scopes);
        }
        everything
    }

    /// The connection breaks, and nothing goes on from the copy.
    fn reload(&self, heard: &Heard, cx: &mut TestAppContext) {
        heard.remote.update(cx, |remote, cx| {
            remote.hang_up(cx);
            remote.phase = Phase::Asking;
        });
        heard.hear(News::Snapshot(company(), Ok(self.snapshot())), cx);
        greet(heard, 6 + self.count, cx);
        self.serve(heard, cx);
    }
}

fn cursor(heard: &Heard, cx: &mut TestAppContext) -> u64 {
    heard.remote.read_with(cx, |remote, _| {
        remote.replica.as_ref().expect("a copy").cursor().0
    })
}

async fn open(post: &Post, cx: &mut TestAppContext) -> Seen {
    let seen = super::own::open(cx).await;
    post.reload(&seen.heard, cx);
    cx.update_window(seen.main, |_, window, cx| {
        window.activate_window();
        window.clear_notifications(cx);
    })
    .expect("the window stays open");
    Seen::draw(cx);
    seen
}

fn notices(seen: &Seen, cx: &mut TestAppContext) -> usize {
    let count = cx.update_window(seen.main, |_, window, cx| {
        let count = window.notifications(cx).len();
        window.clear_notifications(cx);
        count
    });
    Seen::draw(cx);
    count.expect("the window stays open")
}

fn visit(seen: &Seen, chat: ConversationId, cx: &mut TestAppContext) {
    seen.act(cx, |shell, window, cx| {
        shell.open_conversation(chat, window, cx);
    });
}

fn rows(seen: &Seen, cx: &mut TestAppContext) -> Vec<InboxId> {
    seen.shell.read_with(cx, |shell, cx| {
        shell.inbox().expect("the page").read(cx).shown()
    })
}

fn waiting(heard: &Heard, cx: &mut TestAppContext) -> Vec<Command> {
    heard.remote.read_with(cx, |remote, _| {
        let batch = remote.replica.as_ref().expect("a copy").next_batch();
        batch.map_or_default(|it| it.commands.clone())
    })
}

#[gpui_kit::test]
async fn news_are_told_once_and_never_after_a_reload(cx: &mut TestAppContext) {
    let seen = open(&Post::default(), cx).await;
    let heard = &seen.heard;
    let mut post = Post::of(1);
    post.deliver(0, heard, cx);
    assert_eq!(notices(&seen, cx), 1);
    // Something else happens, the same connection goes on, then a new one.
    post.deliver(1, heard, cx);
    assert_eq!(notices(&seen, cx), 0);
    post.reload(heard, cx);
    assert_eq!(notices(&seen, cx), 0, "it was told before");
    // The first delivery of a connection brings what was missed. This one
    // brings nothing.
    post.deliver(1, heard, cx);
    // Three are told one by one, more are one.
    post.count = 4;
    post.deliver(1, heard, cx);
    assert_eq!(notices(&seen, cx), 3);
    post.count = 8;
    post.deliver(4, heard, cx);
    assert_eq!(notices(&seen, cx), 1);
    // After a whole new copy only the number is told, and once.
    post.count = 20;
    post.reload(heard, cx);
    assert_eq!(notices(&seen, cx), 1);
    post.reload(heard, cx);
    assert_eq!(notices(&seen, cx), 0);
    let title = heard
        .workspace
        .read_with(cx, |data, _| data.inbox_part(InboxList::All).unread);
    assert_eq!(title, 20);
}

#[gpui_kit::test]
async fn a_break_with_many_news_ends_with_one_notice(cx: &mut TestAppContext) {
    let seen = open(&Post::default(), cx).await;
    let heard = &seen.heard;
    let post = Post::of(2);
    heard.remote.update(cx, Remote::hang_up);
    greet(heard, 8, cx);
    post.deliver(0, heard, cx);
    assert_eq!(notices(&seen, cx), 1);
}

#[gpui_kit::test]
async fn what_is_on_screen_or_unwanted_is_not_told(cx: &mut TestAppContext) {
    let seen = open(&Post::default(), cx).await;
    let heard = &seen.heard;
    visit(&seen, ConversationId(ASIDE), cx);
    Post::of(1).deliver(0, heard, cx);
    assert_eq!(notices(&seen, cx), 0, "it is on screen");
    visit(&seen, GENERAL, cx);
    change(heard, cx, |data| {
        data.set_attention(ConversationId(ASIDE), inupm_domain::Attention::Nothing);
    });
    Post::of(2).deliver(1, heard, cx);
    assert_eq!(notices(&seen, cx), 0, "it is muted");
    change(heard, cx, |data| {
        data.set_attention(ConversationId(ASIDE), inupm_domain::Attention::All);
        data.set_quiet(data.now().plus_minutes(30));
    });
    Post::of(5).deliver(2, heard, cx);
    assert_eq!(notices(&seen, cx), 0, "it is held back");
    change(heard, cx, Workspace::end_quiet);
    assert_eq!(notices(&seen, cx), 1, "one for all of it");
}

#[gpui_kit::test]
async fn the_inbox_comes_page_by_page(cx: &mut TestAppContext) {
    let mut post = Post {
        is_silent: true,
        ..Post::of(70)
    };
    let seen = open(&post, cx).await;
    let heard = &seen.heard;
    click(&seen, "inbox", cx);
    assert!(shows(&seen, "rest-to-come", cx), "nothing is here yet");
    // Whatever was asked for was lost with its connection.
    post.is_silent = false;
    heard.remote.update(cx, Remote::hang_up);
    greet(heard, 76, cx);
    post.serve(heard, cx);
    let first = rows(&seen, cx);
    assert_eq!((first.len(), first[0]), (30, InboxId(5_070)));
    assert!(!shows(&seen, "rest-to-come", cx));
    // The keyboard goes on below the last one that is here.
    click(&seen, "inbox-later", cx);
    post.serve(heard, cx);
    assert_eq!(rows(&seen, cx), []);
    assert!(!shows(&seen, "rest-to-come", cx), "nothing waits there");
    click(&seen, "inbox-mentions", cx);
    post.serve(heard, cx);
    assert_eq!(rows(&seen, cx).len(), 30);
    click(&seen, "inbox-all", cx);
    for _ in 0..30 {
        cx.update_window(seen.main, |_, window, cx| window.press("down", cx))
            .expect("the window stays open");
        Seen::draw(cx);
    }
    post.serve(heard, cx);
    assert_eq!(rows(&seen, cx).len(), 60);
    // Clearing is asked for by item, and is taken back with one key.
    let undone = rows(&seen, cx);
    cx.update_window(seen.main, |_, window, cx| window.press("e", cx))
        .expect("the window stays open");
    Seen::draw(cx);
    assert_eq!(rows(&seen, cx).len(), 59);
    assert!(
        matches!(&waiting(heard, cx)[..], [Command::ClearInbox { items, is_cleared: true, up_to }]
            if items.len() == 1 && up_to.0 == 76)
    );
    cx.update_window(seen.main, |_, window, cx| window.press(cmd!("z"), cx))
        .expect("the window stays open");
    Seen::draw(cx);
    assert_eq!(rows(&seen, cx), undone);
}

#[gpui_kit::test]
async fn an_idle_inbox_paints_and_asks_nothing(cx: &mut TestAppContext) {
    let post = Post::of(70);
    let seen = open(&post, cx).await;
    let heard = &seen.heard;
    click(&seen, "inbox", cx);
    post.serve(heard, cx);
    *heard.changes.borrow_mut() = 0;
    // Something of others that this person may not see.
    heard.hear(News::Frame(LINE, delivery(76, 90, &json!([]))), cx);
    cx.executor().advance_clock(Duration::from_secs(50));
    cx.run_until_parked();
    assert_eq!(*heard.changes.borrow(), 0);
    heard.remote.update(cx, |remote, _| {
        let replica = remote.replica.as_mut().expect("a copy");
        assert!(replica.next_load().is_none());
        assert_eq!(replica.waiting(), 0);
    });
}

#[gpui_kit::test]
async fn others_see_the_moon_and_never_until_when(cx: &mut TestAppContext) {
    let seen = open(&Post::default(), cx).await;
    let heard = &seen.heard;
    let dewi = MemberId(DEWI);
    let chat = change(heard, cx, |data| data.start_chat(&[dewi])).expect("a chat");
    visit(&seen, chat, cx);
    assert!(!shows(&seen, "partner-quiet", cx));
    let member = json!([{ "record": "member", "id": DEWI, "name": "Dewi", "job": "",
        "access": "member", "is_active": true, "is_quiet": true }]);
    heard.hear(News::Frame(LINE, delivery(6, 7, &member)), cx);
    Seen::draw(cx);
    assert!(shows(&seen, "partner-quiet", cx));
    heard.workspace.read_with(cx, |data, _| {
        assert!(data.is_quiet(dewi) && data.quiet_until(dewi).is_none());
        assert!(!data.is_quiet(data.me()));
    });
}

#[gpui_kit::test]
async fn a_list_is_asked_for_when_it_is_on_screen(cx: &mut TestAppContext) {
    let post = Post::of(3);
    let seen = open(&post, cx).await;
    click(&seen, "inbox", cx);
    post.serve(&seen.heard, cx);
    click(&seen, "inbox-tasks", cx);
    let asked = seen.heard.remote.update(cx, |remote, _| {
        let replica = remote.replica.as_mut().expect("a copy");
        std::iter::from_fn(|| replica.next_load()).collect::<Vec<_>>()
    });
    let is_tasks = |it: &(u32, Load)| {
        matches!(
            it.1,
            Load::Inbox {
                filter: InboxFilter::Tasks,
                ..
            }
        )
    };
    assert!(asked.iter().any(is_tasks), "{asked:?}");
    assert!(shows(&seen, "rest-to-come", cx));
}

/// Whatever comes into a panel that someone looks at is read, and no news.
#[gpui_kit::test]
async fn what_comes_into_an_open_panel_is_read_at_once(cx: &mut TestAppContext) {
    let seen = open(&Post::default(), cx).await;
    let heard = &seen.heard;
    heard.hear(News::Frame(LINE, super::screen::gained(6)), cx);
    seen.act(cx, |shell, window, cx| {
        shell.open_task(super::screen::TASK, false, window, cx);
    });
    cx.update_window(seen.main, |_, window, cx| window.clear_notifications(cx))
        .expect("the window stays open");
    let task = super::screen::TASK.0;
    let counts = json!({ "rows": 1, "unread": 1 });
    let none = json!({ "rows": 0, "unread": 0 });
    let news = |number: u64, reason: &str, source: Value| {
        json!([{
            "record": "inbox_item", "id": 7_000 + number, "reason": reason, "source": source,
            "from": DEWI, "at": FIRST, "shown_at": FIRST, "raised": 6 + number,
        }, {
            "record": "inbox_counts", "all": counts, "mentions": none, "tasks": counts,
            "later": none,
        }])
    };
    let project = super::screen::PROJECT;
    let given = json!({ "about": "task", "task": task, "project": project });
    let said = json!({ "about": "comment", "task": task, "project": project, "comment": 501 });
    let mut words = news(2, "comment", said);
    words.as_array_mut().expect("a list").push(json!({
        "record": "comment", "id": 501, "task": task, "project": project, "position": 1,
        "author": DEWI, "at": FIRST, "body": "Sudah saya cek",
    }));
    let unread = |cx: &mut TestAppContext| {
        heard
            .workspace
            .read_with(cx, |data, _| data.inbox_part(InboxList::All).unread)
    };
    for (from, records) in [(7, news(2, "assigned", given)), (8, words)] {
        heard.hear(News::Frame(LINE, delivery(from, from + 1, &records)), cx);
        Seen::draw(cx);
        assert_eq!(notices(&seen, cx), 0, "it is on screen");
        assert_eq!(unread(cx), 0, "somebody reads it");
    }
}
