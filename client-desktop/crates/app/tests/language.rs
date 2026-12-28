//! Apart from the other interface tests, because the language and the time
//! format belong to the process and would change under their feet.

use gpui_kit::{
    AppContext, TestAppContext, WindowOptions,
    test::{TestQueryExt, TestWindowExt},
};
use inupm::Shell;
use inupm_domain::{Moment, mock};
use inupm_ui::{Clock, Locale, Preferences, cmd, moment_label, text};

#[gpui_kit::test]
async fn language_and_time_follow_the_settings(cx: &mut TestAppContext) {
    cx.update(inupm::init);
    let workspace = cx.new(|_| mock::workspace());
    let (window, _) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| Shell::new(workspace, window, cx))
            })
        })
        .await
        .expect("open the test window");
    // Leaves a message open for a change.
    for step in ["Halo", "enter", "up"] {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            if step == "Halo" {
                window.input(step, cx);
            } else {
                window.press(step, cx);
            }
        })
        .expect("the window stays open");
        cx.run_until_parked();
    }
    let field_label = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label(&text("chat.edit_label")).is_some()
        })
        .expect("the window stays open")
    };
    let evening = Moment::new(0, 21, 5);
    let set = |cx: &mut TestAppContext, locale, clock| {
        cx.update(|cx| {
            Preferences::change(cx, |preferences| {
                preferences.locale = locale;
                preferences.clock = clock;
            });
        });
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("the window stays open");
    };

    assert_eq!(moment_label(evening), "21.05");
    let settings = text("nav.settings");
    assert!(field_label(cx));
    set(cx, Locale::English, Clock::Hours24);
    assert!(field_label(cx), "an open change keeps the old language");
    assert_ne!(text("nav.settings"), settings);
    assert_eq!(moment_label(evening), "21:05");
    set(cx, Locale::English, Clock::Hours12);
    assert_eq!(moment_label(evening), "9:05 PM");
    assert_eq!(moment_label(Moment::new(0, 0, 30)), "12:30 AM");
    set(cx, Locale::Indonesian, Clock::Hours24);
    assert_eq!(text("nav.settings"), settings);

    // A page that is already open changes its words as well.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press(cmd!("shift-l"), cx);
    })
    .expect("the window stays open");
    cx.run_until_parked();
    set(cx, Locale::English, Clock::Hours24);
    cx.run_until_parked();
    let label = cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let button = window.find("create-channel");
        button.label().map(str::to_owned)
    });
    let label = label.expect("the window stays open");
    assert_eq!(label.as_deref(), Some("Create channel…"));
}
