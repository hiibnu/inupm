use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PinchEvent, Pixels, Point, Render,
    Role, ScrollEvent, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    canvas,
    component::{ActiveTheme, Icon, h_flex},
    div, font,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{ConversationId, Member, MemberId, Presence, Room, RoomId, Vec2, Workspace};
use inupm_ui::{
    Facing, IconTile, Step, Talk, TypeScale, app_tokens, switch_option, text, text_count, text_with,
};

use crate::{
    GoToDesk, KnockNearby, ToggleLayout, ToggleMinimap, WaveNearby, ZoomIn, ZoomOut,
    art::Sprite,
    list::{Row, Stop},
    minimap,
    paint::{self, ActorSprite, Camera, Colors, DeskLabel, Emote, RoomLabel, Scene, Target},
    props::{Prop, props},
    sprites::Sprites,
    world::{Actor, ActorId, Direction, Entry, World},
};

const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.;
pub(crate) const ZOOM_STEP: f32 = 1.2;
/// Time for the camera to close about two thirds of its distance.
const FOLLOW_SECONDS: f32 = 0.12;
const AT_DESK: f32 = 40.;
const SETTLED: f32 = 0.25;
/// Movement in pixels that turns a press into a drag.
const DRAG_START: f64 = 3.;

/// How long a remark about what just happened stays.
const NOTICE: Duration = Duration::from_secs(4);
/// The minimap needs a map this large to be worth the space it covers.
const MINIMAP_SPACE: (Pixels, Pixels) = (px(480.), px(320.));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfficeEvent {
    /// `focus` asks for the keyboard to follow into the panel.
    OpenPerson {
        member: MemberId,
        focus: bool,
    },
    OpenRoom {
        room: RoomId,
        focus: bool,
    },
    OpenChannel(ConversationId),
    /// Someone moved between rooms or a door opened or shut.
    Changed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Map,
    List,
}

/// What the width of the page leaves room for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Space {
    #[default]
    Full,
    /// The status no longer fits next to the commands.
    Medium,
    /// The switch between map and list shows icons only, too.
    Narrow,
}

impl Space {
    fn of(width: Pixels) -> Self {
        if width >= px(884.) {
            Self::Full
        } else if width >= px(644.) {
            Self::Medium
        } else {
            Self::Narrow
        }
    }
}

