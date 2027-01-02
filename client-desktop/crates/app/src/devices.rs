//! Where the account is signed in, with a way to sign it out there.

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyElement, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    Task, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, WindowExt, button::Button, h_flex,
        spinner::Spinner, v_flex,
    },
    div,
};
use inupm_domain::Workspace;
use inupm_protocol::{Devices, SignedInDevice, System};
use inupm_ui::{TypeScale, full_date_label, notice, text, text_with};

use crate::{
    data::Question,
    members::request_words,
    remote::{self, Failure},
    sales::problem_line,
    shell::Form,
};

/// Whoever comes back to the page after this sees a new list.
const OLD: Duration = Duration::from_secs(30);

/// Identifies the notification about a device.
struct DeviceEnded;

pub struct DeviceManager {
    workspace: Entity<Workspace>,
    focus: FocusHandle,
    known: Option<Devices>,
    problem: Option<SharedString>,
    /// When the server was asked last.
    asked: Option<Instant>,
    looking: Option<Task<()>>,
    /// The device that is being signed out.
    ending: Option<(u64, Task<()>)>,
}

impl DeviceManager {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        Self {
            workspace,
            focus: cx.focus_handle(),
            known: None,
            problem: None,
            asked: None,
            looking: None,
            ending: None,
        }
    }

    fn is_old(&self) -> bool {
        self.ending.is_none() && self.asked.is_none_or(|at| at.elapsed() > OLD)
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(remote) = remote::current(cx) else {
            return;
        };
        self.asked = Some(Instant::now());
        self.problem = None;
        let asked = remote.update(cx, |remote, cx| remote.ask_devices(cx));
        self.looking = Some(cx.spawn(async move |this, cx| {
            let told = asked.await;
            // An error means that the page is gone.
            _ = this.update(cx, |this, cx| {
                this.looking = None;
                match told {
                    Ok(devices) => this.known = Some(devices),
                    Err(failure) => this.problem = Some(look_words(failure)),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn ask(device: &SignedInDevice, window: &mut Window, cx: &mut Context<Self>) {
        let (id, name) = (device.id, name_of(device));
        let question = cx.new(|cx| Question::new(text("device.end_about"), cx));
        let focus = question.focus_handle(cx);
        let page = cx.weak_entity();
        Form {
            title: text_with("device.end_title", "name", &name),
            confirm: "device.end",
            body: question.into(),
            focus: Box::new(move |window, cx| focus.focus(window, cx)),
            submit: Rc::new(move |window, cx| {
                // An error means that the page is gone.
                _ = page.update(cx, |page, cx| page.end(id, name.clone(), window, cx));
                true
            }),
        }
        .open(window, cx);
    }

    fn end(&mut self, id: u64, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let Some(remote) = remote::current(cx).filter(|_| self.ending.is_none()) else {
            return;
        };
        self.problem = None;
        // What was asked before would still list it.
        self.looking = None;
        let asked = remote.update(cx, |remote, cx| remote.end_device(id, cx));
        let ending = cx.spawn_in(window, async move |this, cx| {
            let done = asked.await;
            // An error means that the page is gone.
            _ = this.update_in(cx, |this, window, cx| {
                this.ending = None;
                match done {
                    // 404 says that it was signed out before.
                    Ok(_) | Err(Failure::Unavailable) => {
                        if let Some(known) = &mut this.known {
                            known.devices.retain(|it| it.id != id);
                        }
                        // Its button is gone.
                        this.focus.focus(window, cx);
                        let words = notice(move || text_with("device.ended", "name", &name));
                        window.push_notification(words.id::<DeviceEnded>().autohide(true), cx);
                    }
                    Err(failure) => {
                        this.problem = Some(request_words(failure));
                        // A new list would take the words away at once.
                        this.asked = Some(Instant::now());
                    }
                }
                cx.notify();
            });
        });
        self.ending = Some((id, ending));
        cx.notify();
    }

    fn render_row(&self, device: &SignedInDevice, cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (id, name) = (device.id, name_of(device));
        let since = full_date_label(self.workspace.read(cx).moment_of(device.since));
        let mut below = text_with("device.since", "when", &since);
        if let Some(system) = system_name(device.device.system) {
            below = format!("{system} · {below}").into();
        }
        let end = if device.is_this {
            let here = div().flex_none().type_meta().text_color(muted);
            here.child(text("device.this")).into_any_element()
        } else {
            let of = device.clone();
            Button::new(("end-device", id))
                .outline()
                .label(text("device.end"))
                .accessibility_label(text_with("device.end_name", "name", &name))
                .loading(self.ending.as_ref().is_some_and(|it| it.0 == id))
                .disabled(self.ending.is_some())
                .on_click(cx.listener(move |_, _, window, cx| Self::ask(&of, window, cx)))
                .into_any_element()
        };
        let mut label = format!("{name}, {below}");
        if device.is_this {
            label = format!("{label}, {}", text("device.this"));
        }
        h_flex()
            .id(("device", id))
            .test_support()
            .role(Role::Group)
            .aria_label(label)
            .px_3()
            .py_2()
            .gap_3()
            .child(Icon::new(AppIcon::Monitor).small().text_color(muted))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_row().truncate().child(name))
                    .child(div().type_meta().text_color(muted).child(below)),
            )
            .child(end)
            .into_any_element()
    }
}

fn name_of(device: &SignedInDevice) -> SharedString {
    let name = &device.device.name;
    if name.is_empty() {
        text("device.unknown")
    } else {
        name.into()
    }
}

fn system_name(system: System) -> Option<&'static str> {
    match system {
        System::Macos => Some("macOS"),
        System::Windows => Some("Windows"),
        System::Linux => Some("Linux"),
        System::Unknown => None,
    }
}

fn look_words(failure: Failure) -> SharedString {
    match failure {
        Failure::Unreachable => text("device.offline"),
        Failure::Unavailable => text("device.too_old"),
        Failure::Failing | Failure::Malformed => text("device.failing"),
        other => request_words(other),
    }
}

impl Render for DeviceManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_old() {
            // Drawing is how the page learns that somebody looks at it.
            cx.defer_in(window, |this, _, cx| {
                if this.is_old() {
                    this.look(cx);
                }
            });
        }
        let devices = self.known.iter().flat_map(|it| &it.devices);
        let rows: Vec<_> = devices.map(|it| self.render_row(it, cx)).collect();
        let is_waiting = self.known.is_none() && self.problem.is_none();
        let problem = self.problem.clone().map(|words| {
            let again = Button::new("devices-again")
                .outline()
                .label(text("device.again"))
                .on_click(cx.listener(|this, _, _, cx| this.look(cx)));
            v_flex()
                .px_3()
                .gap_3()
                .child(problem_line("devices-problem", words, cx))
                .child(h_flex().child(again))
        });
        v_flex()
            .id("device-manager")
            .test_support()
            .track_focus(&self.focus)
            .gap_1()
            .children(rows)
            .children(is_waiting.then(|| h_flex().px_3().child(Spinner::new())))
            .children(problem)
    }
}
