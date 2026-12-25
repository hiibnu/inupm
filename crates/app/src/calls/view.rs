//! The page of the call that the current member is in.

use std::time::Duration;

use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, FocusTrapElement, Icon, Selectable,
        button::{Button, ButtonVariants},
        h_flex,
        popover::{Popover, PopoverState},
        v_flex,
    },
    div, rems,
};
use inupm_domain::{Call, CallState, Caller, MemberId, ReactionKind, Workspace};
use inupm_ui::{
    IconTile, PersonToken, ReactionGlyph, Talk, TokenSize, TypeScale, app_tokens, reaction_label,
    text, text_count, text_with,
};

use super::{
    CALL_CONTEXT, LeaveCall, RaiseHand, ToggleCamera, ToggleMute, call_room, call_time, tile::tiles,
};
use crate::Shell;

/// How long a reaction stays on a tile.
const REACTION: Duration = Duration::from_secs(4);

pub struct CallView {
    workspace: Entity<Workspace>,
    shell: WeakEntity<Shell>,
    talk: Entity<Talk>,
    /// Takes the last reaction away.
    reaction: Task<()>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl Focusable for CallView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CallView {
    pub fn new(
        workspace: Entity<Workspace>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Self {
        let talk = cx.new(|cx| Talk::new(workspace.clone(), cx));
        Self {
            _subscriptions: [
                cx.observe(&workspace, |_, _, cx| cx.notify()),
                cx.observe(&talk, |_, _, cx| cx.notify()),
            ],
            workspace,
            shell,
            talk,
            reaction: Task::ready(()),
            focus: cx.focus_handle(),
        }
    }

    /// Nobody speaks while nobody could see it.
    pub fn set_seen(&self, is_seen: bool, cx: &mut Context<Self>) {
        self.talk.update(cx, |talk, cx| talk.set_heard(is_seen, cx));
    }

    pub fn speaker(&self, cx: &App) -> Option<MemberId> {
        self.talk.read(cx).speaker()
    }

    fn change(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Workspace) -> bool) {
        self.workspace.update(cx, |workspace, cx| {
            if edit(workspace) {
                cx.notify();
            }
        });
    }

    fn react(&mut self, kind: ReactionKind, cx: &mut Context<Self>) {
        self.change(cx, |data| data.react_in_call(Some(kind)));
        self.reaction = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REACTION).await;
            // An error means the page closed.
            _ = this.update(cx, |this, cx| {
                this.change(cx, |data| data.react_in_call(None));
            });
        });
    }

    fn render_header(&self, call: &Call, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let theme = cx.theme();
        let title: SharedString = data.call_title(call.id).unwrap_or_default().into();
        let people = call.people.len() as u64;
        let facts = [
            (!is_ringing(call)).then(|| text_count("call.one_person", "call.people", people)),
            Some(call_time(call, data)),
            call_room(call, data),
        ];
        let facts = facts.into_iter().flatten().map(|it| it.to_string());
        let facts = facts.collect::<Vec<_>>().join(" · ");
        let path = call.path();
        let replies = path.and_then(|path| data.message_at(path));
        let replies = replies.map_or(0, |line| line.replies.len());
        let chat_label = if replies == 0 {
            text("call.chat")
        } else {
            text_with("call.chat_count", "count", &replies.to_string())
        };
        let has_chat = call.chat.is_some_and(|chat| data.can_write(chat));
        let can_note = data.can_note_call(call.id) && !is_ringing(call);
        let (shell, id) = (self.shell.clone(), call.id);
        let go = move |button: Button, then: fn(&mut Shell, &mut Window, &mut Context<Shell>)| {
            let shell = shell.clone();
            button
                .ghost()
                .on_click(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    // An error means the window closed.
                    _ = shell.update(cx, |shell, cx| then(shell, window, cx));
                })
        };
        h_flex()
            .id(("call-header", id.0))
            .flex_none()
            .h(rems(4.75))
            .px_6()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .child(IconTile::new(
                Icon::new(AppIcon::Phone),
                app_tokens(cx).pastel(1),
                2.75,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_heading().truncate().child(title))
                    .child(
                        div()
                            .id("call-facts")
                            .test_support()
                            .aria_label(facts.clone())
                            .truncate()
                            .type_meta()
                            .tabular()
                            .text_color(theme.muted_foreground)
                            .child(facts),
                    ),
            )
            .children(has_chat.then(|| {
                let chat = Button::new("call-chat")
                    .icon(AppIcon::MessageCircle)
                    .label(chat_label);
                go(chat, Shell::open_call_chat)
            }))
            .children(can_note.then(|| {
                let notes = Button::new("call-notes")
                    .icon(AppIcon::NotebookText)
                    .label(text("call.notes"));
                go(notes, Shell::open_call_notes)
            }))
            .children((!is_ringing(call)).then(|| {
                let task = Button::new("call-task")
                    .icon(AppIcon::ListTodo)
                    .label(text("call.task"));
                go(task, Shell::new_call_task)
            }))
    }

    /// Whoever is called, until they pick up.
    fn render_ringing(&self, cx: &App) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let member = data.member(data.callee()?)?;
        let words = text_with("call.calling", "name", member.first_name());
        Some(
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_5()
                .child(PersonToken::new(member).size(TokenSize::Hero))
                .child(
                    v_flex()
                        .items_center()
                        .gap_1()
                        .child(div().type_title().child(SharedString::from(&member.name)))
                        .child(
                            div()
                                .type_message()
                                .text_color(cx.theme().muted_foreground)
                                .child(words),
                        ),
                )
                .into_any_element(),
        )
    }

    fn render_controls(&self, me: &Caller, call: &Call, cx: &Context<Self>) -> impl IntoElement {
        let is_running = !is_ringing(call);
        let is_sharing = call.sharing == Some(me.member);
        let page = Some(CALL_CONTEXT);
        let (mute, mic) = if me.is_muted {
            ("call.unmute", AppIcon::MicOff)
        } else {
            ("call.mute", AppIcon::Mic)
        };
        let (camera, video) = if me.has_camera {
            ("call.camera_off", AppIcon::Video)
        } else {
            ("call.camera_on", AppIcon::VideoOff)
        };
        let hand = if me.has_hand_up {
            "call.hand_down"
        } else {
            "call.hand_up"
        };
        let (share, screen) = if is_sharing {
            ("call.stop_sharing", AppIcon::ScreenShareOff)
        } else {
            ("call.share", AppIcon::ScreenShare)
        };
        h_flex()
            .flex_none()
            .justify_center()
            .gap_2()
            .px_6()
            .pb_5()
            .child(
                control("call-mute", mic, mute, me.is_muted)
                    .tooltip_with_action(text(mute), &ToggleMute, page)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.change(cx, Workspace::toggle_mute);
                    })),
            )
            .child(
                control("call-camera", video, camera, me.has_camera)
                    .tooltip_with_action(text(camera), &ToggleCamera, page)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.change(cx, Workspace::toggle_camera);
                    })),
            )
            .children(is_running.then(|| {
                control("call-hand", AppIcon::Hand, hand, me.has_hand_up)
                    .tooltip_with_action(text(hand), &RaiseHand, page)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.change(cx, Workspace::toggle_hand);
                    }))
            }))
            .children(is_running.then(|| self.render_reactions(cx)))
            .children(is_running.then(|| {
                control("call-share", screen, share, is_sharing)
                    .tooltip(text(share))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.change(cx, Workspace::toggle_sharing);
                    }))
            }))
            .child(self.render_leave(is_running))
    }

    fn render_leave(&self, is_running: bool) -> impl IntoElement + use<> {
        let shell = self.shell.clone();
        let label = if is_running {
            "call.leave"
        } else {
            "call.give_up"
        };
        Button::new("call-leave")
            .primary()
            .h(rems(2.75))
            .px_4()
            .ml_2()
            .icon(AppIcon::PhoneOff)
            .label(text(label))
            .tooltip_with_action(text(label), &LeaveCall, Some("Shell"))
            .on_click(move |_, window, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| shell.leave_call(window, cx));
            })
    }

    fn render_reactions(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (view, workspace) = (cx.weak_entity(), self.workspace.clone());
        Popover::new("call-reactions")
            .anchor(gpui_kit::Anchor::BottomCenter)
            .p_1()
            .trigger(
                control(
                    "call-react",
                    AppIcon::FaceSlightlySmilingPlus,
                    "chat.react",
                    false,
                )
                .tooltip(text("chat.react")),
            )
            .content(move |popover, _, cx: &mut Context<PopoverState>| {
                let focus = popover.focus_handle(cx);
                let buttons = ReactionKind::ALL.map(|kind| {
                    let label = reaction_label(&kind, workspace.read(cx));
                    let glyph = ReactionGlyph::new(&kind, 1.5, workspace.read(cx));
                    let view = view.clone();
                    Button::new(SharedString::from(format!("call-react-{kind:?}")))
                        .ghost()
                        .size(rems(2.5))
                        .accessibility_label(label.clone())
                        .tooltip(label)
                        .child(glyph)
                        .on_click(cx.listener(move |popover, _, window, cx| {
                            // An error means the page closed.
                            _ = view.update(cx, |view, cx| view.react(kind.clone(), cx));
                            popover.dismiss(window, cx);
                        }))
                });
                h_flex()
                    .gap_1()
                    .children(buttons)
                    .focus_trap("call-reaction-row", &focus)
            })
    }
}