pub struct OfficeView {
    pub(crate) workspace: Entity<Workspace>,
    pub(crate) world: World,
    layout: Layout,
    pub(crate) space: Space,
    sight: Sight,
    camera: Camera,
    is_following: bool,
    is_ticking: bool,
    last_tick: Option<Instant>,
    press: Option<Press>,
    /// Where the last press landed on the floor, and on what, if it was on
    /// the map. A second click walks there, even if a panel moved or covered
    /// the map in between.
    pressed: Option<(Vec2, Option<Target>)>,
    pub(crate) bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(crate) minimap: Rc<Cell<Bounds<Pixels>>>,
    pub(crate) is_minimap_shown: bool,
    /// From the last frame. Later ones lie on top.
    targets: Targets,
    /// A remark about what just happened, for a few seconds.
    notice: Option<SharedString>,
    notice_timer: Task<()>,
    /// Passes the word around while the current member can hear a meeting.
    talk: Entity<Talk>,
    /// Who sat where when the office last looked at the calls.
    pub(crate) seated: Vec<(MemberId, RoomId)>,
    /// The room that the current member entered without a connection. Its call
    /// begins once there is one.
    pub(crate) waits_in: Option<RoomId>,
    /// The rows of the list, from top to bottom.
    pub(crate) stops: Vec<Stop>,
    pub(crate) scroll: ScrollHandle,
    props: Rc<[Prop]>,
    sprites: Rc<RefCell<Sprites>>,
    pub(crate) focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// Whether anyone can see the office.
struct Sight {
    /// False while another page covers the office. Nothing moves then.
    is_shown: bool,
    is_window_active: bool,
}

impl Sight {
    fn is_seen(&self) -> bool {
        self.is_shown && self.is_window_active
    }
}

/// What a frame painted that can be clicked.
type Targets = Rc<RefCell<Vec<(Target, Bounds<Pixels>)>>>;

/// The pointer went down on the map and has not come up yet.
struct Press {
    last: Point<Pixels>,
    target: Option<Target>,
    is_drag: bool,
}

impl EventEmitter<OfficeEvent> for OfficeView {}

impl Focusable for OfficeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OfficeView {
    pub fn new(
        workspace: Entity<Workspace>,
        world: World,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        let talk = cx.new(|cx| Talk::new(workspace.clone(), cx));
        let seated = workspace.read(cx).seated();
        let mut subscriptions = vec![
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.follow_calls(window, cx);
                cx.notify();
            }),
            cx.observe(&talk, |_, _, cx| cx.notify()),
            // The commands on the map pass keys on to it, so they count too.
            cx.on_focus_out(&focus, window, |this, _, _, _| this.world.release_all()),
            cx.observe_window_activation(window, |this, window, cx| {
                this.sight.is_window_active = window.is_window_active();
                if !this.sight.is_window_active {
                    this.world.release_all();
                }
                this.follow_talk(cx);
            }),
        ];
        let camera = Camera {
            center: world.me().position,
            zoom: 1.,
        };
        let stops = stops(&workspace, &world, cx);
        subscriptions.extend(stops.iter().enumerate().map(|(ix, stop)| {
            let child = Stop::child(ix, stop.row);
            cx.on_focus_in(&stop.focus, window, move |this, _, _| {
                this.scroll.scroll_to_item(child);
            })
        }));
        let props = props(world.floor(), world.walls()).into();
        Self {
            workspace,
            world,
            layout: Layout::Map,
            space: Space::default(),
            sight: Sight {
                is_shown: true,
                is_window_active: true,
            },
            camera,
            is_following: true,
            is_ticking: false,
            last_tick: None,
            press: None,
            pressed: None,
            bounds: Rc::default(),
            minimap: Rc::default(),
            is_minimap_shown: true,
            targets: Rc::default(),
            notice: None,
            notice_timer: Task::ready(()),
            talk,
            seated,
            waits_in: None,
            stops,
            scroll: ScrollHandle::new(),
            props,
            sprites: Rc::default(),
            focus,
            _subscriptions: subscriptions,
        }
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// Crowds the floor for a load test. See [`World::add_extras`].
    pub fn add_extras(
        &mut self,
        count: usize,
        moving: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.world.add_extras(count, moving);
        self.wake(window, cx);
    }

    pub fn stop(&mut self) {
        self.world.release_all();
    }

    /// Whether the map is asking for frames. False whenever nothing moves.
    pub fn is_animating(&self) -> bool {
        self.is_ticking
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// The spot on the floor in the middle of the map.
    pub fn camera_center(&self) -> Vec2 {
        self.visible_camera().center
    }

    /// What can be clicked on the map, and where. Later ones lie on top.
    pub fn targets(&self) -> Vec<(Target, Bounds<Pixels>)> {
        self.targets.borrow().clone()
    }

    /// Who speaks right now in the meeting the current member is in.
    pub fn speaker(&self, cx: &App) -> Option<MemberId> {
        self.talk.read(cx).speaker()
    }

    /// Tells the office whether it is on screen. While it is not, everyone
    /// stays where they are.
    pub fn set_shown(&mut self, is_shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.sight.is_shown = is_shown;
        if is_shown {
            let is_behind = self.is_following && self.camera.center != self.world.me().position;
            if is_behind || self.world.is_moving() {
                self.wake(window, cx);
            }
        } else {
            self.world.release_all();
        }
        self.follow_talk(cx);
    }

    pub fn set_layout(&mut self, layout: Layout, window: &mut Window, cx: &mut Context<Self>) {
        self.world.release_all();
        self.layout = layout;
        self.is_following = true;
        self.focus.focus(window, cx);
        self.wake(window, cx);
        cx.notify();
    }

    /// Starts the frame loop unless it already runs. The loop ends by itself
    /// once nothing moves.
    pub fn wake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ticking && self.sight.is_shown {
            self.is_ticking = true;
            self.last_tick = None;
            cx.on_next_frame(window, Self::tick);
        }
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sight.is_shown {
            self.is_ticking = false;
            return;
        }
        let now = cx.background_executor().now();
        let seconds = self
            .last_tick
            .replace(now)
            .map_or(1. / 120., |last| (now - last).as_secs_f32());
        let before = self.situation();
        self.world.step(seconds);
        let is_settled = self.follow(seconds, cx.reduce_motion());
        if self.world.is_moving() || !is_settled {
            cx.on_next_frame(window, Self::tick);
        } else {
            self.is_ticking = false;
        }
        if self.situation() != before {
            let admitted = self.world.admitted().filter(|_| before.1.is_some());
            if let Some(room) = admitted.and_then(|id| self.world.room(id)) {
                let notice = text_with("office.answered", "room", &room.name);
                self.tell(notice, cx);
            }
            self.follow_steps(before.0, cx);
            self.follow_talk(cx);
            cx.emit(OfficeEvent::Changed);
        }
        cx.notify();
    }

