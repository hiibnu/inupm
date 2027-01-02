//! Whether the application opens with the computer, as the system says.

use std::{io, sync::Arc};

use gpui_kit::{
    AnyView, App, AppContext, Context, Global, IntoElement, Render, Subscription, Task, Window,
    component::{Disableable, switch::Switch},
};
use inupm_media::{Autostart, AutostartError};
use inupm_settings::{row, rows};
use inupm_ui::text;

/// What knows whether the application starts by itself. It may wait for the system.
pub trait Starter: Send + Sync {
    fn is_on(&self) -> io::Result<bool>;
    fn set(&self, is_on: bool) -> Result<(), AutostartError>;
}

impl Starter for Autostart {
    fn is_on(&self) -> io::Result<bool> {
        self.is_on()
    }

    fn set(&self, is_on: bool) -> Result<(), AutostartError> {
        self.set(is_on)
    }
}

/// Tests and scripts leave it out, so they never touch what starts on a computer.
struct Known(Arc<dyn Starter>);

impl Global for Known {}

/// Lets people choose whether the application starts by itself. Call once at startup.
pub fn let_it_start_itself(cx: &mut App, starter: Arc<dyn Starter>) {
    cx.set_global(Known(starter));
}

/// The part of the settings about it.
pub struct StartupManager {
    starter: Arc<dyn Starter>,
    /// `None` until the system has told.
    is_on: Option<bool>,
    problem: Option<&'static str>,
    looking: Option<Task<()>>,
    changing: Option<Task<()>>,
    _activation: Subscription,
}

impl StartupManager {
    /// `None` where nothing can start the application.
    pub fn view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
        let starter = cx.try_global::<Known>()?.0.clone();
        Some(cx.new(|cx| Self::new(starter, window, cx)).into())
    }

    fn new(starter: Arc<dyn Starter>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut manager = Self {
            starter,
            is_on: None,
            problem: None,
            looking: None,
            changing: None,
            // Someone may come back from the settings of the system.
            _activation: cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.look(cx);
                }
            }),
        };
        manager.look(cx);
        manager
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let starter = self.starter.clone();
        let told = cx.background_spawn(async move { starter.is_on() });
        self.looking = Some(cx.spawn(async move |this, cx| {
            let told = told.await;
            // An error means that the page is gone.
            _ = this.update(cx, |this, cx| {
                if this.changing.is_none() {
                    this.is_on = told.ok();
                    cx.notify();
                }
            });
        }));
    }

    fn change(&mut self, is_on: bool, cx: &mut Context<Self>) {
        self.is_on = Some(is_on);
        self.problem = None;
        let starter = self.starter.clone();
        let done = cx.background_spawn(async move { (starter.set(is_on), starter.is_on()) });
        self.changing = Some(cx.spawn(async move |this, cx| {
            let (done, told) = done.await;
            // An error means that the page is gone.
            _ = this.update(cx, |this, cx| {
                this.changing = None;
                this.is_on = told.ok();
                this.problem = done.err().map(|problem| match problem {
                    AutostartError::NotInstalled => "settings.autostart_moved",
                    AutostartError::System(_) => "settings.autostart_failed",
                });
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for StartupManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = text("settings.autostart");
        let hint = text(self.problem.unwrap_or("settings.autostart_hint"));
        let switch = Switch::new("autostart")
            .checked(self.is_on == Some(true))
            .disabled(self.is_on.is_none() || self.changing.is_some())
            .accessibility_label(label.clone())
            .on_change(cx.listener(|this, is_on: &bool, _, cx| this.change(*is_on, cx)));
        rows([row(label, Some(hint), switch, cx)], cx)
    }
}
