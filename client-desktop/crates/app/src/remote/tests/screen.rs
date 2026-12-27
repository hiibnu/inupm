//! What someone looks at while the server takes it away.

use gpui_kit::{
    AnyWindowHandle, Bounds, Point, WindowBounds, WindowOptions, px, size, test::TestWindowExt,
};
use inupm_domain::TaskId;

use super::*;
use crate::{Shell, Subject};

const SECRET: ConversationId = ConversationId(2);
pub(super) const PROJECT: u64 = 1;
pub(super) const TASK: TaskId = TaskId(70);

pub(super) struct Seen {
    pub heard: Heard,
    pub shell: Entity<Shell>,
    pub main: AnyWindowHandle,
}

/// In sight from now on: a channel with a message, and a project with a task.
pub(super) fn gained(from: u64) -> ServerFrame {
    let mut words = message(60)[0].clone();
    words["conversation"] = json!(SECRET.0);
    let frame = json!({
        "frame": "delivery", "from": from, "to": from + 1,
        "gained": [
            { "scope": "conversation", "id": SECRET.0, "records": [{
                "record": "conversation", "id": SECRET.0, "kind": "channel",
                "name": "rahasia", "description": "", "members": [1, 2],
                "managers": [2], "posting": "everyone", "is_private": true,
                "is_archived": false,
            }, words] },
            { "scope": "project", "id": PROJECT, "records": [{
                "record": "project", "id": PROJECT, "name": "Gudang", "prefix": "GD",
                "is_private": false, "is_archived": false,
                "stages": [{ "id": 10, "kind": "not_started" }],
            }, {
                "record": "task", "id": TASK.0, "project": PROJECT, "number": 1,
                "title": "Hitung stok", "description": "", "stage": 10,
                "priority": "normal", "owner": 1, "dates": {}, "rank": 0,
                "created_by": 2, "created_at": 1_798_260_612_846_u64,
            }] },
        ],
    });
    from_value(frame).expect("a delivery")
}

fn lost(from: u64) -> ServerFrame {
    let frame = json!({
        "frame": "delivery", "from": from, "to": from + 1,
        "lost": [
            { "scope": "conversation", "id": SECRET.0 },
            { "scope": "project", "id": PROJECT },
        ],
    });
    from_value(frame).expect("a delivery")
}

impl Seen {
    pub async fn open(cx: &mut TestAppContext) -> Self {
        cx.update(crate::init);
        let heard = Heard::online(cx);
        let (workspace, remote) = (heard.workspace.clone(), heard.remote.clone());
        let (main, shell) = cx
            .update(|cx| {
                cx.set_global(Current(remote));
                let bounds = Bounds::new(Point::default(), size(px(1440.), px(900.)));
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..WindowOptions::default()
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| Shell::new(workspace, window, cx))
                })
            })
            .await
            .expect("a window");
        let seen = Self { heard, shell, main };
        seen.heard.hear(News::Frame(LINE, gained(5)), cx);
        Self::draw(cx);
        seen
    }

    pub fn act(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut Shell, &mut gpui_kit::Window, &mut Context<Shell>),
    ) {
        cx.update_window(self.main, |_, window, cx| {
            self.shell.update(cx, |shell, cx| act(shell, window, cx));
        })
        .expect("the window stays open");
        Self::draw(cx);
    }

    /// Every window, until nothing moves.
    pub fn draw(cx: &mut TestAppContext) {
        for _ in 0..4 {
            cx.run_until_parked();
            for window in cx.update(|cx| cx.windows()) {
                // An error means that it closed.
                _ = cx.update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.simulate_next_frame(cx);
                });
            }
            cx.executor().advance_clock(Duration::from_millis(250));
        }
        cx.run_until_parked();
    }

    pub fn here(&self, cx: &mut TestAppContext) -> ConversationId {
        self.shell
            .read_with(cx, |shell, cx| shell.active_chat().read(cx).conversation())
    }
}

#[gpui_kit::test]
async fn a_lost_channel_and_its_panels_leave_the_screen(cx: &mut TestAppContext) {
    let seen = Seen::open(cx).await;
    seen.act(cx, |shell, window, cx| {
        shell.open_conversation(SECRET, window, cx);
        shell.open_task(TASK, true, window, cx);
    });
    assert_eq!(seen.here(cx), SECRET);
    seen.heard.hear(News::Frame(LINE, lost(6)), cx);
    Seen::draw(cx);
    assert_eq!(seen.here(cx), GENERAL);
    seen.shell.read_with(cx, |shell, cx| {
        assert_eq!(shell.shown_task(cx), None);
    });
    // It comes back whole, and nothing was sent about it meanwhile.
    seen.heard.hear(News::Frame(LINE, gained(7)), cx);
    Seen::draw(cx);
    seen.act(cx, |shell, window, cx| {
        shell.open_conversation(SECRET, window, cx);
        shell.open_beside(GENERAL, window, cx);
    });
    seen.heard.hear(News::Frame(LINE, lost(8)), cx);
    Seen::draw(cx);
    assert_eq!(seen.here(cx), GENERAL);
    let waiting = |remote: &Remote, _: &App| remote.replica.as_ref().expect("a copy").waiting();
    assert_eq!(seen.heard.remote.read_with(cx, waiting), 0);
}

#[gpui_kit::test]
async fn windows_of_their_own_outlive_what_they_show(cx: &mut TestAppContext) {
    let seen = Seen::open(cx).await;
    seen.act(cx, |shell, window, cx| {
        shell.open_apart(Subject::Conversation(SECRET), window, cx);
        shell.open_apart(Subject::Task(TASK), window, cx);
    });
    assert_eq!(cx.update(|cx| cx.windows().len()), 3);
    seen.heard.hear(News::Frame(LINE, lost(6)), cx);
    Seen::draw(cx);
    seen.heard.hear(News::Frame(LINE, gained(7)), cx);
    Seen::draw(cx);
    // Then the whole workspace goes, and with it whatever was open in it.
    let session = json!({
        "memberships": [{ "workspace": COMPANY, "member": 2, "name": "Rakit" }],
    });
    let session = from_value(session).expect("a session");
    seen.heard.hear(News::Session(Ok(session)), cx);
    Seen::draw(cx);
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    cx.update_window(seen.main, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("server-waiting").is_some());
    })
    .expect("the window stays open");
    seen.heard.workspace.read_with(cx, |data, _| {
        assert!(data.members().is_empty(), "nothing of it is left");
    });
}

#[gpui_kit::test]
async fn three_idle_windows_paint_nothing(cx: &mut TestAppContext) {
    let seen = Seen::open(cx).await;
    seen.act(cx, |shell, window, cx| {
        shell.open_apart(Subject::Conversation(SECRET), window, cx);
        shell.open_apart(Subject::Task(TASK), window, cx);
    });
    Seen::draw(cx);
    let paints = Rc::new(RefCell::new(0));
    let counted = Rc::clone(&paints);
    cx.update(|cx| {
        cx.observe(&seen.shell, move |_, _| *counted.borrow_mut() += 1)
            .detach();
    });
    *seen.heard.changes.borrow_mut() = 0;
    // Something out of sight moves only the number on.
    seen.heard
        .hear(News::Frame(LINE, delivery(6, 9, &json!([]))), cx);
    cx.executor().advance_clock(Duration::from_secs(20));
    cx.run_until_parked();
    assert_eq!(*seen.heard.changes.borrow(), 0);
    assert_eq!(*paints.borrow(), 0);
}
