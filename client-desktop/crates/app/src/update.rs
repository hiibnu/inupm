//! Newer versions of the application. It looks for one by itself, and what it found takes
//! its place when it ends, because nothing may change under a program that runs.

mod place;
mod release;

use std::{io, path::PathBuf, sync::Arc, time::Duration};

use gpui_kit::{
    AnyView, App, AppContext, Context, Entity, Global, IntoElement, Render, SharedString, Styled,
    Subscription, Window,
    component::{ActiveTheme, Disableable, WindowExt, button::Button},
};
use inupm_settings::{row, rows};
use inupm_ui::{notice, text};

pub use release::Releases;

use crate::shell::with_main;

/// The start of the application comes first.
const FIRST: Duration = Duration::from_mins(1);
const PAUSE: Duration = Duration::from_hours(6);

/// Why a newer version is not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateProblem {
    Unreachable,
    /// It is not whole, or nobody can tell whom it is from.
    Broken,
    /// There is one, but the application may not replace itself where it is.
    NoPlace,
}

/// Where newer versions come from.
pub trait Updater: Send + Sync {
    /// Brings a newer version to this computer, if there is one. This takes long.
    fn fetch(&self) -> Result<bool, UpdateProblem>;
    /// Puts what came last in the place of this copy. This is quick.
    fn install(&self) -> io::Result<()>;
    /// What to start after that.
    fn program(&self) -> Option<PathBuf>;
    /// Where people find it themselves.
    fn page(&self) -> String;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Quiet,
    Looking,
    Latest,
    Ready,
    Stuck(UpdateProblem),
}

impl State {
    /// Whether looking again changes nothing until someone did something. What is broken
    /// is large, and would come again and again.
    fn is_settled(self) -> bool {
        matches!(
            self,
            Self::Ready | Self::Stuck(UpdateProblem::Broken | UpdateProblem::NoPlace)
        )
    }
}

struct Updates {
    updater: Arc<dyn Updater>,
    state: State,
}

/// Tests and builds that nobody released leave it out.
struct Known(Entity<Updates>);

impl Global for Known {}

/// Looks for newer versions from now on. Call once at startup.
pub fn let_it_update(cx: &mut App, updater: Arc<dyn Updater>) {
    let updates = cx.new(|_| Updates {
        updater,
        state: State::Quiet,
    });
    let known = updates.downgrade();
    cx.spawn(async move |cx| {
        let mut pause = FIRST;
        loop {
            cx.background_executor().timer(pause).await;
            pause = PAUSE;
            let is_over = known.update(cx, |this, cx| {
                if !this.state.is_settled() {
                    this.look(cx);
                }
                // Someone may look by hand, and change any other state.
                this.state == State::Ready
            });
            // An error means that the application ends.
            if is_over.unwrap_or(true) {
                return;
            }
        }
    })
    .detach();
    cx.on_app_quit(|cx| {
        if let Some(updates) = known_updates(cx).map(|it| it.read(cx))
            && updates.state == State::Ready
            && let Err(error) = updates.updater.install()
        {
            eprintln!(
                "{}: the new version is not in place: {error}",
                crate::APP_NAME
            );
        }
        async {}
    })
    .detach();
    cx.set_global(Known(updates));
}

fn known_updates(cx: &App) -> Option<Entity<Updates>> {
    cx.try_global::<Known>().map(|it| it.0.clone())
}

/// Looks at once, because this version is of no use any more.
pub fn look_for_update(cx: &mut App) {
    if let Some(updates) = known_updates(cx) {
        updates.update(cx, Updates::look);
    }
}

/// Says it again after the notices of the main window went away.
pub fn tell_again(cx: &mut App) {
    if let Some(updates) = known_updates(cx) {
        updates.update(cx, |updates, cx| updates.tell(cx));
    }
}

/// What people see of the version. The number of the build tells two releases apart.
pub fn version() -> SharedString {
    let version = env!("CARGO_PKG_VERSION");
    match option_env!("INUPM_BUILD").filter(|it| !it.is_empty()) {
        Some(build) => format!("{version} ({build})").into(),
        None => version.into(),
    }
}

impl Updates {
    fn look(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, State::Looking | State::Ready) {
            return;
        }
        let before = self.state;
        self.state = State::Looking;
        let updater = self.updater.clone();
        let fetching = cx.background_spawn(async move { updater.fetch() });
        cx.spawn(async move |this, cx| {
            let found = fetching.await;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                this.state = match found {
                    Ok(true) => State::Ready,
                    Ok(false) => State::Latest,
                    Err(problem) => State::Stuck(problem),
                };
                if this.state != before {
                    this.tell(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Only what someone can do something about.
    fn tell(&self, cx: &mut Context<Self>) {
        let words = match self.state {
            State::Ready => "settings.update_ready",
            State::Stuck(UpdateProblem::NoPlace) => "settings.update_no_place",
            _ => return,
        };
        // The window may show this right now.
        cx.defer(move |cx| {
            with_main(cx, |window, cx| {
                struct Newer;
                let told = notice(move || text(words)).id::<Newer>();
                let told = told.action(|_, _, cx| button("update-notice", cx));
                window.push_notification(told.autohide(false), cx);
            });
        });
    }

    fn restart(&self, cx: &mut App) {
        if let Some(program) = self.updater.program() {
            cx.set_restart_path(program);
        }
        cx.restart();
    }
}

/// The next step, whatever it is now.
fn button(id: &'static str, cx: &App) -> Button {
    let updates = known_updates(cx);
    let state = updates.map_or(State::Quiet, |it| it.read(cx).state);
    let label = match state {
        State::Ready => "settings.update_restart",
        State::Stuck(UpdateProblem::NoPlace) => "settings.update_page",
        _ => "settings.update_check",
    };
    Button::new(id)
        .outline()
        .border_color(cx.theme().border)
        .label(text(label))
        .disabled(state == State::Looking)
        .on_click(move |_, _, cx| {
            let Some(updates) = known_updates(cx) else {
                return;
            };
            match state {
                State::Ready => updates.update(cx, |updates, cx| updates.restart(cx)),
                State::Stuck(UpdateProblem::NoPlace) => {
                    let page = updates.read(cx).updater.page();
                    cx.open_url(&page);
                }
                _ => updates.update(cx, Updates::look),
            }
        })
}

/// The part of the settings about it.
pub struct UpdateManager {
    updates: Entity<Updates>,
    _changes: Subscription,
}

impl UpdateManager {
    /// `None` where nobody releases newer versions.
    pub fn view(cx: &mut App) -> Option<AnyView> {
        let updates = known_updates(cx)?;
        let view = cx.new(|cx| Self {
            _changes: cx.observe(&updates, |_, _, cx| cx.notify()),
            updates,
        });
        Some(view.into())
    }
}

impl Render for UpdateManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hint = match self.updates.read(cx).state {
            State::Quiet => "settings.update_hint",
            State::Looking => "settings.update_looking",
            State::Latest => "settings.update_latest",
            State::Ready => "settings.update_ready",
            State::Stuck(UpdateProblem::Unreachable) => "settings.update_unreachable",
            State::Stuck(UpdateProblem::Broken) => "settings.update_broken",
            State::Stuck(UpdateProblem::NoPlace) => "settings.update_no_place",
        };
        let button = button("update", cx);
        rows(
            [row(text("settings.update"), Some(text(hint)), button, cx)],
            cx,
        )
    }
}
