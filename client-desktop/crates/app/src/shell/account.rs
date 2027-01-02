//! The account on a server: signing out of it, its other workspaces, and what
//! the window says about its session.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    Window,
    component::{
        ActiveTheme, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
        input::{Input, InputState},
        spinner::Spinner,
        v_flex,
    },
    div, rems,
};
use inupm_domain::{Workspace, WorkspaceDraft, WorkspaceId};
use inupm_protocol::InvitationKey;
use inupm_ui::{RoomyDialog, TypeScale, notice, text, text_with};
use std::rc::Rc;

use super::{Shell, workspaces::Cover};
use crate::{
    remote::{self, Failure, Remote, Reply},
    shell::Form,
    update::tell_again,
    welcome::{PasteLink, PasteLinkEvent, create_words, enter_words, loss_words},
};

/// Identifies the notification about a workspace that opens.
struct Opening;

/// A question before something that nothing brings back.
pub(crate) struct Warning {
    pub title: SharedString,
    pub words: SharedString,
    pub stay: SharedString,
    pub go_on: SharedString,
}

impl Warning {
    /// Enter and Escape leave everything as it is.
    pub fn open(
        self,
        then: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = cx.focus_handle();
        let is_new = std::cell::Cell::new(true);
        let then = Rc::new(then);
        window.open_dialog(cx, move |dialog, window, cx| {
            if is_new.replace(false) {
                focus.focus(window, cx);
            }
            let then = then.clone();
            dialog
                .w(window.rem_size() * 30.)
                .roomy(self.title.clone(), self.render_words(&focus, cx))
                .on_ok(|_, _, _| true)
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("stay")
                                .outline()
                                .large()
                                .label(self.stay.clone())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("go-on")
                                .danger()
                                .large()
                                .label(self.go_on.clone())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    then(window, cx);
                                }),
                        ),
                )
        });
    }

    fn render_words(&self, focus: &FocusHandle, cx: &App) -> AnyElement {
        div()
            .id("warning")
            .test_support()
            .role(gpui_kit::Role::Group)
            .aria_label(self.words.clone())
            .track_focus(focus)
            .type_message()
            .text_color(cx.theme().muted_foreground)
            .child(self.words.clone())
            .into_any_element()
    }
}

impl Shell {
    pub(super) fn can_sign_out(data: &Workspace, cx: &App) -> bool {
        match remote::current(cx) {
            Some(remote) => remote.read(cx).can_sign_out(cx),
            None => data.can_sign_out(),
        }
    }

    pub(super) fn sign_out_of_server(
        &mut self,
        remote: &Entity<Remote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !remote.read(cx).can_sign_out(cx) {
            return;
        }
        // What stands in a field is a draft only from here on.
        super::windows::finish_others(window, cx);
        self.finish(window, cx);
        let losses = remote.update(cx, Remote::losses);
        if losses.is_empty() {
            remote.update(cx, Remote::sign_out);
            return;
        }
        let remote = remote.clone();
        Warning {
            title: text("session.leave_title"),
            words: loss_words("session.leave_one", "session.leave", &losses),
            stay: text("session.stay"),
            go_on: text("session.leave_anyway"),
        }
        .open(move |_, cx| remote.update(cx, Remote::sign_out), window, cx);
    }

    // Other workspaces

    pub(super) fn switch_on_server(
        &mut self,
        remote: &Entity<Remote>,
        id: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.manage.entering.is_some() {
            return;
        }
        let all = remote::workspaces(self.workspace.read(cx), cx);
        let name = all.into_iter().find(|it| it.id == id);
        let name = name.map_or_default(|it| it.name);
        let reply = remote.update(cx, |remote, cx| remote.enter(id, cx));
        if matches!(reply, Reply::Later(_)) {
            let words = notice(move || text_with("workspace.opening", "name", &name));
            window.push_notification(words.id::<Opening>().autohide(false), cx);
        }
        self.follow_entering(reply, window, cx, |_, failure, window, cx| {
            let words = notice(move || enter_words(failure)).id::<Opening>();
            window.push_notification(words.autohide(true), cx);
        });
    }

