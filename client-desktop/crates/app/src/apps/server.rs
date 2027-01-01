//! Repositories at GitHub that post into channels of a workspace on a server.
//! Nothing here is an example: every change is a request, whose answer is the
//! whole list as it is afterwards.

use std::{cell::Cell, rc::Rc, time::Duration};

use gpui_kit::{
    AnyElement, App, AppContext, ClipboardItem, Context, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{ConversationId, Permission, Service, Workspace};
use inupm_protocol::{GithubConnected, GithubHook, HookId, limits};
use inupm_ui::{
    IconTile, RoomyDialog, TypeScale, notice, robot_tint, service_icon, text, text_with, when_label,
};

use super::{
    form::{problem_line, render_channel},
    page::{heading, service_card},
    words,
};
use crate::{
    automation::{channels, chat_name},
    members::request_words,
    remote::{Failure, Remote},
    shell::{Form, Warning},
};

/// Others change the list too, GitHub is heard at any time, and nothing tells
/// of either.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// Always as long, so that it says nothing about the secret.
const HIDDEN: &str = "••••••••••••";

/// Identify the notifications of this file.
struct Refused;
struct Copied;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Renew,
    Remove,
}

fn find(
    id: HookId,
    workspace: &Entity<Workspace>,
    remote: &Entity<Remote>,
    cx: &App,
) -> Option<GithubHook> {
    let data = workspace.read(cx);
    let hooks = remote.read(cx).hooks(data.id())?;
    let mut hooks = hooks.iter().filter(|_| data.may(Permission::ConnectApps));
    hooks.find(|it| it.id == id).cloned()
}

fn place_of(hook: &GithubHook, data: &Workspace) -> SharedString {
    hook.channel.map_or_else(
        || text("rule.channel_unseen"),
        |chat| chat_name(ConversationId::from(chat), data),
    )
}

fn name_of(hook: &GithubHook) -> SharedString {
    let [service, ..] = words(Service::Code);
    hook.repository.as_ref().map_or(service, Into::into)
}

