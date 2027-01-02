//! Newer versions of the application: what people see of them, and when one takes the
//! place of this one.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::{
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use common::TestApp;
use gpui_kit::TestAppContext;
use inupm::{UpdateProblem, Updater};
use inupm_domain::WorkspaceId;
use inupm_settings::Section;

/// Plays the releases, from the last answer to the first.
struct Releases {
    answers: Mutex<Vec<Result<bool, UpdateProblem>>>,
    installed: AtomicUsize,
}

impl Releases {
    fn new<const N: usize>(answers: [Result<bool, UpdateProblem>; N]) -> Arc<Self> {
        Arc::new(Self {
            answers: Mutex::new(answers.into_iter().rev().collect()),
            installed: AtomicUsize::new(0),
        })
    }

    fn left(&self) -> usize {
        self.answers.lock().expect("whole").len()
    }

    fn installed(&self) -> usize {
        self.installed.load(Ordering::Relaxed)
    }
}

impl Updater for Releases {
    fn fetch(&self) -> Result<bool, UpdateProblem> {
        let answer = self.answers.lock().expect("whole").pop();
        answer.expect("nobody should look again")
    }

    fn install(&self) -> io::Result<()> {
        self.installed.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn program(&self) -> Option<PathBuf> {
        None
    }

    fn page(&self) -> String {
        "https://example.com/releases".into()
    }
}

impl<'a> TestApp<'a> {
    async fn with_releases(cx: &'a mut TestAppContext, releases: &Arc<Releases>) -> Self {
        let app = Self::open(cx).await;
        let releases = releases.clone();
        app.cx.update(|cx| inupm::let_it_update(cx, releases));
        app
    }

    fn wait(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.settle();
    }

    fn open_system(&mut self) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_settings(Some(Section::System), window, cx);
            });
        });
        self.settle();
    }
}

#[gpui_kit::test]
async fn a_newer_version_waits_until_the_application_ends(cx: &mut TestAppContext) {
    let releases = Releases::new([Err(UpdateProblem::Unreachable), Ok(true)]);
    let mut app = TestApp::with_releases(cx, &releases).await;
    // The start comes first, and what nobody can change is not worth a word.
    assert_eq!(releases.left(), 2);
    app.wait(Duration::from_mins(1));
    assert_eq!(releases.left(), 1);
    assert!(!app.is_shown("update-notice"));
    app.wait(Duration::from_hours(6));
    assert!(app.is_shown("update-notice"));
    assert_eq!(releases.installed(), 0);
    app.cx.quit();
    assert_eq!(releases.installed(), 1);
}

#[gpui_kit::test]
async fn someone_can_look_for_it_in_the_settings(cx: &mut TestAppContext) {
    let releases = Releases::new([Ok(false), Err(UpdateProblem::NoPlace)]);
    let mut app = TestApp::with_releases(cx, &releases).await;
    app.open_system();
    app.click("update");
    app.settle();
    assert_eq!(releases.left(), 1);
    app.click("update");
    app.settle();
    assert_eq!(releases.left(), 0);
    // It is not lost with the workspace that it was told in.
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.switch_workspace(WorkspaceId(1), window, cx);
        });
    });
    app.settle();
    // From here on only a person can go on, on the page of the releases.
    app.click("update-notice");
    assert_eq!(
        app.cx.opened_url().as_deref(),
        Some("https://example.com/releases")
    );
    app.cx.quit();
    assert_eq!(releases.installed(), 0);
}

#[gpui_kit::test]
async fn a_build_that_nobody_released_does_not_look(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_system();
    assert!(app.is_shown("enter-sends") && !app.is_shown("update"));
}
