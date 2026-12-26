use std::{cell::Cell, rc::Rc, time::Duration};

use gpui_kit::{
    AppContext, Context, Entity, TestAppContext, Window, WindowOptions, test::TestWindowExt,
};
use inupm_domain::{GoogleProblem, GoogleReply, mock};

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

#[gpui_kit::test]
async fn only_an_answer_that_someone_waits_for_counts(cx: &mut TestAppContext) {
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
    let act = |cx: &mut TestAppContext,
               act: &dyn Fn(&mut SignIn, &mut Window, &mut Context<SignIn>)| {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |view, cx| act(view, window, cx));
            window.render_frame(cx);
        })
        .expect("the window stays open");
        cx.run_until_parked();
    };
    let state = |cx: &mut TestAppContext| {
        view.read_with(cx, |view, _| {
            (view.step, view.who.is_some(), view.google_problem)
        })
    };
    let account = || GoogleReply::Account {
        email: "baru@contoh.example".into(),
        name: "Raka".into(),
    };
    act(cx, &|view, window, cx| view.ask_google(window, cx));
    let first = view
        .read_with(cx, |view, _| view.google.clone())
        .expect("a question");
    // Waiting costs nothing.
    assert_eq!(changes_in_a_minute(&view, cx), 0);
    act(cx, &|view, window, cx| view.go_back(window, cx));
    for reply in [account(), GoogleReply::Cancelled] {
        let late = first.answer(reply);
        act(cx, &|view, window, cx| view.hear_google(&late, window, cx));
        assert_eq!(state(cx), (Step::Email, false, None));
    }
    // Nor does it answer the next question.
    act(cx, &|view, window, cx| view.ask_google(window, cx));
    let late = first.answer(account());
    act(cx, &|view, window, cx| view.hear_google(&late, window, cx));
    assert_eq!(state(cx), (Step::Google, false, None));

    let second = view
        .read_with(cx, |view, _| view.google.clone())
        .expect("a question");
    let failed = second.answer(GoogleReply::Failed);
    act(cx, &|view, window, cx| {
        view.hear_google(&failed, window, cx);
    });
    assert_eq!(state(cx), (Step::Email, false, Some(GoogleProblem::Failed)));

    act(cx, &|view, window, cx| view.ask_google(window, cx));
    let third = view
        .read_with(cx, |view, _| view.google.clone())
        .expect("a question");
    let answer = third.answer(account());
    act(cx, &|view, window, cx| {
        view.hear_google(&answer, window, cx);
    });
    assert_eq!(state(cx), (Step::Profile, true, None));
}
