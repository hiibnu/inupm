use std::{cell::Cell, rc::Rc, time::Duration};

use gpui_kit::{AppContext, Entity, TestAppContext, WindowOptions, test::TestWindowExt};
use inupm_domain::mock;

use super::{SignIn, Step};

/// Lets a minute pass, and counts what asked to be painted again.
fn changes_in_a_minute(view: &Entity<SignIn>, cx: &mut TestAppContext) -> usize {
    let count = Rc::new(Cell::new(0));
    let code = view.read_with(cx, |view, _| view.code.clone());
    let watched = cx.update(|cx| {
        let (one, two) = (count.clone(), count.clone());
        [
            cx.observe(view, move |_, _| one.set(one.get() + 1)),
            cx.observe(&code, move |_, _| two.set(two.get() + 1)),
        ]
    });
    for _ in 0..240 {
        cx.executor().advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
    }
    drop(watched);
    count.get()
}

#[gpui_kit::test]
async fn nothing_paints_once_the_countdown_is_over(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let workspace = cx.new(|_| mock::first_start());
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| SignIn::new(workspace, window, cx))
            })
        })
        .await
        .expect("open the test window");
    let draw = |cx: &mut TestAppContext, keys: &str| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            if !keys.is_empty() {
                window.click(keys.to_owned(), cx);
            }
            window.render_frame(cx);
        })
        .expect("the window stays open");
        cx.run_until_parked();
    };
    draw(cx, "");
    assert_eq!(changes_in_a_minute(&view, cx), 0);
    draw(cx, "try-new");
    assert_eq!(view.read_with(cx, |view, _| view.step), Step::Code);
    // Once a second, and the caret until it rests.
    let changes = changes_in_a_minute(&view, cx);
    assert!((30..=60).contains(&changes), "{changes}");
    assert_eq!(changes_in_a_minute(&view, cx), 0);

    // Another code counts down again, but not behind another step.
    draw(cx, "send-again");
    draw(cx, "other-email");
    assert_eq!(view.read_with(cx, |view, _| view.step), Step::Email);
    let changes = changes_in_a_minute(&view, cx);
    assert_eq!(changes, 0);
}
