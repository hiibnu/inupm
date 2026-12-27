//! What the panel of a task shows of comments and the past, which a server
//! sends in parts.

use gpui_kit::{Role, ScrollDelta, point, px, test::TestWindowExt};
use inupm_domain::{ChatTab, CommentId, InboxSource, Layout, ProjectId, Scope, TaskId};
use inupm_protocol::{Capability, Load};

use super::{screen::Seen, *};

const TASK: TaskId = TaskId(70);

/// Says that the server knows everything about tasks but `missing`.
fn reach(heard: &Heard, missing: &[Capability], cx: &mut TestAppContext) {
    heard
        .remote
        .update(cx, |remote, _| remote.phase = Phase::Joining(LINE));
    let known = Capability::STEP_4;
    let known = known.into_iter().filter(|it| !missing.contains(it));
    let ServerFrame::Hello(mut hello) = hello(6) else {
        panic!("a hello");
    };
    hello.capabilities = known.collect();
    heard.hear(News::Frame(LINE, ServerFrame::Hello(hello)), cx);
}

/// The task as it is once somebody commented on it.
fn talked(from: u64, comments: u32) -> ServerFrame {
    let task = json!([{
        "record": "task", "id": TASK.0, "project": 1, "number": 1,
        "title": "Hitung stok", "description": "", "stage": 10,
        "priority": "normal", "owner": 1, "dates": {}, "rank": 0,
        "created_by": 2, "created_at": 1_798_260_612_846_u64, "details": { "comments": comments },
    }]);
    delivery(from, from + 1, &task)
}

fn comment(position: u64) -> Value {
    json!({
        "record": "comment", "id": 500 + position, "task": TASK.0, "project": 1,
        "position": position, "author": 2, "at": 1_798_260_612_846_u64 + position,
        "body": format!("Komentar {position}"),
    })
}

fn loads(heard: &Heard, cx: &mut TestAppContext) -> Vec<(u32, Load)> {
    heard.remote.update(cx, |remote, _| {
        let replica = remote.replica.as_mut().expect("a copy");
        std::iter::from_fn(|| replica.next_load()).collect()
    })
}

fn answer(heard: &Heard, page: Value, cx: &mut TestAppContext) {
    let page = from_value(page).expect("a page");
    heard.hear(News::Frame(LINE, page), cx);
    Seen::draw(cx);
}