    /// The workspace opens by itself, and takes everything of this with it.
    fn follow_entering(
        &mut self,
        reply: Reply<Result<(), Failure>>,
        window: &mut Window,
        cx: &mut Context<Self>,
        fail: impl FnOnce(&mut Self, Failure, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let entering = match reply {
            Reply::Now(Ok(())) => return,
            Reply::Now(Err(failure)) => {
                fail(self, failure, window, cx);
                return;
            }
            Reply::Later(entering) => entering,
        };
        self.manage.entering = Some(cx.spawn_in(window, async move |this, cx| {
            let entered = entering.await;
            // An error means that the window closed.
            _ = this.update_in(cx, |this, window, cx| {
                this.manage.entering = None;
                if let Err(failure) = entered {
                    fail(this, failure, window, cx);
                }
            });
        }));
    }

    fn my_name(&self, remote: &Entity<Remote>, cx: &App) -> String {
        let data = self.workspace.read(cx);
        let known = remote.read(cx).account_name(cx);
        known.unwrap_or_else(|| {
            let me = data.member(data.me());
            me.map_or_default(|it| it.name.to_string())
        })
    }

    pub(super) fn create_on_server(
        &mut self,
        remote: &Entity<Remote>,
        draft: &WorkspaceDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Cover::New(view)) = &self.manage.cover else {
            return;
        };
        let (view, person) = (view.clone(), self.my_name(remote, cx));
        let asked = view.update(cx, |view, cx| {
            view.set_waiting(true, cx);
            view.request(draft, person)
        });
        let reply = match asked {
            Some((new, emails)) => {
                Reply::Later(remote.update(cx, |remote, cx| remote.create(&new, emails, cx)))
            }
            None => Reply::Now(Err(Failure::Failing)),
        };
        self.follow_entering(reply, window, cx, move |_, failure, _, cx| {
            view.update(cx, |view, cx| view.fail(Some(create_words(failure)), cx));
        });
    }

    pub fn open_paste_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(remote) = remote::current(cx) else {
            return;
        };
        let view = cx.new(|cx| PasteLink::new(remote.clone(), window, cx));
        cx.subscribe_in(&view, window, move |this, view, event, window, cx| {
            let PasteLinkEvent::Join(token, _) = event else {
                // One press stops what goes on, the next one leaves.
                if this.manage.entering.take().is_none() {
                    this.drop_cover(window, cx);
                }
                return;
            };
            let person = this.my_name(&remote, cx);
            let key = InvitationKey::Token { token: *token };
            let joining = remote.update(cx, |remote, cx| remote.join(key, person, cx));
            let view = view.clone();
            view.update(cx, |view, cx| view.set_joining(true, cx));
            let reply = Reply::Later(joining);
            this.follow_entering(reply, window, cx, move |_, failure, _, cx| {
                view.update(cx, |view, cx| view.fail(enter_words(failure), cx));
            });
        })
        .detach();
        view.focus_handle(cx).focus(window, cx);
        self.cover(Cover::Link(view), cx);
    }

    pub fn rename_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if !data.can_rename() {
            return;
        }
        let name = SharedString::from(data.name());
        let form = cx.new(|cx| NameForm {
            field: cx.new(|cx| InputState::new(window, cx).default_value(name)),
            problem: None,
        });
        let (field, workspace) = (form.read(cx).field.clone(), self.workspace.clone());
        Form {
            title: text("workspace.rename_title"),
            confirm: "workspace.rename_confirm",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |field, cx| {
                    field.focus(window, cx);
                    field.select_all(window, cx);
                });
            }),
            submit: Rc::new(move |_, cx| {
                let name = form.read(cx).field.read(cx).value();
                let renamed = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    workspace.rename(&name)
                });
                form.update(cx, |form, cx| {
                    form.problem = renamed.as_ref().err().map(|_| {
                        let is_empty = name.trim().is_empty();
                        text(if is_empty {
                            "welcome.name_missing"
                        } else {
                            "welcome.name_long"
                        })
                    });
                    cx.notify();
                });
                renamed.is_ok()
            }),
        }
        .open(window, cx);
    }

    // The session

    /// Signs in over what is on screen, which stays below it.
    pub(super) fn sign_in_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Another account may come in, and what stands in a field would be gone
        // without anyone having asked.
        super::windows::finish_others(window, cx);
        self.finish(window, cx);
        window.close_all_dialogs(cx);
        window.clear_notifications(cx);
        self.untell_all(cx);
        self.show_sign_in(window, cx);
        tell_again(cx);
    }

    /// Everything about the account is gone, or is about to be.
    pub(super) fn begin_anew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_workspace(window, cx, |_| {});
        self.manage.left.clear();
    }

    pub(super) fn render_leaving(cx: &App) -> AnyElement {
        let words = text("session.leaving");
        v_flex()
            .id("leaving")
            .test_support()
            .role(gpui_kit::Role::Status)
            .aria_label(words.clone())
            .max_w(rems(26.))
            .gap_4()
            .items_center()
            .text_center()
            .child(Spinner::new().large())
            .child(
                div()
                    .type_message()
                    .text_color(cx.theme().muted_foreground)
                    .child(words),
            )
            .into_any_element()
    }
}

struct NameForm {
    field: Entity<InputState>,
    problem: Option<SharedString>,
}

impl gpui_kit::Render for NameForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .pt_2()
            .gap_1p5()
            .child(
                Input::new(&self.field)
                    .large()
                    .aria_label(text("welcome.name")),
            )
            .children(self.problem.clone().map(|words| {
                div()
                    .id("name-problem")
                    .test_support()
                    .role(gpui_kit::Role::Alert)
                    .type_meta()
                    .text_color(cx.theme().danger)
                    .child(words)
            }))
    }
}