    /// Everything about the current member that other views show.
    pub(crate) fn situation(&self) -> (Option<RoomId>, Option<RoomId>, Option<RoomId>) {
        let room = self.world.room_at(self.world.me().position);
        (
            room.map(|room| room.id),
            self.world.knocking(),
            self.world.admitted(),
        )
    }

    /// Lets people speak in turn while the current member is with them, and
    /// stops as soon as nobody could see it.
    pub(crate) fn follow_talk(&mut self, cx: &mut Context<Self>) {
        let is_seen = self.sight.is_seen();
        let is_heard = is_seen && self.is_in_own_call(cx);
        self.talk
            .update(cx, |talk, cx| talk.set_heard(is_heard, cx));
    }

    pub(crate) fn is_shown(&self) -> bool {
        self.sight.is_shown
    }

    pub(crate) fn follow_me(&mut self) {
        self.is_following = true;
    }

    /// Shows a remark for a few seconds.
    fn tell(&mut self, notice: SharedString, cx: &mut Context<Self>) {
        self.notice = Some(notice);
        self.notice_timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE).await;
            // An error means the office is gone.
            _ = this.update(cx, |this, cx| {
                this.notice = None;
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Whether this member is on the floor.
    pub fn is_here(&self, member: MemberId) -> bool {
        self.world.actor(member).is_some()
    }

    pub fn wave_at(&mut self, member: MemberId, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_here(member) {
            self.wave(&[member], window, cx);
        }
    }

    pub(crate) fn wave_nearby(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let people: Vec<MemberId> = self.world.hearing().collect();
        self.wave(&people, window, cx);
    }

    fn wave(&mut self, people: &[MemberId], window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.read(cx);
        let members: Vec<&Member> = people
            .iter()
            .filter_map(|id| workspace.member(*id))
            .collect();
        if members.is_empty() {
            return;
        }
        // Whoever is focusing or away should not feel obliged to answer.
        let answering: Vec<MemberId> = members
            .iter()
            .filter(|member| matches!(member.presence, Presence::Open | Presence::InConversation))
            .map(|member| member.id)
            .collect();
        let names: Vec<&str> = members.iter().map(|member| member.first_name()).collect();
        let key = if answering.is_empty() {
            "office.waved_quietly"
        } else {
            "office.waved"
        };
        let notice = text_with(key, "names", &names.join(", "));
        self.world.wave();
        self.world.wave_back(answering);
        self.tell(notice, cx);
        self.wake(window, cx);
    }

    /// Walks to the door of a room in use and knocks.
    pub fn knock(&mut self, room: RoomId, window: &mut Window, cx: &mut Context<Self>) {
        self.world.knock(room);
        self.set_off(window, cx);
    }

    fn knock_nearby(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(room) = self.world.shut_door_nearby().map(|room| room.id) {
            self.knock(room, window, cx);
        }
    }

    /// Walks into a room, or knocks if it is in use.
    pub fn knock_or_enter(&mut self, room: RoomId, window: &mut Window, cx: &mut Context<Self>) {
        match self.entry(room) {
            Some(Entry::Shut) => self.knock(room, window, cx),
            Some(Entry::Open) => {
                self.world.enter(room);
                self.set_off(window, cx);
            }
            Some(Entry::Inside | Entry::Knocking) | None => {}
        }
    }

    pub fn entry(&self, room: RoomId) -> Option<Entry> {
        self.world.room(room).map(|room| self.world.entry(room))
    }

    /// Walks over to someone.
    pub fn visit(&mut self, member: MemberId, window: &mut Window, cx: &mut Context<Self>) {
        let shut = self.world.walk_to_member(member);
        self.explain_door(shut, cx);
        self.set_off(window, cx);
    }

    fn explain_door(&mut self, shut: Option<RoomId>, cx: &mut Context<Self>) {
        if let Some(room) = shut.and_then(|id| self.world.room(id)) {
            let notice = text_with("office.shut", "room", &room.name);
            self.tell(notice, cx);
        }
    }

    /// Follows the current member, who starts to walk.
    fn set_off(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_following = true;
        self.wake(window, cx);
        cx.emit(OfficeEvent::Changed);
        cx.notify();
    }

    pub(crate) fn toggle_minimap(&mut self, cx: &mut Context<Self>) {
        if self.layout == Layout::List {
            return;
        }
        self.is_minimap_shown = !self.is_minimap_shown;
        cx.notify();
    }

    /// Moves the camera to a point of the minimap.
    pub(crate) fn look_at(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let floor = self.world.floor().bounds;
        self.camera.center = minimap::to_world(at, self.minimap.get(), floor);
        self.camera = self.visible_camera();
        self.is_following = false;
        cx.notify();
    }

    /// Whether the pointer went down on the map and is still held.
    pub(crate) fn is_dragging(&self) -> bool {
        self.press.is_some()
    }

    /// Moves the camera towards the current member. Returns whether it is
    /// there.
    fn follow(&mut self, seconds: f32, reduce_motion: bool) -> bool {
        if !self.is_following {
            return true;
        }
        let target = self.world.me().position;
        if reduce_motion || self.camera.center.distance(target) < SETTLED {
            self.camera.center = target;
            return true;
        }
        let share = 1. - (-seconds / FOLLOW_SECONDS).exp();
        self.camera.center.x += (target.x - self.camera.center.x) * share;
        self.camera.center.y += (target.y - self.camera.center.y) * share;
        false
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt {
            return;
        }
        if let Some(direction) = direction_for(&event.keystroke.key) {
            cx.stop_propagation();
            // A command wins over a key that was already down.
            if !event.is_held {
                self.walk(direction, window, cx);
            }
        }
    }

    pub fn walk(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        self.world.hold(direction);
        self.is_following = true;
        self.wake(window, cx);
    }

    fn on_key_up(&mut self, event: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if let Some(direction) = direction_for(&event.keystroke.key) {
            self.world.release(direction);
        }
    }

    /// macOS does not send key-up events while Command is held.
    fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if event.modifiers.platform {
            self.world.release_all();
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        let at = self
            .visible_camera()
            .to_world(event.position, self.bounds.get());
        let target = self.target_at(event.position);
        self.pressed = Some((at, target));
        self.press = Some(Press {
            last: event.position,
            target,
            is_drag: false,
        });
    }

    /// Sees every press in the window before anything else does. The first
    /// click may have opened a panel under the pointer, and the second one
    /// still belongs to the map.
    fn on_any_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.click_count < 2 {
            self.pressed = None;
        }
        let Some((at, target)) = self.pressed else {
            return;
        };
        cx.stop_propagation();
        window.prevent_default();
        // The first click on a knock button already did everything.
        if event.click_count == 2 && !matches!(target, Some(Target::Knock(_))) {
            let shut = self.world.walk_to(at);
            self.explain_door(shut, cx);
            self.set_off(window, cx);
        }
    }

    fn target_at(&self, at: Point<Pixels>) -> Option<Target> {
        let targets = self.targets.borrow();
        let hit = targets.iter().rev().find(|(_, area)| area.contains(&at));
        hit.map(|(target, _)| *target)
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Press {
            target: Some(target),
            is_drag: false,
            ..
        }) = self.press.take()
        {
            match target {
                Target::Person(member) => cx.emit(OfficeEvent::OpenPerson {
                    member,
                    focus: false,
                }),
                Target::Room(room) => cx.emit(OfficeEvent::OpenRoom { room, focus: false }),
                Target::Knock(room) => self.knock(room, window, cx),
            }
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.press = None;
            return;
        }
        let Some(press) = &mut self.press else {
            return;
        };
        let delta = event.position - press.last;
        if press.is_drag || delta.magnitude() > DRAG_START {
            press.is_drag = true;
            press.last = event.position;
            self.pan(delta, cx);
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(window.line_height());
        self.pan(delta, cx);
    }

    fn pan(&mut self, delta: Point<Pixels>, cx: &mut Context<Self>) {
        // Starting from what is visible avoids a dead zone at the floor's edge.
        self.camera = self.visible_camera();
        self.camera.center.x -= f32::from(delta.x) / self.camera.zoom;
        self.camera.center.y -= f32::from(delta.y) / self.camera.zoom;
        self.camera = self.visible_camera();
        self.is_following = false;
        cx.notify();
    }

    fn visible_camera(&self) -> Camera {
        self.camera
            .within(self.world.floor().bounds, self.bounds.get().size)
    }

    fn on_pinch(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_by(1. + event.delta, cx);
    }

    pub fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        if self.layout == Layout::List {
            return;
        }
        self.camera.zoom =
            (self.camera.zoom * factor).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        cx.notify();
    }