pub struct ServerApps {
    workspace: Entity<Workspace>,
    remote: Entity<Remote>,
    /// That of the page, which stays when a row goes.
    focus: FocusHandle,
    failure: Option<Failure>,
    /// What the server is asked to change just now.
    busy: Option<(HookId, Task<()>)>,
    /// Goes on asking while someone sees the list.
    looking: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl ServerApps {
    pub fn new(
        workspace: Entity<Workspace>,
        remote: Entity<Remote>,
        focus: FocusHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = [
            cx.observe(&remote, |_, _, cx| cx.notify()),
            cx.observe(&workspace, |_, _, cx| cx.notify()),
        ];
        Self {
            workspace,
            remote,
            focus,
            failure: None,
            busy: None,
            looking: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_shown(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        match (is_shown, self.looking.is_some()) {
            (true, false) => self.look(cx),
            (false, true) => self.looking = None,
            _ => {}
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.looking = Some(cx.spawn(async move |this, cx| {
            loop {
                let asked = this.update(cx, |this, cx| {
                    let may = this.workspace.read(cx).may(Permission::ConnectApps);
                    may.then(|| this.remote.update(cx, Remote::ask_hooks))
                });
                // An error means that the page closed.
                let Ok(asked) = asked else {
                    return;
                };
                if let Some(asked) = asked {
                    let failure = asked.await.err();
                    let told = this.update(cx, |this, cx| {
                        if this.failure != failure {
                            this.failure = failure;
                            cx.notify();
                        }
                    });
                    if told.is_err() {
                        return;
                    }
                }
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        }));
    }

    /// Neither of them can be taken back, so both ask first.
    fn confirm(&self, what: Change, id: HookId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hook) = find(id, &self.workspace, &self.remote, cx) else {
            return;
        };
        let name = name_of(&hook);
        let (title, words, go_on) = match what {
            Change::Renew => (
                text_with("app.renew_title", "name", &name),
                text("app.renew_words"),
                text("app.renew"),
            ),
            Change::Remove => {
                let place = place_of(&hook, self.workspace.read(cx));
                (
                    text_with("app.disconnect_title", "name", &name),
                    text_with("app.disconnect_words", "place", &place),
                    text("app.disconnect"),
                )
            }
        };
        let this = cx.weak_entity();
        Warning {
            title,
            words,
            stay: text("chat.cancel"),
            go_on,
        }
        .open(
            move |window, cx| {
                // An error means that the page closed.
                _ = this.update(cx, |this, cx| this.change(what, id, window, cx));
            },
            window,
            cx,
        );
    }

    /// Asks for one change at a time.
    fn change(&mut self, what: Change, id: HookId, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        // The row that had the keyboard may go.
        self.focus.focus(window, cx);
        let asked = self.remote.update(cx, |remote, cx| match what {
            Change::Renew => remote.renew_hook(id, cx),
            Change::Remove => remote.remove_hook(id, cx),
        });
        let asking = cx.spawn_in(window, async move |this, cx| {
            let failure = asked.await.err();
            // An error means that the page closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                cx.notify();
                if let Some(failure) = failure {
                    let words = notice(move || change_words(failure));
                    window.push_notification(words.id::<Refused>().autohide(true), cx);
                    // Someone else may have been faster.
                    if this.looking.is_some() {
                        this.look(cx);
                    }
                } else if what == Change::Renew && this.looking.is_some() {
                    // The new secret still has to go to GitHub.
                    this.open_guide(id, window, cx);
                }
            });
        });
        self.busy = Some((id, asking));
        cx.notify();
    }

    fn open_form(&self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let (workspace, remote) = (self.workspace.clone(), self.remote.clone());
        let form = cx.new(|cx| ConnectForm::new(workspace, remote, cx));
        let (begin, asking) = (form.read(cx).focus.clone(), form.clone());
        Form {
            title: text("app.connect_title"),
            confirm: "app.connect",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| begin.focus(window, cx)),
            submit: Rc::new(move |window, cx| {
                form.update(cx, |form, cx| form.send(page.clone(), window, cx));
                false
            }),
        }
        .open_with(move |cx| asking.read(cx).asking.is_some(), window, cx);
    }

    fn open_guide(&self, id: HookId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hook) = find(id, &self.workspace, &self.remote, cx) else {
            return;
        };
        let place = place_of(&hook, self.workspace.read(cx));
        let (workspace, remote) = (self.workspace.clone(), self.remote.clone());
        let guide = cx.new(|cx| Guide::new(id, workspace, remote, cx));
        let is_new = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if is_new.replace(false) {
                guide.read(cx).focus.clone().focus(window, cx);
            }
            dialog
                .w(window.rem_size() * 38.)
                .roomy(text_with("app.guide_title", "place", &place), guide.clone())
                .on_ok(|_, _, _| true)
                .footer(
                    DialogFooter::new().child(
                        Button::new("close-guide")
                            .primary()
                            .large()
                            .label(text("app.done"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
        });
    }

    fn render_row(&self, hook: &GithubHook, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let id = hook.id;
        let name = name_of(hook);
        let to = text_with("app.to_place", "place", &place_of(hook, data));
        let state = match hook.heard_at {
            None => text("app.waits"),
            // GitHub says hello first, and need not name a repository.
            Some(_) if hook.channel.is_some() && hook.repository.is_none() => text("app.heard"),
            Some(at) => {
                let time = when_label(data.moment_of(at), data.now());
                text_with("app.last_heard", "time", &time)
            }
        };
        let below = format!("{to} · {state}");
        // Whoever does not see the channel can only end it.
        let has_setup = hook.setup.is_some();
        let view = cx.weak_entity();
        let busy = self.busy.as_ref().map(|it| it.0);
        let menu = Button::new(("hook-menu", id.get()))
            .ghost()
            .size(rems(2.))
            .icon(IconName::Ellipsis)
            .disabled(busy.is_some())
            .loading(busy == Some(id))
            .accessibility_label(text_with("channel.menu_of", "name", &name))
            .tooltip(text_with("channel.menu_of", "name", &name))
            .dropdown_menu(move |menu, _, _| {
                let item =
                    |label: &str, then: fn(&mut Self, HookId, &mut Window, &mut Context<Self>)| {
                        let view = view.clone();
                        PopupMenuItem::new(text(label)).on_click(move |_, window, cx| {
                            let view = view.clone();
                            // The menu first gives the keyboard back.
                            window.defer(cx, move |window, cx| {
                                // An error means that the page closed.
                                _ = view.update(cx, |this, cx| then(this, id, window, cx));
                            });
                        })
                    };
                menu.when(has_setup, |menu| {
                    menu.item(item("app.guide", |this, id, window, cx| {
                        this.open_guide(id, window, cx);
                    }))
                    .item(item("app.renew_more", |this, id, window, cx| {
                        this.confirm(Change::Renew, id, window, cx);
                    }))
                    .separator()
                })
                .item(item("app.disconnect_more", |this, id, window, cx| {
                    this.confirm(Change::Remove, id, window, cx);
                }))
            });
        h_flex()
            .id(("hook", id.get()))
            .test_support()
            .role(Role::Group)
            .aria_label(format!("{name}, {below}"))
            .w_full()
            .min_h(rems(4.25))
            .px_3()
            .py_2()
            .gap_3()
            .child(IconTile::new(
                service_icon(Service::Code),
                robot_tint(cx),
                2.5,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .type_row()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(name),
                    )
                    .child(
                        div()
                            .type_meta()
                            .tabular()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(below),
                    ),
            )
            .child(menu)
            .into_any_element()
    }

    fn render_problem(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let words = match self.failure? {
            Failure::Unreachable => text("app.list_offline"),
            Failure::Failing | Failure::Malformed => text("app.list_failing"),
            other => request_words(other),
        };
        let again = Button::new("hooks-again")
            .outline()
            .border_color(cx.theme().border)
            .label(text("app.again"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.failure = None;
                this.look(cx);
                cx.notify();
            }));
        Some(
            v_flex()
                .px_3()
                .pb_2()
                .gap_3()
                .child(
                    div()
                        .id("hooks-problem")
                        .test_support()
                        .role(Role::Alert)
                        .aria_label(words.clone())
                        .type_row()
                        .text_color(cx.theme().danger)
                        .child(words),
                )
                .child(h_flex().child(again)),
        )
    }
}

/// Why a change of one connection did not work.
fn change_words(failure: Failure) -> SharedString {
    match failure {
        Failure::Unavailable => text("app.hook_gone"),
        other => request_words(other),
    }
}

impl Render for ServerApps {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let data = self.workspace.read(cx);
        let may = data.may(Permission::ConnectApps);
        let hooks = self.remote.read(cx).hooks(data.id()).filter(|_| may);
        let rows = hooks.map(|all| all.iter().map(|it| self.render_row(it, cx)).collect());
        let rows: Option<Vec<_>> = rows;
        let is_empty = rows.as_ref().is_some_and(Vec::is_empty);
        let is_loading = rows.is_none() && self.failure.is_none();
        let card = may.then(|| {
            let connect = cx.listener(|this, _, window, cx| this.open_form(window, cx));
            let (label, hint) = (text("app.connect_title"), text("app.push_hint"));
            service_card(
                "connect-github",
                Service::Code,
                (label, hint),
                None,
                connect,
                cx,
            )
        });
        v_flex()
            .id("server-apps")
            .test_support()
            .gap_8()
            .child(
                v_flex()
                    .gap_1()
                    .child(heading("app.added"))
                    .children(self.render_problem(cx))
                    .children(rows.into_iter().flatten())
                    .when(is_empty, |list| {
                        let none = div().px_3().type_row().text_color(muted);
                        list.child(none.child(text("app.none")))
                    })
                    .when(is_loading, |list| {
                        list.child(div().px_3().child(Spinner::new().color(muted)))
                    }),
            )
            .children(card.map(|card| {
                v_flex()
                    .gap_3()
                    .child(heading("app.services"))
                    .child(h_flex().px_3().child(card))
            }))
    }
}