fn is_ringing(call: &Call) -> bool {
    call.state == CallState::Ringing
}

fn control(id: &'static str, icon: AppIcon, label: &str, is_on: bool) -> Button {
    Button::new(id)
        .outline()
        .size(rems(2.75))
        .icon(Icon::new(icon))
        .selected(is_on)
        .accessibility_label(text(label))
}

impl Render for CallView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = v_flex()
            .id("call-page")
            .test_support()
            .key_context(CALL_CONTEXT)
            .track_focus(&self.focus)
            .size_full();
        let data = self.workspace.read(cx);
        let call = data.my_call();
        let Some((call, me)) = call.and_then(|call| Some((call, call.caller(data.me())?))) else {
            return page;
        };
        let speaker = self.talk.read(cx).speaker();
        let people = match self.render_ringing(cx) {
            Some(ringing) => ringing,
            None => tiles(call, speaker, data, cx),
        };
        page.on_action(cx.listener(|this, _: &ToggleCamera, _, cx| {
            this.change(cx, Workspace::toggle_camera);
        }))
        .on_action(cx.listener(|this, _: &RaiseHand, _, cx| {
            this.change(cx, Workspace::toggle_hand);
        }))
        .child(self.render_header(call, cx))
        .child(div().flex_1().min_h_0().px_6().pt_5().pb_3().child(people))
        .child(
            div()
                .flex_none()
                .px_6()
                .pb_3()
                .text_center()
                .type_meta()
                .text_color(cx.theme().muted_foreground)
                .child(text("call.no_sound_yet")),
        )
        .child(self.render_controls(me, call, cx))
    }
}
