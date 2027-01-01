//! What a design review found: cut words, cut cards, and crowded dialogs.

use std::{fs, path::Path, time::Duration};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Pixels, Point, TestAppContext, Window, WindowBounds,
    WindowOptions, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::mock;
use inupm_ui::cmd;

struct TestApp<'a> {
    window: AnyWindowHandle,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| mock::workspace());
        let (window, _) = cx
            .update(|cx| {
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
            .expect("open the test window");
        Self { window, cx }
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

    /// Presses a key and lets what enters reach its place.
    fn press(&mut self, key: &str) {
        self.step(|window, cx| window.press(key, cx));
        for _ in 0..4 {
            self.step(Window::simulate_next_frame);
            self.cx.executor().advance_clock(Duration::from_millis(250));
            self.cx.run_until_parked();
        }
    }

    fn bounds(&mut self, id: &'static str) -> Bounds<Pixels> {
        self.step(|window, _| window.find(id).bounds())
    }
}

/// Words that do not fit go to a line that is out of sight.
#[gpui_kit::test]
async fn a_hint_shows_whole_or_not_at_all(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let (hint, send) = (app.bounds("composer-hint"), app.bounds("send"));
    assert!((hint.center().y - send.center().y).abs() < px(4.));
    assert!(hint.right() <= send.left());

    app.press(cmd!("shift-t"));
    app.press("enter");
    let (hint, send) = (app.bounds("composer-hint"), app.bounds("send"));
    // The panel is too narrow for it.
    assert!(hint.top() - send.center().y >= px(10.), "{hint:?} {send:?}");
}

#[gpui_kit::test]
async fn a_dialog_leaves_room_below_its_title(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("n"));
    let content = app.bounds("dialog-content");
    // On Windows the title bar has a button of this name too, above the dialog.
    let close = app.step(|window, _| window.find_all("close").pop());
    let close = close.expect("a button to close").bounds();
    assert!(
        content.top() - close.top() >= px(42.),
        "{close:?} {content:?}"
    );
}

#[gpui_kit::test]
async fn the_message_to_forward_shows_its_file(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    for _ in 0..5 {
        app.press("shift-tab");
    }
    app.press("f");
    // A sender, a text, and a file are taller than the nine rem it once had.
    assert!(app.bounds("parcel").size.height > px(144.));
}

/// Without the mark a title seems to end in the middle of a word.
#[test]
fn every_shortened_title_says_so() {
    fn check(folder: &Path) {
        for entry in fs::read_dir(folder).expect("the folder exists") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                check(&path);
            } else if path.extension().is_some_and(|it| it == "rs") {
                let source = fs::read_to_string(&path).expect("a source file");
                for part in source.split(".line_clamp(").skip(1) {
                    let after = part.split_once(')').map_or("", |it| it.1).trim_start();
                    assert!(after.starts_with(".text_ellipsis()"), "{}", path.display());
                }
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent();
    let crates = crates.expect("the crates have a folder");
    for entry in fs::read_dir(crates).expect("the folder exists") {
        let sources = entry.expect("a crate").path().join("src");
        if sources.is_dir() {
            check(&sources);
        }
    }
}