/// Into which channel a new connection posts.
struct ConnectForm {
    workspace: Entity<Workspace>,
    remote: Entity<Remote>,
    chat: Option<ConversationId>,
    problem: Option<SharedString>,
    /// The server is asked. Dropping it drops the answer.
    asking: Option<Task<()>>,
    focus: FocusHandle,
}

impl ConnectForm {
    fn new(workspace: Entity<Workspace>, remote: Entity<Remote>, cx: &mut Context<Self>) -> Self {
        let chat = channels(workspace.read(cx)).first().map(|it| it.0);
        Self {
            workspace,
            remote,
            chat,
            problem: None,
            asking: None,
            focus: cx.focus_handle(),
        }
    }

    /// The guide takes the place of the form once the server made one.
    fn send(&mut self, page: WeakEntity<ServerApps>, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.is_some() {
            return;
        }
        cx.notify();
        let Some(chat) = self.chat else {
            self.problem = Some(text("app.channel_missing"));
            return;
        };
        self.problem = None;
        let asked = self
            .remote
            .update(cx, |remote, cx| remote.connect_github(chat, cx));
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            // An error means that the dialog closed.
            _ = this.update_in(cx, |form, window, cx| {
                form.asking = None;
                cx.notify();
                form.problem = Some(match answer {
                    Ok(GithubConnected::Made { id, .. }) => {
                        window.close_dialog(cx);
                        // An error means that the page closed.
                        _ = page.update(cx, |page, cx| page.open_guide(id, window, cx));
                        return;
                    }
                    Ok(GithubConnected::NoChannel) => text("app.no_channel"),
                    Ok(GithubConnected::Full) => {
                        text_with("app.full", "count", &limits::HOOKS.to_string())
                    }
                    Ok(GithubConnected::Unknown) => text("server.outdated"),
                    Err(failure) => request_words(failure),
                });
            });
        }));
    }
}