fn shows(seen: &Seen, id: impl Into<gpui_kit::ElementId>, cx: &mut TestAppContext) -> bool {
    let id = id.into();
    cx.update_window(seen.main, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .expect("the window stays open")
}

fn click(seen: &Seen, id: &'static str, cx: &mut TestAppContext) {
    cx.update_window(seen.main, |_, window, cx| {
        for _ in 0..40 {
            window.render_frame(cx);
            let view = window.find("task-details").bounds();
            if window.find(id).bounds().bottom() <= view.bottom() {
                break;
            }
            let down = ScrollDelta::Pixels(point(px(0.), px(-80.)));
            window.scroll("task-details", down, cx);
        }
        window.click(id, cx);
    })
    .expect("the window stays open");
    Seen::draw(cx);
}

#[gpui_kit::test]
async fn comments_come_in_parts_and_one_that_is_far_is_fetched(cx: &mut TestAppContext) {
    let seen = Seen::open(cx).await;
    let heard = &seen.heard;
    reach(heard, &[], cx);
    heard.hear(News::Frame(LINE, talked(6, 3)), cx);
    seen.act(cx, |shell, window, cx| {
        shell.open_task(TASK, true, window, cx);
    });
    assert!(shows(&seen, "rest-to-come", cx), "it says that they come");
    let asked = loads(heard, cx);
    let first = asked.iter().find_map(|(request, load)| match load {
        Load::Comments { task, before: None } if task.get() == TASK.0 => Some(*request),
        _ => None,
    });
    let first = first.unwrap_or_else(|| panic!("{asked:?}"));
    let page = json!({ "frame": "page", "request": first, "at": 7,
        "records": [comment(3)], "comments": { "task": TASK.0, "from": 3 } });
    answer(heard, page, cx);
    assert!(shows(&seen, ("comment", 503_u64), cx));
    assert!(!shows(&seen, "rest-to-come", cx));
    assert!(shows(&seen, "earlier-comments", cx));

    // Such as from the search. The panel loads until it is there.
    seen.act(cx, |shell, window, cx| {
        shell.visit_source(InboxSource::Comment(TASK, CommentId(501)), window, cx);
    });
    let asked = loads(heard, cx);
    let earlier = asked.iter().find_map(|(request, load)| match load {
        Load::Comments {
            before: Some(before),
            ..
        } if before.0 == 3 => Some(*request),
        _ => None,
    });
    let earlier = earlier.unwrap_or_else(|| panic!("{asked:?}"));
    let page = json!({ "frame": "page", "request": earlier, "at": 7,
        "records": [comment(1), comment(2)], "comments": { "task": TASK.0, "from": 1 } });
    answer(heard, page, cx);
    assert!(shows(&seen, ("comment", 501_u64), cx));
    assert!(!shows(&seen, "earlier-comments", cx));
}

#[gpui_kit::test]
async fn the_past_is_asked_for_when_it_is_opened(cx: &mut TestAppContext) {
    let seen = Seen::open(cx).await;
    let heard = &seen.heard;
    reach(heard, &[], cx);
    seen.act(cx, |shell, window, cx| {
        shell.open_task(TASK, true, window, cx);
    });
    let is_past = |load: &Load| matches!(load, Load::History { .. });
    assert!(!loads(heard, cx).iter().any(|(_, load)| is_past(load)));
    click(&seen, "toggle-history", cx);
    assert!(shows(&seen, "rest-to-come", cx));
    let asked = loads(heard, cx);
    let (request, _) = asked.iter().find(|(_, load)| is_past(load)).expect("asked");
    let entry = |number| {
        json!({ "task": TASK.0, "number": number, "by": 2, "at": 1_798_260_612_846_u64,
            "what": { "what": "created" } })
    };
    let entries: Vec<_> = (11..=60_u32).rev().map(entry).collect();
    let page = json!({ "frame": "page", "request": request, "at": 6, "count": 60,
        "changes": entries });
    answer(heard, page, cx);
    assert!(!shows(&seen, "rest-to-come", cx));
    assert!(shows(&seen, "more-history", cx));
}

#[gpui_kit::test]
async fn an_older_server_shows_no_comments_files_or_past(cx: &mut TestAppContext) {
    let seen = Seen::open(cx).await;
    let missing = [
        Capability::Comments,
        Capability::TaskFiles,
        Capability::TaskHistory,
    ];
    reach(&seen.heard, &missing, cx);
    seen.act(cx, |shell, window, cx| {
        shell.open_task(TASK, true, window, cx);
    });
    let parts = ["task-comments", "task-files", "task-history"];
    for part in parts {
        assert!(!shows(&seen, part, cx), "{part}");
    }
    reach(&seen.heard, &[], cx);
    Seen::draw(cx);
    for part in parts {
        assert!(shows(&seen, part, cx), "{part}");
    }
}

#[gpui_kit::test]
async fn what_only_the_server_can_list_is_asked_for_where_it_is_shown(cx: &mut TestAppContext) {
    let seen = Seen::open(cx).await;
    let heard = &seen.heard;
    reach(heard, &[], cx);
    seen.act(cx, |shell, window, cx| {
        shell.open_tasks(Scope::Project(ProjectId(1)), window, cx);
        let tasks = shell.tasks().expect("a page").clone();
        tasks.update(cx, |tasks, cx| tasks.set_layout(Layout::Overview, cx));
    });
    let asked = loads(heard, cx);
    let is_latest = |load: &Load| matches!(load, Load::LatestChanges { .. });
    assert!(asked.iter().any(|(_, it)| is_latest(it)), "{asked:?}");
    seen.act(cx, |shell, window, cx| {
        shell.open_conversation(GENERAL, window, cx);
        shell.show_tab(ChatTab::Tasks, window, cx);
    });
    let asked = loads(heard, cx);
    let is_list = |load: &Load| matches!(load, Load::TasksIn { .. });
    assert!(asked.iter().any(|(_, it)| is_list(it)), "{asked:?}");
}

#[gpui_kit::test]
async fn a_comment_that_waits_says_so(cx: &mut TestAppContext) {
    let seen = Seen::open(cx).await;
    let heard = &seen.heard;
    reach(heard, &[], cx);
    seen.act(cx, |shell, window, cx| {
        shell.open_task(TASK, true, window, cx);
    });
    heard.hear(News::Closed(LINE, Failure::Unreachable), cx);
    let id = heard.workspace.update(cx, |data, cx| {
        assert!(data.comment(TASK, "Sudah saya cek"));
        cx.notify();
        data.task(TASK).expect("it").comments[0].id
    });
    Seen::draw(cx);
    assert!(shows(&seen, ("comment", id.0), cx));
    let line = ("comment-waits", id.0);
    assert!(shows(&seen, line, cx));
    let role = cx.update_window(seen.main, |_, window, _| window.find(line).role());
    let role = role.expect("the window stays open");
    assert_eq!(role, Some(Role::Status), "a screen reader skips it");
}