    pub(crate) fn go_to_desk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.world.walk_to_my_desk();
        self.set_off(window, cx);
    }

    /// Everyone in a room, the current member included.
    pub fn people_in(&self, room: &Room) -> impl Iterator<Item = MemberId> {
        self.world
            .actors()
            .iter()
            .filter_map(|actor| match actor.id {
                ActorId::Member(id) if room.bounds.contains(actor.position) => Some(id),
                _ => None,
            })
    }

    /// How many people use a room.
    pub fn occupancy(&self, room: &Room) -> SharedString {
        match self.people_in(room).count() {
            0 => text("office.empty_room"),
            count => text_count("office.one_inside", "office.in_use", count as u64),
        }
    }

    /// The same with their names.
    pub(crate) fn room_detail(&self, room: &Room, cx: &App) -> SharedString {
        let workspace = self.workspace.read(cx);
        let names: Vec<SharedString> = self
            .people_in(room)
            .filter_map(|id| workspace.member(id))
            .map(|member| {
                if member.id == workspace.me() {
                    text("office.you")
                } else {
                    member.first_name().to_owned().into()
                }
            })
            .collect();
        if names.is_empty() {
            self.occupancy(room)
        } else {
            format!("{}: {}", self.occupancy(room), names.join(", ")).into()
        }
    }

    /// Where someone is, in words that fit into a sentence.
    pub(crate) fn place(&self, member: MemberId, cx: &App) -> SharedString {
        let Some(actor) = self.world.actor(member) else {
            return text("office.not_here");
        };
        if let Some(room) = self.world.room_at(actor.position) {
            return text_with("office.in_room", "room", &room.name);
        }
        let mut desks = self.world.floor().desks.iter();
        let is_home = desks
            .any(|desk| desk.owner == Some(member) && actor.position.distance(desk.seat) < AT_DESK);
        let is_me = member == self.workspace.read(cx).me();
        text(match (is_home, is_me) {
            (true, true) => "office.at_my_desk",
            (true, false) => "office.at_desk",
            (false, _) => "office.on_floor",
        })
    }

    /// The latest news, or else who is near.
    pub(crate) fn status(&self, cx: &App) -> SharedString {
        if let Some(notice) = &self.notice {
            return notice.clone();
        }
        let knocking = self.world.knocking().and_then(|id| self.world.room(id));
        if let Some(room) = knocking {
            return text_with("office.knocking_at", "room", &room.name);
        }
        let speaker = self
            .speaker(cx)
            .and_then(|id| self.workspace.read(cx).member(id));
        match speaker {
            Some(member) => text_with("office.speaking", "name", member.first_name()),
            None => self.nearby_label(cx),
        }
    }

    fn build_scene(&self, cx: &App) -> Scene {
        let theme = cx.theme();
        let tokens = app_tokens(cx);
        let workspace = self.workspace.read(cx);
        let mut actors: Vec<ActorSprite> = self
            .world
            .actors()
            .iter()
            .map(|actor| self.sprite(actor, cx.reduce_motion(), cx))
            .collect();
        actors.sort_by(|a, b| a.position.y.total_cmp(&b.position.y));

        let rooms = self
            .world
            .floor()
            .rooms
            .iter()
            .map(|room| RoomLabel {
                name: (&room.name).into(),
                detail: self.occupancy(room),
                knock: (self.world.entry(room) == Entry::Shut).then(|| text("office.knock")),
            })
            .collect();
        let doors = self.world.doors().iter();
        let doors = doors
            .map(|open| {
                if cx.reduce_motion() {
                    open.round()
                } else {
                    *open
                }
            })
            .collect();
        let desks = self
            .world
            .floor()
            .desks
            .iter()
            .filter_map(|desk| {
                let owner = workspace.member(desk.owner?)?;
                // Someone at their desk already has a name under them.
                let is_home = self.world.actors().iter().any(|actor| {
                    actor.id == ActorId::Member(owner.id)
                        && actor.position.distance(desk.seat) < AT_DESK
                });
                if is_home {
                    return None;
                }
                Some(DeskLabel {
                    at: Vec2::new(desk.seat.x, desk.seat.y - 48.),
                    name: owner.first_name().to_owned().into(),
                    presence: owner.presence,
                    is_quiet: workspace.quiet_until(owner.id).is_some(),
                })
            })
            .collect();

        Scene {
            camera: self.camera,
            floor: self.world.floor().clone(),
            props: self.props.clone(),
            sprites: self.sprites.clone(),
            actors,
            rooms,
            doors,
            desks,
            me: workspace.me(),
            my_room: self
                .world
                .room_at(self.world.me().position)
                .map(|room| room.id),
            hearing: self.world.hearing().collect::<HashSet<_>>(),
            tokens,
            colors: Colors {
                surface: theme.background,
                popover: theme.popover,
                text: theme.foreground,
                muted: theme.muted_foreground,
                accent: theme.link,
            },
            font: font(theme.font_family.clone()),
        }
    }

    fn sprite(&self, actor: &Actor, reduce_motion: bool, cx: &App) -> ActorSprite {
        let workspace = self.workspace.read(cx);
        let members = workspace.members();
        let (member, look) = match actor.id {
            ActorId::Member(id) => {
                let member = workspace.member(id);
                (member, member.unwrap_or(&members[0]).look)
            }
            ActorId::Extra(id) => {
                let ix = usize::try_from(id).unwrap_or(0) % members.len();
                (None, members[ix].look)
            }
        };
        let is_seated = actor.walked == 0. && self.world.is_seat(actor.position);
        let facing = match actor.facing {
            _ if is_seated => Facing::Front,
            Direction::Down => Facing::Front,
            Direction::Up => Facing::Back,
            Direction::Left => Facing::Left,
            Direction::Right => Facing::Right,
        };
        let step = if is_seated {
            Step::Seated
        } else if reduce_motion {
            Step::Standing
        } else {
            step(actor.walked)
        };
        ActorSprite {
            member: member.map(|member| member.id),
            position: actor.position,
            is_seated,
            sprite: Sprite::Figure(look, facing, step),
            name: member.map_or_default(|member| member.first_name().to_owned().into()),
            presence: member.map_or(Presence::Offline, |member| member.presence),
            is_quiet: member.is_some_and(|it| workspace.quiet_until(it.id).is_some()),
            emote: member.and_then(|member| self.emote(member.id, reduce_motion, cx)),
        }
    }

    fn emote(&self, id: MemberId, reduce_motion: bool, cx: &App) -> Option<Emote> {
        if id == self.workspace.read(cx).me() && self.world.is_waiting() {
            return Some(Emote::Knock(text("office.knock_sound")));
        }
        if let Some(elapsed) = self.world.waving(id) {
            return Some(if reduce_motion {
                Emote::Wave { tilt: 0, size: 1. }
            } else {
                wave(elapsed)
            });
        }
        (self.speaker(cx) == Some(id)).then_some(Emote::Speaking)
    }

    fn nearby_label(&self, cx: &App) -> SharedString {
        let workspace = self.workspace.read(cx);
        let names: Vec<&str> = self
            .world
            .hearing()
            .filter_map(|id| workspace.member(id))
            .map(Member::first_name)
            .collect();
        if names.is_empty() {
            text("office.nobody_nearby")
        } else {
            text_with("office.nearby", "names", &names.join(", "))
        }
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shows_labels = self.space != Space::Narrow;
        let option = |id, label, icon, layout: Layout, cx: &mut Context<Self>| {
            switch_option(
                id,
                text(label),
                icon,
                self.layout == layout,
                shows_labels,
                cx,
                cx.listener(move |this, _, window, cx| this.set_layout(layout, window, cx)),
            )
            .into_any_element()
        };
        let help = match self.layout {
            Layout::Map => "office.help",
            Layout::List => "office.list_help",
        };
        h_flex()
            .flex_none()
            .h(rems(4.75))
            .px_6()
            .gap_3()
            .child(IconTile::new(
                Icon::new(AppIcon::Building2),
                app_tokens(cx).pastel(0),
                2.75,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_heading().truncate().child(text("office.floor")))
                    .child(
                        div()
                            .truncate()
                            .type_meta()
                            .text_color(cx.theme().muted_foreground)
                            .child(text(help)),
                    ),
            )
            .child(
                h_flex()
                    .id("office-layout")
                    .role(Role::TabList)
                    .flex_none()
                    .p(rems(0.1875))
                    .gap(rems(0.1875))
                    .rounded(rems(0.8125))
                    .bg(cx.theme().tab_bar_segmented)
                    .child(option(
                        "office-as-map",
                        "office.as_map",
                        AppIcon::Map,
                        Layout::Map,
                        cx,
                    ))
                    .child(option(
                        "office-as-list",
                        "office.as_list",
                        AppIcon::Rows3,
                        Layout::List,
                        cx,
                    )),
            )
    }

    fn render_map(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let scene = Rc::new(self.build_scene(cx));
        let (bounds, targets) = (self.bounds.clone(), self.targets.clone());
        let office = cx.entity();
        let map = {
            let (before, scene) = (scene.clone(), scene.clone());
            canvas(
                move |view, window, _| {
                    bounds.set(view);
                    let labels = paint::labels(&before, view, window);
                    *targets.borrow_mut() = labels.targets().collect();
                    labels
                },
                move |view, labels, window, cx| {
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                        if phase.capture() && event.button == MouseButton::Left {
                            office.update(cx, |office, cx| office.on_any_press(event, window, cx));
                        }
                    });
                    paint::scene(&scene, &labels, view, window, cx);
                },
            )
            .size_full()
        };
        let size = self.bounds.get().size;
        let has_space = size.width == px(0.)
            || (size.width >= MINIMAP_SPACE.0 && size.height >= MINIMAP_SPACE.1);
        let minimap = (self.is_minimap_shown && has_space).then(|| self.render_minimap(scene, cx));
        div().flex_1().min_h_0().px_3().pb_3().child(
            div()
                .id("office-map")
                .test_support()
                .role(Role::Group)
                .aria_label(text("office.map"))
                .key_context("Office")
                .track_focus(&self.focus)
                .relative()
                .size_full()
                .on_key_down(cx.listener(Self::on_key_down))
                .on_key_up(cx.listener(Self::on_key_up))
                .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
                .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
                .on_mouse_move(cx.listener(Self::on_mouse_move))
                .on_scroll(cx.listener(Self::on_scroll))
                .on_pinch(cx.listener(Self::on_pinch))
                .child(map)
                .children(minimap.map(|minimap| div().absolute().top_4().right_4().child(minimap)))
                .child(
                    h_flex()
                        .absolute()
                        .bottom_4()
                        .left_0()
                        .w_full()
                        .px_4()
                        .justify_center()
                        .child(self.render_controls(cx)),
                ),
        )
    }
}