impl Render for ConnectForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let choices = channels(self.workspace.read(cx));
        let form = cx.weak_entity();
        let chat = render_channel(
            choices,
            self.chat,
            move |chat, cx| {
                // An error means the dialog closed.
                _ = form.update(cx, |form, cx| {
                    (form.chat, form.problem) = (chat, None);
                    cx.notify();
                });
            },
            cx,
        );
        v_flex()
            .id("connect-form")
            .track_focus(&self.focus)
            .pt_2()
            .gap_4()
            .child(chat)
            .children(self.problem.clone().map(|words| problem_line(words, cx)))
            .child(
                div()
                    .type_meta()
                    .text_color(cx.theme().muted_foreground)
                    .child(text("app.connect_hint")),
            )
    }
}

/// What somebody has to enter at GitHub, and whether GitHub was heard since.
struct Guide {
    id: HookId,
    workspace: Entity<Workspace>,
    remote: Entity<Remote>,
    is_secret_shown: bool,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl Guide {
    fn new(
        id: HookId,
        workspace: Entity<Workspace>,
        remote: Entity<Remote>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = [
            cx.observe(&remote, |_, _, cx| cx.notify()),
            cx.observe(&workspace, |_, _, cx| cx.notify()),
        ];
        Self {
            id,
            workspace,
            remote,
            is_secret_shown: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn render_state(hook: &GithubHook, cx: &App) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let (icon, words) = match (hook.heard_at, &hook.repository) {
            (None, _) => (Icon::new(AppIcon::Hourglass), text("app.waits_for_github")),
            (Some(_), None) => (Icon::new(IconName::Check), text("app.is_heard")),
            (Some(_), Some(name)) => (
                Icon::new(IconName::Check),
                text_with("app.is_heard_of", "repository", name),
            ),
        };
        h_flex()
            .id("hook-state")
            .test_support()
            .role(Role::Status)
            .aria_label(words.clone())
            .pt_2()
            .gap_2()
            .type_row()
            .when(hook.heard_at.is_none(), |line| line.text_color(muted))
            .child(icon.small())
            .child(div().min_w_0().child(words))
    }
}

/// One field of the form at GitHub, by the name it has there.
fn field(name: &str, value: impl IntoElement, cx: &App) -> gpui_kit::Div {
    h_flex()
        .min_h(rems(2.5))
        .gap_3()
        .type_row()
        .child(
            div()
                .flex_none()
                .w(rems(7.))
                .text_color(cx.theme().muted_foreground)
                .child(text(name)),
        )
        .child(div().flex_1().min_w_0().child(value))
}

/// Something that is entered letter by letter. It wraps, because a part of it
/// is of no use.
fn code(id: &'static str, value: SharedString, label: SharedString, cx: &App) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .aria_label(label)
        .type_meta()
        .font_family(cx.theme().mono_font_family.clone())
        .child(value)
}

fn copy_button(
    id: &'static str,
    name: &str,
    value: String,
    done: &'static str,
    cx: &App,
) -> Button {
    Button::new(id)
        .outline()
        .border_color(cx.theme().border)
        .icon(AppIcon::Copy)
        .label(text("app.copy"))
        .accessibility_label(format!("{} {}", text("app.copy"), text(name)))
        .on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
            let words = notice(move || text(done));
            window.push_notification(words.id::<Copied>().autohide(true), cx);
        })
}

