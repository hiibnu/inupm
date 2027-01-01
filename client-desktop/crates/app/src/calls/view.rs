//! The page of the call that the current member is in, or is about to be in.

use std::collections::HashMap;

use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, FocusTrapElement, Icon, Selectable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        popover::{Popover, PopoverState},
        v_flex,
    },
    div, rems,
};
use inupm_domain::{
    Call, CallState, Caller, ConversationKind, MemberId, Message, ReactionKind, Workspace,
};
use inupm_media::{Media, Tile, TileKind, Trouble};
use inupm_protocol::{CallSeat, limits};
use inupm_ui::{
    IconTile, PersonToken, ReactionGlyph, Talk, TokenSize, TypeScale, app_tokens, reaction_label,
    text, text_count, text_with,
};

use super::{
    CALL_CONTEXT, LeaveCall, RaiseHand, ToggleCamera, ToggleMute, call_room, call_time,
    devices::device_menu,
    line_words,
    picture::{Live, Picture},
    sources::ask_source,
    tile::{shown_people, tiles},
};
use crate::{
    Shell,
    remote::{self, CallPlace, REACTION, Remote, Stay},
};

pub struct CallView {
    workspace: Entity<Workspace>,
    /// Holds the media, unless calls are only played.
    remote: Option<Entity<Remote>>,
    shell: WeakEntity<Shell>,
    talk: Entity<Talk>,
    /// Takes the last reaction away.
    reaction: Task<()>,
    is_seen: bool,
    /// What the media were last asked to show, and for which stay.
    looks_at: Option<(CallSeat, Vec<Tile>)>,
    pictures: HashMap<Tile, Entity<Picture>>,
    focus: FocusHandle,
    /// Closes the dialog that asks what to share with the call it is for.
    asks: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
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
        let remote = remote::current(cx);
        let follow = |this: &mut Self, cx: &mut Context<Self>| {
            this.follow_pictures(cx);
            cx.notify();
        };
        let mut subscriptions = vec![
            cx.observe(&workspace, move |this, _, cx| follow(this, cx)),
            cx.observe(&talk, |_, _, cx| cx.notify()),
        ];
        subscriptions.extend(
            remote
                .as_ref()
                .map(|remote| cx.observe(remote, move |this, _, cx| follow(this, cx))),
        );
        Self {
            _subscriptions: subscriptions,
            workspace,
            remote,
            shell,
            talk,
            reaction: Task::ready(()),
            is_seen: false,
            looks_at: None,
            pictures: HashMap::new(),
            focus: cx.focus_handle(),
            asks: None,
        }
    }

    /// Nobody speaks, and no picture comes, while nobody could see it.
    pub fn set_seen(&mut self, is_seen: bool, cx: &mut Context<Self>) {
        self.is_seen = is_seen;
        let server = self.server(cx).cloned();
        self.talk.update(cx, |talk, cx| {
            talk.set_heard(is_seen && server.is_none(), cx);
        });
        if let Some(server) = server {
            server.update(cx, |remote, cx| remote.see_call(is_seen, cx));
        }
        self.follow_pictures(cx);
    }

    /// What holds the media of the calls in the open workspace.
    fn server(&self, cx: &App) -> Option<&Entity<Remote>> {
        let server = self.remote.as_ref();
        server.filter(|_| self.workspace.read(cx).is_on_server())
    }

    fn stay<'a>(&self, cx: &'a App) -> Option<&'a Stay> {
        self.server(cx)?.read(cx).stay()
    }

    /// The tiles on the screen that have a picture.
    fn tiles_in_sight(&self, stay: &Stay, cx: &App) -> Vec<Tile> {
        let data = self.workspace.read(cx);
        let Some(call) = data.my_call().filter(|_| self.is_seen) else {
            return Vec::new();
        };
        let screen = call.sharing.filter(|it| *it != data.me());
        let screen = screen.and_then(|it| stay.tile(it, TileKind::Screen));
        let people = shown_people(call).iter().filter(|it| it.has_camera);
        let cameras = people.filter_map(|it| stay.tile(it.member, TileKind::Camera));
        let all = screen.into_iter().chain(cameras);
        all.take(limits::CALL_PICTURES).collect()
    }

    /// Asks for the pictures that are on the screen now, and for no others.
    fn follow_pictures(&mut self, cx: &mut Context<Self>) {
        let look = self
            .stay(cx)
            .map(|stay| (stay.seat(), self.tiles_in_sight(stay, cx)));
        if look == self.looks_at {
            return;
        }
        let server = self.server(cx).cloned();
        if let (Some((_, tiles)), Some(server)) = (&look, server) {
            server.read(cx).look_at(tiles.clone());
            self.pictures.retain(|tile, _| tiles.contains(tile));
            for tile in tiles {
                if !self.pictures.contains_key(tile)
                    && let Some(frames) = server.read(cx).frames(*tile)
                {
                    let picture = cx.new(|cx| Picture::new(tile.kind, frames, cx));
                    self.pictures.insert(*tile, picture);
                }
            }
        } else {
            self.pictures.clear();
        }
        self.looks_at = look;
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
        if let Some(server) = self.server(cx) {
            server.read(cx).react_in_call(&kind);
            return;
        }
        self.change(cx, |data| data.react_in_call(Some(kind)));
        self.reaction = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REACTION).await;
            // An error means the page closed.
            _ = this.update(cx, |this, cx| {
                this.change(cx, |data| data.react_in_call(None));
            });
        });
    }

    fn toggle_sharing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.server(cx).cloned() else {
            self.change(cx, Workspace::toggle_sharing);
            return;
        };
        let stay = server.read(cx).stay().filter(|it| !it.is_sharing());
        // The tests play a system that leaves the question to the application.
        let is_asked = cfg!(test) || Media::picks_source();
        if let Some(seat) = stay.map(Stay::seat).filter(|_| is_asked) {
            self.ask_what_to_share(&server, seat, window, cx);
        } else {
            server.read(cx).toggle_sharing();
        }
    }

    fn ask_what_to_share(
        &mut self,
        server: &Entity<Remote>,
        seat: CallSeat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let looking = server.update(cx, Remote::sources);
        let found = async {
            let all = looking.await.into_iter();
            all.map(|it| (it.kind, it.title.clone(), it)).collect()
        };
        let remote = server.downgrade();
        let pick = move |source, _: &mut Window, cx: &mut App| {
            // An error means that the application ends.
            _ = remote.update(cx, |remote, _| remote.share(seat, source));
        };
        let dialog = ask_source(found, pick, window, cx);
        self.asks = Some(window.observe(server, cx, move |server, window, cx| {
            if server.read(cx).stay().map(Stay::seat) != Some(seat) {
                window.close_dialog_by_id(dialog, cx);
            }
        }));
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
        let replies = replies.map_or(0, Message::reply_count);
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

    /// Until the server answers.
    fn render_asking(&self, place: CallPlace, cx: &App) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let chat = data.conversation(place.chat)?;
        let meeting = place.meeting.and_then(|id| data.any_meeting(id));
        let member = match chat.kind {
            ConversationKind::Direct(member) if meeting.is_none() => data.member(member),
            _ => None,
        };
        let face = match member {
            Some(member) => PersonToken::new(member)
                .size(TokenSize::Hero)
                .into_any_element(),
            None => IconTile::new(Icon::new(AppIcon::Phone), app_tokens(cx).pastel(1), 5.)
                .into_any_element(),
        };
        let title = meeting.map_or_else(|| chat.title().clone(), |it| it.title.to_string());
        let title = SharedString::from(title);
        Some(
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_8()
                .child(waiting(face, title, text("call.connecting"), cx))
                .child(self.render_leave(false))
                .into_any_element(),
        )
    }

    /// How the call is connected and what it goes on without. A call that is only
    /// played says so.
    fn render_state(&self, cx: &App) -> impl IntoElement + use<> {
        let words = match self.stay(cx) {
            Some(stay) => {
                let troubles = stay.troubles().iter().map(|it| text(trouble_words(*it)));
                line_words(Some(stay.line()))
                    .into_iter()
                    .chain(troubles)
                    .collect()
            }
            None => vec![text("call.no_sound_yet")],
        };
        v_flex()
            .id("call-state")
            .test_support()
            .role(Role::Status)
            .aria_label(words.join(" "))
            .flex_none()
            // The tiles stay where they are when something is said.
            .min_h(rems(2.))
            .px_6()
            .pb_3()
            .items_center()
            .text_center()
            .type_meta()
            .text_color(cx.theme().muted_foreground)
            .children(words)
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
                .child(waiting(
                    PersonToken::new(member)
                        .size(TokenSize::Hero)
                        .into_any_element(),
                    SharedString::from(&member.name),
                    words,
                    cx,
                ))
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
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_sharing(window, cx)))
            }))
            .children(self.server(cx).map(|server| {
                let button = control("call-devices", AppIcon::Settings2, "call.devices", false);
                device_menu(button, server)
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

/// Someone or something that is waited for.
fn waiting(
    face: AnyElement,
    title: SharedString,
    words: SharedString,
    cx: &App,
) -> impl IntoElement + use<> {
    v_flex()
        .id("call-waiting")
        .test_support()
        .role(Role::Status)
        .aria_label(format!("{title}. {words}"))
        .items_center()
        .gap_5()
        .child(face)
        .child(
            v_flex()
                .items_center()
                .gap_1()
                .child(div().type_title().child(title))
                .child(
                    div()
                        .type_message()
                        .text_color(cx.theme().muted_foreground)
                        .child(words),
                ),
        )
}

pub fn trouble_words(trouble: Trouble) -> &'static str {
    // Every system has another place where that is allowed.
    let here = |mac, windows, linux| {
        if cfg!(target_os = "macos") {
            mac
        } else if cfg!(windows) {
            windows
        } else {
            linux
        }
    };
    match trouble {
        Trouble::MicrophoneRefused => here(
            "call.microphone_refused",
            "call.microphone_refused_windows",
            "call.microphone_refused_linux",
        ),
        Trouble::CameraRefused => here(
            "call.camera_refused",
            "call.camera_refused_windows",
            "call.camera_refused_linux",
        ),
        // Only macOS has a permission for it.
        Trouble::ScreenRefused => here("call.screen_refused", "call.no_sharing", "call.no_sharing"),
        Trouble::ScreenGone => "call.screen_gone",
        Trouble::NoSharing => "call.no_sharing",
        Trouble::NoMicrophone => "call.no_microphone",
        Trouble::NoSpeaker => "call.no_speaker",
        Trouble::NoCamera => "call.no_camera",
        Trouble::MicrophoneFailed => "call.microphone_failed",
        Trouble::CameraFailed => "call.camera_failed",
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
        let asked = self.server(cx).and_then(|it| it.read(cx).called_place());
        if let Some(asking) = asked.and_then(|place| self.render_asking(place, cx)) {
            return page.child(asking);
        }
        let data = self.workspace.read(cx);
        let call = data.my_call();
        let Some((call, me)) = call.and_then(|call| Some((call, call.caller(data.me())?))) else {
            return page;
        };
        let speaker = self.talk.read(cx).speaker();
        let live = self.stay(cx).map(|stay| Live {
            stay,
            pictures: &self.pictures,
        });
        let people = match self.render_ringing(cx) {
            Some(ringing) => ringing,
            None => tiles(call, speaker, live, data, cx),
        };
        page.on_action(cx.listener(|this, _: &ToggleCamera, _, cx| {
            this.change(cx, Workspace::toggle_camera);
        }))
        .on_action(cx.listener(|this, _: &RaiseHand, _, cx| {
            this.change(cx, Workspace::toggle_hand);
        }))
        .child(self.render_header(call, cx))
        .child(div().flex_1().min_h_0().px_6().pt_5().pb_3().child(people))
        .child(self.render_state(cx))
        .child(self.render_controls(me, call, cx))
    }
}
