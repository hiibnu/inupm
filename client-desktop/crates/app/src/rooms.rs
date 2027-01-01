//! The rooms that meetings take, and the form that names them.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div,
};
use inupm_domain::{MeetingRoom, NameProblem, RoomId, Workspace};
use inupm_ui::{TypeScale, notice, text, text_with, undo_button};

use crate::shell::Form;

/// Identifies the notification that offers undo.
struct RoomDeleted;

pub struct RoomManager {
    workspace: Entity<Workspace>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl RoomManager {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |_, _, cx| cx.notify());
        Self {
            workspace,
            focus: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    /// Asks for the name of a room, new or known.
    fn open_form(&self, known: Option<RoomId>, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| RoomForm::new(self.workspace.clone(), known, window, cx));
        let (field, workspace) = (form.clone(), self.workspace.clone());
        let (title, confirm) = if known.is_some() {
            ("room.edit_title", "chat.save")
        } else {
            ("room.new_title", "room.create")
        };
        Form {
            title: text(title),
            confirm,
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let Some(name) = form.update(cx, |form, cx| form.name(window, cx)) else {
                    return false;
                };
                // The form accepts only names that are free.
                workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    match known {
                        Some(id) => _ = workspace.rename_room(id, &name),
                        None => _ = workspace.create_room(&name),
                    }
                });
                true
            }),
        }
        .open(window, cx);
    }

    fn delete(&self, id: RoomId, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let is_gone = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.delete_room(id)
        });
        if !is_gone {
            return;
        }
        // Its buttons are gone.
        self.focus.focus(window, cx);
        let workspace = self.workspace.clone();
        let undo = notice(move || text_with("room.deleted", "name", &name))
            .id1::<RoomDeleted>(("room-deleted", id.0))
            .action(undo_button("undo-room", move |window, cx| {
                let is_back = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    workspace.restore_room(id)
                });
                if !is_back {
                    let why = if workspace.read(cx).can_manage_rooms() {
                        "room.not_back"
                    } else {
                        "name.not_allowed"
                    };
                    let sorry = notice(move || text(why)).autohide(true);
                    window.push_notification(sorry, cx);
                }
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    fn render_row(room: &MeetingRoom, cx: &Context<Self>) -> AnyElement {
        let id = room.id;
        let muted = cx.theme().muted_foreground;
        let name = SharedString::from(&room.name);
        let button = |key: &'static str, icon: AppIcon, label: &str| {
            let label = text_with(label, "name", &room.name);
            Button::new((key, id.0))
                .ghost()
                .icon(Icon::new(icon).text_color(muted))
                .accessibility_label(label.clone())
                .tooltip(label)
        };
        h_flex()
            .id(("room", id.0))
            .test_support()
            .px_3()
            .py_2()
            .gap_3()
            .child(Icon::new(AppIcon::DoorOpen).small().text_color(muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .type_row()
                    .truncate()
                    .child(name.clone()),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .child(
                        button("edit-room", AppIcon::Pencil, "room.edit").on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_form(Some(id), window, cx);
                            },
                        )),
                    )
                    .child(
                        button("delete-room", AppIcon::Trash, "room.delete").on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.delete(id, name.clone(), window, cx);
                            },
                        )),
                    ),
            )
            .into_any_element()
    }
}

impl Render for RoomManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rooms = self.workspace.read(cx).own_rooms();
        let is_empty = rooms.is_empty();
        let rows: Vec<_> = rooms.iter().map(|it| Self::render_row(it, cx)).collect();
        v_flex()
            .id("room-manager")
            .test_support()
            .track_focus(&self.focus)
            .gap_1()
            .children(rows)
            .children(is_empty.then(|| {
                div()
                    .px_3()
                    .type_row()
                    .text_color(cx.theme().muted_foreground)
                    .child(text("room.none"))
            }))
            .child(
                h_flex().px_3().pt_4().child(
                    Button::new("new-room")
                        .secondary()
                        .icon(IconName::Plus)
                        .label(text("room.new"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_form(None, window, cx);
                        })),
                ),
            )
    }
}

struct RoomForm {
    workspace: Entity<Workspace>,
    known: Option<RoomId>,
    field: Entity<InputState>,
    /// Someone tried to go on without a name.
    is_missing: bool,
    _subscription: Subscription,
}

impl RoomForm {
    fn new(
        workspace: Entity<Workspace>,
        known: Option<RoomId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let room = known.and_then(|id| workspace.read(cx).own_room(id));
        let name = room.map_or_default(|room| SharedString::from(&room.name));
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx)
                .placeholder(text("room.name_hint"))
                .default_value(name);
            // Typing replaces the old name.
            field.select_all(window, cx);
            field
        });
        Self {
            // What is said about the name depends on the name.
            _subscription: cx.observe(&field, |_, _, cx| cx.notify()),
            workspace,
            known,
            field,
            is_missing: false,
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.focus(window, cx));
    }

    fn check(&self, cx: &Context<Self>) -> Result<String, NameProblem> {
        let typed = self.field.read(cx).value();
        self.workspace.read(cx).check_room_name(&typed, self.known)
    }

    /// The finished name. If it cannot be used, the form says why and the
    /// keyboard returns to it.
    fn name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let name = self.check(cx);
        self.is_missing = name == Err(NameProblem::Missing);
        cx.notify();
        if name.is_err() {
            self.focus(window, cx);
        }
        name.ok()
    }
}

impl Render for RoomForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = match self.check(cx) {
            Err(NameProblem::Taken) => Some("room.name_taken"),
            Err(NameProblem::TooLong) => Some("room.name_too_long"),
            Err(NameProblem::NotAllowed) => Some("name.not_allowed"),
            Err(NameProblem::Missing) if self.is_missing => Some("room.name_missing"),
            _ => None,
        };
        let note = problem.map(|problem| {
            div()
                .type_meta()
                .text_color(cx.theme().danger)
                .child(text(problem))
        });
        v_flex()
            .pt_2()
            .gap_1p5()
            .child(
                Input::new(&self.field)
                    .large()
                    .aria_label(text("room.name")),
            )
            .children(note)
    }
}