/// Adapts the page when it gets wider or narrower. The width is known only
/// while drawing, so the change waits for the next frame.
fn watch_width(view: WeakEntity<OfficeView>) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let space = Space::of(bounds.size.width);
            // An error means the office is gone.
            if view
                .read_with(cx, |view, _| view.space != space)
                .unwrap_or(false)
            {
                window.on_next_frame(move |_, cx| {
                    _ = view.update(cx, |view, cx| {
                        view.space = space;
                        cx.notify();
                    });
                });
            }
        },
        |_, (), _, _| {},
    )
    .flex_none()
    .w_full()
    .h_0()
}

/// The rows of the list: every room, then everyone else.
fn stops(workspace: &Entity<Workspace>, world: &World, cx: &mut Context<OfficeView>) -> Vec<Stop> {
    let workspace = workspace.read(cx);
    let rooms = world.floor().rooms.iter().map(|room| Row::Room(room.id));
    let others = workspace.members().iter().map(|member| member.id);
    let people = others.filter(|id| *id != workspace.me()).map(Row::Person);
    let rows: Vec<Row> = rooms.chain(people).collect();
    rows.into_iter()
        .map(|row| Stop {
            row,
            focus: cx.focus_handle().tab_stop(true),
        })
        .collect()
}

/// A hand that comes up quickly and then tilts from side to side.
fn wave(elapsed: f32) -> Emote {
    let size = (0.5 + elapsed * 4.).min(1.);
    // Whole steps let equal poses share one drawing.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a tilt of at most 16 degrees"
    )]
    let tilt = ((elapsed * 11.).sin() * 4.).round() as i8 * 4;
    Emote::Wave { tilt, size }
}

