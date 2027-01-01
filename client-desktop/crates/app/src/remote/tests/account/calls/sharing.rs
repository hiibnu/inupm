//! The question what to share, on a system without a picker of its own.

use gpui_kit::{SharedString, component::IndexPath};
use inupm_media::SourceKind;
use inupm_ui::text_with;

use super::*;
use crate::{calls::ask_source, remote::calls::GONE};

const LOOKING: Duration = Duration::from_secs(1);
const DIALOG: &str = "dialog-content";

type Chosen = Rc<RefCell<Vec<&'static str>>>;

impl Run<'_> {
    /// The dialog with what a made-up system has.
    fn ask_what(&mut self, found: Vec<(SourceKind, &'static str, &'static str)>) -> Chosen {
        let chosen = Chosen::default();
        let told = Rc::clone(&chosen);
        self.act(|window, cx| {
            let looking = cx.background_executor().timer(LOOKING);
            let found = found.into_iter();
            let found = found.map(|(kind, title, id)| (kind, title.to_owned(), id));
            let found = async move {
                looking.await;
                found.collect()
            };
            let pick = move |id, _: &mut Window, _: &mut App| told.borrow_mut().push(id);
            ask_source(found, pick, window, cx);
        });
        self.act(Window::simulate_next_frame);
        chosen
    }

    fn is_asked(&mut self) -> bool {
        self.act(WindowExt::has_active_dialog)
    }

    fn row(&mut self, group: usize, row: usize) -> String {
        let ix = IndexPath::new(row).section(group);
        self.label(SharedString::from(format!("list-item-{ix}")))
    }
}

#[gpui_kit::test]
async fn a_row_is_the_answer(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-sources"), FakeServer::start());
    let (mut run, _) = sit_down(cx, &folder, &server).await;
    run.talk();
    let focus = run.act(|window, cx| window.focused(cx));
    let long = "Rencana\npeluncuran ".repeat(20);
    let long: &'static str = long.leak();
    let some = || {
        vec![
            (SourceKind::Window, long, "long"),
            (SourceKind::Screen, "", "first"),
            (SourceKind::Window, " ", "unnamed"),
            (SourceKind::Screen, "", "second"),
        ]
    };

    // Nothing to pick yet, and Enter picks nothing.
    let chosen = run.ask_what(some());
    assert_eq!(run.label("no-sources"), *text("call.looking_for_sources"));
    run.press("enter");
    assert!(run.is_asked());
    run.pass(LOOKING);
    assert!(!run.is_shown("no-sources"));
    let second = text_with("call.screen_number", "number", "2");
    assert_eq!(run.row(0, 1), *second);
    let unnamed = text_with("call.window_number", "number", "2");
    assert_eq!(run.row(1, 1), *unnamed);
    // The whole title is said, and only cut on the screen.
    assert_eq!(run.row(1, 0), long.replace('\n', " ").trim());
    let (list, row) = run.act(|window, _| {
        let list = window.try_find(DIALOG).expect("a dialog").bounds();
        let row = window.try_find(("share-window", 0_usize)).expect("a row");
        (list, row.bounds())
    });
    assert!(row.left() >= list.left() && row.right() <= list.right());

    // The arrows go through both groups.
    run.press("enter");
    assert!(run.is_asked(), "no row is active yet");
    for _ in 0..3 {
        run.press("down");
    }
    run.press("enter");
    assert_eq!(*chosen.borrow(), ["long"]);
    assert!(!run.is_asked());
    assert_eq!(run.act(|window, cx| window.focused(cx)), focus);

    let chosen = run.ask_what(some());
    run.pass(LOOKING);
    run.click(("share-screen", 1_usize));
    assert_eq!(*chosen.borrow(), ["second"]);
    assert!(!run.is_asked());

    // Escape is no answer, also while it still looks.
    for wait in [Duration::ZERO, LOOKING] {
        let chosen = run.ask_what(some());
        run.pass(wait);
        run.press("escape");
        assert!(!run.is_asked());
        assert_eq!(run.act(|window, cx| window.focused(cx)), focus);
        run.pass(LOOKING);
        assert!(chosen.borrow().is_empty());
    }

    run.ask_what(Vec::new());
    run.pass(LOOKING);
    assert_eq!(run.label("no-sources"), *text("call.no_sources"));
}

#[gpui_kit::test]
async fn the_question_ends_with_its_call(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-question"), FakeServer::start());
    let (mut run, _) = sit_down(cx, &folder, &server).await;
    assert_eq!(run.cx.active_idle_sleep_preventions(), 0);
    let seat = run.talk();
    assert_eq!(run.cx.active_idle_sleep_preventions(), 1);
    run.hear(seat, Fact::Line(Line::Connected));
    run.click("call-share");
    assert!(run.is_asked());
    run.hear(seat, Fact::People(vec![person(seat)]));
    assert!(run.is_asked(), "the call goes on");

    run.hear(seat, Fact::Line(Line::Ended(End::Lost)));
    run.settle();
    assert!(!run.is_asked());
    assert_eq!(run.cx.active_idle_sleep_preventions(), 0);
}

#[gpui_kit::test]
async fn a_source_that_is_gone_is_said_for_a_while(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("call-gone"), FakeServer::start());
    let (mut run, _) = sit_down(cx, &folder, &server).await;
    let seat = run.talk();
    run.hear(seat, Fact::Line(Line::Connected));
    run.hear(seat, Fact::People(vec![person(seat)]));
    let gone = text(trouble_words(Trouble::ScreenGone));
    let refused = text(trouble_words(Trouble::CameraRefused));
    run.hear(seat, Fact::Trouble(Trouble::CameraRefused));

    // Each failure is said for its whole time, and nothing else is taken away.
    run.hear(seat, Fact::Trouble(Trouble::ScreenGone));
    run.pass(GONE / 2);
    run.hear(seat, Fact::Trouble(Trouble::ScreenGone));
    run.pass(GONE / 2);
    assert!(run.label("call-state").contains(&*gone));
    run.pass(GONE / 2);
    assert_eq!(run.label("call-state"), *refused);

    // Whoever chooses again is past it.
    run.hear(seat, Fact::Trouble(Trouble::ScreenGone));
    run.click("call-share");
    assert!(run.is_asked());
    run.press("escape");
    assert_eq!(run.label("call-state"), *refused);
}