impl Render for Guide {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hook = find(self.id, &self.workspace, &self.remote, cx);
        let body = v_flex()
            .id("hook-guide")
            .test_support()
            .track_focus(&self.focus)
            .pt_2()
            .gap_1();
        let setup = hook.as_ref().and_then(|it| it.setup.as_ref());
        let Some((hook, setup)) = hook.as_ref().zip(setup) else {
            return body.child(problem_line(text("app.hook_gone"), cx));
        };
        let url = SharedString::from(&setup.url);
        let (secret, label, toggle) = if self.is_secret_shown {
            let secret = SharedString::from(&setup.secret);
            (secret.clone(), secret, "app.hide_secret")
        } else {
            (HIDDEN.into(), text("app.secret_hidden"), "app.show_secret")
        };
        let toggle = Button::new("show-secret")
            .ghost()
            .label(text(toggle))
            .on_click(cx.listener(|this, _, _, cx| {
                this.is_secret_shown = !this.is_secret_shown;
                cx.notify();
            }));
        let copy_url = copy_button(
            "copy-url",
            "app.guide_url",
            setup.url.clone(),
            "app.address_copied",
            cx,
        );
        let copy_secret = copy_button(
            "copy-secret",
            "app.guide_secret",
            setup.secret.clone(),
            "app.secret_copied",
            cx,
        );
        let format = SharedString::from("application/json");
        body.child(div().pb_2().type_row().child(text("app.guide_hint")))
            .child(
                field("app.guide_url", code("hook-url", url.clone(), url, cx), cx).child(copy_url),
            )
            .child(field(
                "app.guide_type",
                code("hook-type", format.clone(), format, cx),
                cx,
            ))
            .child(
                field(
                    "app.guide_secret",
                    code("hook-secret", secret, label, cx),
                    cx,
                )
                .child(toggle)
                .child(copy_secret),
            )
            .child(field("app.guide_event", text("app.guide_push"), cx))
            .child(Self::render_state(hook, cx))
    }
}