/// The pose after walking `distance`. One full stride is 56 units.
fn step(distance: f32) -> Step {
    let phase = (distance / 56.).fract();
    if distance == 0. {
        Step::Standing
    } else if phase < 0.3 {
        Step::LeftFoot
    } else if (0.5..0.8).contains(&phase) {
        Step::RightFoot
    } else {
        Step::Standing
    }
}

fn direction_for(key: &str) -> Option<Direction> {
    match key {
        "w" | "up" => Some(Direction::Up),
        "s" | "down" => Some(Direction::Down),
        "a" | "left" => Some(Direction::Left),
        "d" | "right" => Some(Direction::Right),
        _ => None,
    }
}

impl Render for OfficeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by(ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by(1. / ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &GoToDesk, window, cx| this.go_to_desk(window, cx)))
            .on_action(cx.listener(|this, _: &WaveNearby, window, cx| {
                this.wave_nearby(window, cx);
            }))
            .on_action(cx.listener(|this, _: &KnockNearby, window, cx| {
                this.knock_nearby(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleMinimap, _, cx| this.toggle_minimap(cx)))
            .on_action(cx.listener(|this, _: &ToggleLayout, window, cx| {
                let next = match this.layout {
                    Layout::Map => Layout::List,
                    Layout::List => Layout::Map,
                };
                this.set_layout(next, window, cx);
            }))
            .child(self.render_header(cx))
            .map(|page| match self.layout {
                Layout::Map => page.child(self.render_map(cx)),
                Layout::List => page.child(self.render_list(cx)),
            })
            .child(watch_width(cx.entity().downgrade()))
    }
}
