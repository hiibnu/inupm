use std::{cell::RefCell, collections::HashSet, rc::Rc, sync::Arc};

use gpui_kit::{
    App, BorderStyle, Bounds, BoxShadow, ContentMask, Corners, CursorStyle, Font, FontWeight,
    Hitbox, HitboxBehavior, Hsla, PathBuilder, Pixels, Point, ShapedLine, SharedString, Size,
    TextAlign, TextRun, Window, black, fill, point, px, quad, size, white,
};
use inupm_domain::{DecorKind, Floor, MemberId, Presence, Rect, RoomId, RoomKind, Vec2};
use inupm_ui::{AppTokens, FIGURE_FEET, FIGURE_HEIGHT, FIGURE_WIDTH, paint_presence, paint_quiet};

use crate::{
    art::{Flooring, Sprite, TILE},
    props::{Prop, Shape, WALL_HEIGHT},
    sprites::Sprites,
    world::{FIGURE, HEARING_RANGE},
};

/// Ground visible around the building.
const FLOOR_MARGIN: f32 = 32.;
/// The same above it, where the back wall stands.
const TOP_MARGIN: f32 = 84.;
const SEAT_DROP: f32 = 8.;
const NAME_ZOOM: f32 = 0.65;
/// How dark the plate behind a name is. Presence has to stand out on it above
/// the lightest floor.
pub const NAME_PLATE: f32 = 0.68;
/// Corner radius of the map inside its card.
const MAP_RADIUS: Pixels = px(16.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub center: Vec2,
    pub zoom: f32,
}

impl Camera {
    /// Keeps the view on the floor, and centres floors smaller than the view.
    #[must_use]
    pub fn within(self, floor: Rect, view: Size<Pixels>) -> Self {
        let clamp = |center: f32, start: f32, end: f32, length: Pixels| {
            let half = f32::from(length) / self.zoom / 2.;
            let (low, high) = (start + half, end - half);
            if low > high {
                f32::midpoint(start, end)
            } else {
                center.clamp(low, high)
            }
        };
        Self {
            center: Vec2::new(
                clamp(
                    self.center.x,
                    floor.x - FLOOR_MARGIN,
                    floor.right() + FLOOR_MARGIN,
                    view.width,
                ),
                clamp(
                    self.center.y,
                    floor.y - TOP_MARGIN,
                    floor.bottom() + FLOOR_MARGIN,
                    view.height,
                ),
            ),
            ..self
        }
    }

    pub fn to_world(self, position: Point<Pixels>, view: Bounds<Pixels>) -> Vec2 {
        let offset = position - view.center();
        Vec2::new(
            self.center.x + f32::from(offset.x) / self.zoom,
            self.center.y + f32::from(offset.y) / self.zoom,
        )
    }
}

/// What someone is doing besides standing there, shown above their head.
#[derive(Clone, Debug, PartialEq)]
pub enum Emote {
    /// The hand tilts and the bubble grows from 0 to 1 as it appears.
    Wave {
        tilt: i8,
        size: f32,
    },
    Speaking,
    Knock(SharedString),
}

pub struct ActorSprite {
    pub member: Option<MemberId>,
    pub position: Vec2,
    pub is_seated: bool,
    pub sprite: Sprite,
    pub name: SharedString,
    pub presence: Presence,
    /// They asked to be left alone.
    pub is_quiet: bool,
    pub emote: Option<Emote>,
}

impl ActorSprite {
    /// Where the drawing is anchored. A chair is lower than standing height.
    fn feet(&self) -> Vec2 {
        let drop = if self.is_seated { SEAT_DROP } else { 0. };
        Vec2::new(self.position.x, self.position.y + drop)
    }

    fn head(&self) -> Rect {
        let Vec2 { x, y } = self.feet();
        Rect::new(x - 16., y - FIGURE_FEET, 32., 32.)
    }
}

pub struct RoomLabel {
    pub name: SharedString,
    pub detail: SharedString,
    /// Offers to knock while the room is shut.
    pub knock: Option<SharedString>,
}

/// Something on the map that answers to a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Person(MemberId),
    Room(RoomId),
    Knock(RoomId),
}

/// Whose desk an empty desk is.
pub struct DeskLabel {
    pub at: Vec2,
    pub name: SharedString,
    pub presence: Presence,
    pub is_quiet: bool,
}

pub struct Colors {
    /// The card around the map.
    pub surface: Hsla,
    pub popover: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
}

/// Everything one frame needs, copied out of the view.
pub struct Scene {
    pub camera: Camera,
    pub floor: Arc<Floor>,
    pub props: Rc<[Prop]>,
    pub sprites: Rc<RefCell<Sprites>>,
    /// Sorted from back to front.
    pub actors: Vec<ActorSprite>,
    pub rooms: Vec<RoomLabel>,
    /// How far each door is open, in the order of the rooms.
    pub doors: Vec<f32>,
    pub desks: Vec<DeskLabel>,
    pub me: MemberId,
    pub my_room: Option<RoomId>,
    pub hearing: HashSet<MemberId>,
    pub tokens: Rc<AppTokens>,
    pub colors: Colors,
    pub font: Font,
}

/// Maps the world to the window. The camera is rounded to whole pixels once,
/// so neighbouring shapes never drift apart while panning.
struct Lens {
    origin: Point<Pixels>,
    zoom: f32,
    visible: Rect,
}

impl Lens {
    fn new(camera: Camera, view: Bounds<Pixels>) -> Self {
        let origin = view.center()
            - point(
                px(camera.center.x * camera.zoom),
                px(camera.center.y * camera.zoom),
            );
        let (w, h) = (
            f32::from(view.size.width) / camera.zoom,
            f32::from(view.size.height) / camera.zoom,
        );
        Self {
            origin: origin.map(|value| px(f32::from(value).round())),
            zoom: camera.zoom,
            visible: Rect::new(camera.center.x - w / 2., camera.center.y - h / 2., w, h)
                .inflate(40.),
        }
    }

    fn point(&self, at: Vec2) -> Point<Pixels> {
        self.origin + point(self.length(at.x), self.length(at.y))
    }

    fn length(&self, value: f32) -> Pixels {
        px(value * self.zoom)
    }

    fn bounds(&self, rect: Rect) -> Bounds<Pixels> {
        Bounds::from_corners(
            self.point(Vec2::new(rect.x, rect.y)),
            self.point(Vec2::new(rect.right(), rect.bottom())),
        )
    }

    /// Rounds to whole pixels, so neighbouring tiles meet without a seam.
    fn snapped(&self, rect: Rect) -> Bounds<Pixels> {
        let bounds = self.bounds(rect);
        Bounds::from_corners(
            bounds.origin.map(|value| value.round()),
            bounds.bottom_right().map(|value| value.round()),
        )
    }

    fn circle(&self, center: Vec2, radius: f32) -> Bounds<Pixels> {
        let radius = self.length(radius);
        Bounds::new(
            self.point(center) - point(radius, radius),
            Size::new(radius * 2., radius * 2.),
        )
    }

    fn sees(&self, rect: Rect) -> bool {
        self.visible.intersects(rect)
    }
}

/// The parts of the map that need a layout before they are painted.
pub struct Labels {
    rooms: Vec<RoomPill>,
    /// What can be clicked, and where. Later ones lie on top.
    targets: Vec<(Target, Hitbox)>,
}

impl Labels {
    pub fn targets(&self) -> impl Iterator<Item = (Target, Bounds<Pixels>)> {
        self.targets
            .iter()
            .map(|(target, hitbox)| (*target, hitbox.bounds))
    }
}

/// Places the labels of rooms and everything that can be clicked.
pub fn labels(scene: &Scene, view: Bounds<Pixels>, window: &mut Window) -> Labels {
    let lens = Lens::new(scene.camera.within(scene.floor.bounds, view.size), view);
    let rooms = room_pills(scene, &lens, window);
    let people = scene.actors.iter().filter_map(|actor| {
        let Vec2 { x, y } = actor.position;
        let bounds = Rect::new(x + FIGURE.x, y + FIGURE.y, FIGURE.w, FIGURE.h);
        let member = actor.member?;
        lens.sees(bounds)
            .then(|| (Target::Person(member), lens.bounds(bounds)))
    });
    let pills = rooms.iter().flat_map(|pill| {
        let knock = pill
            .knock
            .as_ref()
            .map(|(_, bounds)| (Target::Knock(pill.room), *bounds));
        [Some((Target::Room(pill.room), pill.bounds)), knock]
            .into_iter()
            .flatten()
    });
    let targets = people
        .chain(pills)
        .map(|(target, bounds)| {
            let hitbox = window.insert_hitbox(bounds.intersect(&view), HitboxBehavior::Normal);
            (target, hitbox)
        })
        .collect();
    Labels { rooms, targets }
}

pub fn scene(
    scene: &Scene,
    labels: &Labels,
    view: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    for (_, hitbox) in &labels.targets {
        window.set_cursor_style(CursorStyle::PointingHand, hitbox);
    }
    let mut sprites = scene.sprites.borrow_mut();
    sprites.prepare(scene.camera.zoom * window.scale_factor(), window, cx);
    window.with_content_mask(Some(ContentMask { bounds: view }), |window| {
        let lens = Lens::new(scene.camera.within(scene.floor.bounds, view.size), view);
        window.paint_quad(fill(view, scene.tokens.outside));
        building(scene, &lens, window);
        floors(scene, &lens, &mut sprites, window, cx);
        hearing_range(scene, &lens, window);
        standing(scene, &lens, &mut sprites, window, cx);
        night(scene, &lens, view, window);
        for pill in &labels.rooms {
            room_pill(scene, pill, window, cx);
        }
        let rooms = labels.rooms.iter().map(|pill| pill.bounds).collect();
        let taken = name_labels(scene, &lens, rooms, window, cx);
        emotes(scene, &lens, view, taken, &mut sprites, window, cx);
        round_corners(view, scene.colors.surface, window);
    });
}

/// The shadow the building casts and its outer edge.
fn building(scene: &Scene, lens: &Lens, window: &mut Window) {
    let Rect { x, y, w, h } = scene.floor.bounds;
    let outline = lens.bounds(Rect::new(
        x - 8.,
        y - WALL_HEIGHT - 6.,
        w + 16.,
        h + WALL_HEIGHT + 14.,
    ));
    let radius = lens.length(10.);
    window.paint_drop_shadows(
        outline,
        Corners::all(radius),
        &[
            BoxShadow::new(px(0.), lens.length(8.), black().opacity(0.18))
                .blur_radius(lens.length(28.)),
        ],
    );
    window.paint_quad(fill(outline, WALL_CAP.on(&scene.tokens)).corner_radii(radius));
}

fn floors(scene: &Scene, lens: &Lens, sprites: &mut Sprites, window: &mut Window, cx: &mut App) {
    let is_night = scene.tokens.is_night();
    tiles(
        Flooring::Wood,
        is_night,
        scene.floor.bounds,
        lens,
        sprites,
        window,
        cx,
    );
    for room in &scene.floor.rooms {
        let flooring = match room.kind {
            RoomKind::Meeting => Flooring::BlueCarpet,
            RoomKind::Quiet => Flooring::GreenCarpet,
            RoomKind::Pantry => Flooring::Tiles,
        };
        tiles(flooring, is_night, room.bounds, lens, sprites, window, cx);
        window.paint_quad(
            fill(
                lens.bounds(room.door.inflate(4.)),
                DOOR_MAT.on(&scene.tokens),
            )
            .corner_radii(lens.length(5.)),
        );
    }
    for prop in scene.props.iter().filter(|prop| prop.is_flat()) {
        if let Shape::Sprite(sprite) = prop.shape
            && lens.sees(prop.bounds)
        {
            sprites.paint(sprite, lens.bounds(prop.bounds), window, cx);
        }
    }
    let windows = scene
        .floor
        .decor
        .iter()
        .filter(|decor| decor.kind == DecorKind::Window);
    if !is_night {
        for Rect { x, y, w, .. } in windows.map(|decor| decor.bounds) {
            sunlight(lens, x, y, w, window);
        }
    }
    // The back wall darkens the floor in front of it.
    let Rect { x, y, w, .. } = scene.floor.bounds;
    for depth in [6., 12.] {
        window.paint_quad(fill(
            lens.bounds(Rect::new(x, y, w, depth)),
            black().opacity(0.05),
        ));
    }
}

fn tiles(
    flooring: Flooring,
    is_night: bool,
    area: Rect,
    lens: &Lens,
    sprites: &mut Sprites,
    window: &mut Window,
    cx: &mut App,
) {
    if !lens.sees(area) {
        return;
    }
    let sprite = Sprite::Floor { flooring, is_night };
    let mask = ContentMask {
        bounds: lens.bounds(area),
    };
    window.with_content_mask(Some(mask), |window| {
        let mut y = area.y;
        while y < area.bottom() {
            let mut x = area.x;
            while x < area.right() {
                let tile = Rect::new(x, y, TILE, TILE);
                if lens.sees(tile) {
                    sprites.paint(sprite, lens.snapped(tile), window, cx);
                }
                x += TILE;
            }
            y += TILE;
        }
    });
}

fn sunlight(lens: &Lens, x: f32, y: f32, w: f32, window: &mut Window) {
    if !lens.sees(Rect::new(x, y, w + 60., 120.)) {
        return;
    }
    let mut beam = PathBuilder::fill();
    beam.move_to(lens.point(Vec2::new(x + 6., y + 4.)));
    beam.line_to(lens.point(Vec2::new(x + w - 6., y + 4.)));
    beam.line_to(lens.point(Vec2::new(x + w + 42., y + 112.)));
    beam.line_to(lens.point(Vec2::new(x + 42., y + 112.)));
    beam.close();
    if let Ok(beam) = beam.build() {
        window.paint_path(beam, white().opacity(0.2));
    }
}

fn hearing_range(scene: &Scene, lens: &Lens, window: &mut Window) {
    if scene.hearing.is_empty() {
        return;
    }
    let accent = scene.colors.accent;
    let room = scene
        .my_room
        .and_then(|id| scene.floor.rooms.iter().find(|room| room.id == id));
    let (bounds, radius) = if let Some(room) = room {
        (lens.bounds(room.bounds.inflate(-3.)), px(0.))
    } else {
        let Some(me) = scene
            .actors
            .iter()
            .find(|actor| actor.member == Some(scene.me))
        else {
            return;
        };
        (
            lens.circle(me.position, HEARING_RANGE),
            lens.length(HEARING_RANGE),
        )
    };
    window.paint_quad(quad(
        bounds,
        radius,
        accent.opacity(0.07),
        px(1.5),
        accent.opacity(0.35),
        BorderStyle::Solid,
    ));
}

/// Walls, furniture, and people, from back to front.
fn standing(scene: &Scene, lens: &Lens, sprites: &mut Sprites, window: &mut Window, cx: &mut App) {
    let is_night = scene.tokens.is_night();
    let mut actors = scene.actors.iter().peekable();
    for prop in scene.props.iter().filter(|prop| !prop.is_flat()) {
        while let Some(actor) = actors.next_if(|actor| actor.position.y < prop.base) {
            figure(scene, actor, lens, sprites, window, cx);
        }
        if !lens.sees(prop.bounds) {
            continue;
        }
        match prop.shape {
            Shape::Sprite(sprite) => {
                let sprite = if is_night { sprite.at_night() } else { sprite };
                sprites.paint(sprite, lens.bounds(prop.bounds), window, cx);
            }
            Shape::Wall => solid_wall(prop.bounds, &scene.tokens, lens, window),
            Shape::WallEnd => wall_end(prop.bounds, &scene.tokens, lens, window),
            Shape::Glass => glass_wall(prop.bounds, &scene.tokens, lens, window),
            Shape::Door(ix) => door(prop.bounds, scene.doors[ix], &scene.tokens, lens, window),
        }
    }
    for actor in actors {
        figure(scene, actor, lens, sprites, window, cx);
    }
}

/// A colour of the building by day and by night. Like the colours inside the
/// drawings, it belongs to the picture and not to the interface.
#[derive(Clone, Copy)]
pub struct Paint {
    day: u32,
    night: u32,
}

impl Paint {
    pub const fn new(day: u32, night: u32) -> Self {
        Self { day, night }
    }

    pub fn on(self, tokens: &AppTokens) -> Hsla {
        let hex = if tokens.is_night() {
            self.night
        } else {
            self.day
        };
        gpui_kit::rgb(hex).into()
    }
}

const WALL_FACE: Paint = Paint::new(0x00FA_F4EB, 0x0056_586E);
pub const WALL_CAP: Paint = Paint::new(0x00C6_B8A6, 0x0074_778F);
const WALL_SKIRT: Paint = Paint::new(0x00DD_D0BF, 0x0045_475A);
const DOOR_MAT: Paint = Paint::new(0x00C9_A982, 0x0067_524A);
const GLASS_FRAME: Paint = Paint::new(0x0076_869E, 0x0086_93B4);
const DOOR_LEAF: Paint = Paint::new(0x00C9_8F55, 0x0088_6147);
const DOOR_PANEL: Paint = Paint::new(0x00B7_7C43, 0x0074_503A);
const DOOR_HANDLE: Paint = Paint::new(0x00F6_E3B8, 0x00E0_C88F);

/// A wall running away from the viewer: its top, then its end face.
fn wall_end(wall: Rect, tokens: &AppTokens, lens: &Lens, window: &mut Window) {
    let top = Rect {
        h: wall.h - WALL_HEIGHT,
        ..wall
    };
    let end = Rect::new(wall.x, top.bottom(), wall.w, WALL_HEIGHT);
    window.paint_quad(fill(lens.bounds(top), WALL_CAP.on(tokens)));
    window.paint_quad(fill(lens.bounds(end), WALL_FACE.on(tokens)));
}

fn solid_wall(wall: Rect, tokens: &AppTokens, lens: &Lens, window: &mut Window) {
    let Rect { x, y, w, h } = wall;
    window.paint_quad(fill(lens.bounds(wall), WALL_FACE.on(tokens)));
    window.paint_quad(fill(
        lens.bounds(Rect::new(x, y, w, 6.)),
        WALL_CAP.on(tokens),
    ));
    window.paint_quad(fill(
        lens.bounds(Rect::new(x, y + h - 6., w, 6.)),
        WALL_SKIRT.on(tokens),
    ));
}

fn glass_wall(wall: Rect, tokens: &AppTokens, lens: &Lens, window: &mut Window) {
    let Rect { x, y, w, h } = wall;
    let frame = GLASS_FRAME.on(tokens);
    let pane = if tokens.is_night() { 0.1 } else { 0.3 };
    window.paint_quad(fill(lens.bounds(wall), white().opacity(pane)));
    for bar in [Rect::new(x, y, w, 3.), Rect::new(x, y + h - 4., w, 4.)] {
        window.paint_quad(fill(lens.bounds(bar), frame));
    }
    let mut post = x;
    while post <= x + w {
        let left = post.min(x + w - 3.);
        window.paint_quad(fill(
            lens.bounds(Rect::new(left, y, 3., h)),
            frame.opacity(0.8),
        ));
        post += 72.;
    }
}

/// A wooden leaf that slides out of the wall on its left.
fn door(leaf: Rect, open: f32, tokens: &AppTokens, lens: &Lens, window: &mut Window) {
    let Rect { x, y, w, h } = leaf;
    let shown = w * (1. - open);
    if shown < 0.5 {
        return;
    }
    let mask = ContentMask {
        bounds: lens.bounds(leaf),
    };
    window.with_content_mask(Some(mask), |window| {
        let left = x + shown - w;
        let mut part = |rect: Rect, color: Paint, radius: f32| {
            window.paint_quad(
                fill(lens.bounds(rect), color.on(tokens)).corner_radii(lens.length(radius)),
            );
        };
        part(Rect::new(left, y, w, h), DOOR_LEAF, 2.);
        part(
            Rect::new(left + 6., y + 6., w - 30., h - 14.),
            DOOR_PANEL,
            3.,
        );
        part(
            Rect::new(left + w - 14., y + h / 2. - 6., 4., 12.),
            DOOR_HANDLE,
            2.,
        );
    });
}

fn figure(
    scene: &Scene,
    actor: &ActorSprite,
    lens: &Lens,
    sprites: &mut Sprites,
    window: &mut Window,
    cx: &mut App,
) {
    let Vec2 { x, y } = actor.feet();
    let bounds = Rect::new(
        x - FIGURE_WIDTH / 2.,
        y - FIGURE_FEET,
        FIGURE_WIDTH,
        FIGURE_HEIGHT,
    );
    if !lens.sees(bounds) {
        return;
    }
    if actor.member == Some(scene.me) && !actor.is_seated {
        window.paint_quad(quad(
            lens.bounds(Rect::new(x - 18., y - 7., 36., 14.)),
            lens.length(7.),
            scene.colors.accent.opacity(0.25),
            px(2.),
            scene.colors.accent,
            BorderStyle::Solid,
        ));
    }
    sprites.paint(actor.sprite, lens.bounds(bounds), window, cx);
}

/// Darkens the map in the dark theme and leaves the floor lamps glowing.
fn night(scene: &Scene, lens: &Lens, view: Bounds<Pixels>, window: &mut Window) {
    let night = scene.tokens.night;
    if !scene.tokens.is_night() {
        return;
    }
    window.paint_quad(fill(view, night));
    let glow = scene.tokens.pastel(5).ink;
    for lamp in &scene.floor.decor {
        if lamp.kind != DecorKind::Lamp || !lens.sees(lamp.bounds.inflate(120.)) {
            continue;
        }
        let center = Vec2::new(lamp.bounds.center().x, lamp.bounds.y - 62.);
        for (radius, strength) in [(14., 0.5), (56., 0.22)] {
            window.paint_drop_shadows(
                lens.circle(center, radius),
                Corners::all(lens.length(radius)),
                &[BoxShadow::new(px(0.), px(0.), glow.opacity(strength))
                    .blur_radius(lens.length(radius * 0.7))],
            );
        }
    }
}

/// The label in the corner of a room.
struct RoomPill {
    room: RoomId,
    bounds: Bounds<Pixels>,
    name: ShapedLine,
    /// Left out when the room is too small on screen.
    detail: Option<ShapedLine>,
    knock: Option<(ShapedLine, Bounds<Pixels>)>,
}

fn room_pills(scene: &Scene, lens: &Lens, window: &Window) -> Vec<RoomPill> {
    const HEIGHT: Pixels = px(30.);
    let colors = &scene.colors;
    let rooms = scene.floor.rooms.iter().zip(&scene.rooms);
    rooms
        .filter(|(room, _)| lens.sees(room.bounds))
        .map(|(room, label)| {
            let line = |text, size, weight, color| shape(scene, text, size, weight, color, window);
            let name = line(&label.name, 13., FontWeight::SEMIBOLD, colors.text);
            let detail = line(&label.detail, 12., FontWeight::NORMAL, colors.muted);
            let knock = label
                .knock
                .as_ref()
                .map(|text| line(text, 12., FontWeight::SEMIBOLD, colors.accent));
            let corner = lens.point(Vec2::new(room.bounds.x, room.bounds.bottom()));
            let origin = corner + point(px(12.), px(-40.));
            let button = |line: &ShapedLine| size(line.width() + px(20.), HEIGHT - px(6.));
            let full = name.width()
                + detail.width()
                + px(32.)
                + knock.as_ref().map_or(px(0.), |line| button(line).width);
            let detail = (full <= lens.length(room.bounds.w) - px(16.)).then_some(detail);
            let words = name.width()
                + px(24.)
                + detail.as_ref().map_or(px(0.), |line| line.width() + px(8.));
            let knock = knock.map(|line| {
                let button = button(&line);
                let at = origin + point(words - px(2.), px(3.));
                (line, Bounds::new(at, button))
            });
            let width = knock
                .as_ref()
                .map_or(words, |(_, button)| words + button.size.width + px(1.));
            RoomPill {
                room: room.id,
                bounds: Bounds::new(origin, size(width, HEIGHT)),
                name,
                detail,
                knock,
            }
        })
        .collect()
}

fn room_pill(scene: &Scene, pill: &RoomPill, window: &mut Window, cx: &mut App) {
    let colors = &scene.colors;
    let radius = pill.bounds.size.height / 2.;
    window.paint_drop_shadows(
        pill.bounds,
        Corners::all(radius),
        &[BoxShadow::new(px(0.), px(2.), black().opacity(0.16)).blur_radius(px(8.))],
    );
    window.paint_quad(fill(pill.bounds, colors.popover).corner_radii(radius));
    let middle = pill.bounds.origin + point(px(12.), radius);
    paint_line(&pill.name, middle, window, cx);
    if let Some(detail) = &pill.detail {
        let after = middle + point(pill.name.width() + px(8.), px(0.));
        paint_line(detail, after, window, cx);
    }
    if let Some((line, button)) = &pill.knock {
        window.paint_quad(
            fill(*button, colors.accent.opacity(0.12)).corner_radii(button.size.height / 2.),
        );
        let start = point(button.left() + px(10.), button.center().y);
        paint_line(line, start, window, cx);
    }
}

/// A name to paint, anchored above a head or an empty chair.
struct NamePill<'a> {
    name: &'a SharedString,
    presence: Presence,
    is_quiet: bool,
    at: Vec2,
    plate: Hsla,
}

/// Paints the names clear of what is already `placed`, and adds them to it.
fn name_labels(
    scene: &Scene,
    lens: &Lens,
    mut placed: Vec<Bounds<Pixels>>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<Bounds<Pixels>> {
    if scene.camera.zoom < NAME_ZOOM {
        return placed;
    }
    // Whoever comes first keeps their place: the current member, then people
    // from front to back, then the owners of empty desks.
    let (me, others): (Vec<_>, Vec<_>) = scene
        .actors
        .iter()
        .rev()
        .filter(|actor| actor.member.is_some())
        .partition(|actor| actor.member == Some(scene.me));
    let people = me.into_iter().chain(others).map(|actor| {
        let feet = actor.feet();
        NamePill {
            name: &actor.name,
            presence: actor.presence,
            is_quiet: actor.is_quiet,
            at: Vec2::new(feet.x, feet.y - FIGURE_FEET),
            plate: if actor.member == Some(scene.me) {
                scene.tokens.you
            } else {
                black().opacity(NAME_PLATE)
            },
        }
    });
    let desks = scene.desks.iter().map(|desk| NamePill {
        name: &desk.name,
        presence: desk.presence,
        is_quiet: desk.is_quiet,
        at: desk.at,
        plate: black().opacity(NAME_PLATE),
    });

    for pill in people.chain(desks) {
        if !lens.visible.contains(pill.at) {
            continue;
        }
        let line = shape(scene, pill.name, 12., FontWeight::MEDIUM, white(), window);
        let size = size(line.width() + px(28.), px(20.));
        let origin = lens.point(pill.at) - point(size.width / 2., px(22.));
        let bounds = free_spot(Bounds::new(origin, size), &placed);
        name_pill(scene, &pill, &line, bounds, window, cx);
        placed.push(bounds);
    }
    placed
}

/// Bubbles above the heads of people who wave, speak, or knock.
fn emotes(
    scene: &Scene,
    lens: &Lens,
    view: Bounds<Pixels>,
    mut taken: Vec<Bounds<Pixels>>,
    sprites: &mut Sprites,
    window: &mut Window,
    cx: &mut App,
) {
    const HEIGHT: Pixels = px(34.);
    for actor in &scene.actors {
        let Some(emote) = &actor.emote else { continue };
        let feet = actor.feet();
        let head = Vec2::new(feet.x, feet.y - FIGURE_FEET);
        if !lens.visible.contains(head) {
            continue;
        }
        let words = match emote {
            Emote::Knock(words) => Some(shape(
                scene,
                words,
                13.,
                FontWeight::SEMIBOLD,
                scene.colors.text,
                window,
            )),
            _ => None,
        };
        let width = words
            .as_ref()
            .map_or(px(38.), |line| line.width() + px(24.));
        let others: Vec<_> = scene
            .actors
            .iter()
            .filter(|other| !std::ptr::eq(*other, actor))
            .map(|other| lens.bounds(other.head()))
            .collect();
        let (full, is_above) = bubble_spot(
            lens.point(head),
            size(width, HEIGHT),
            lens.length(FIGURE_WIDTH),
            &taken,
            &others,
            view,
        );
        taken.push(full);

        let grown = if let Emote::Wave { size, .. } = emote {
            *size
        } else {
            1.
        };
        let bubble = Bounds::centered_at(full.center(), full.size.map(|length| length * grown));
        window.paint_drop_shadows(
            bubble,
            Corners::all(px(12.)),
            &[BoxShadow::new(px(0.), px(2.), black().opacity(0.2)).blur_radius(px(8.))],
        );
        if is_above {
            bubble_tail(bubble, scene.colors.popover, window);
        }
        window.paint_quad(fill(bubble, scene.colors.popover).corner_radii(px(12.)));

        match emote {
            Emote::Wave { tilt, size } => {
                let side = px(28. * size);
                let hand = Bounds::centered_at(bubble.center(), Size::new(side, side));
                sprites.paint(Sprite::Hand(*tilt), hand, window, cx);
            }
            Emote::Speaking => {
                for (offset, height) in [(-9., 8.), (-3., 16.), (3., 11.), (9., 6.)] {
                    let center = bubble.center() + point(px(offset), px(0.));
                    let bar = Bounds::centered_at(center, Size::new(px(3.), px(height)));
                    window.paint_quad(fill(bar, scene.colors.text).corner_radii(px(1.5)));
                }
            }
            Emote::Knock(_) => {}
        }
        if let Some(line) = words {
            let middle = point(bubble.left() + px(12.), bubble.center().y);
            paint_line(&line, middle, window, cx);
        }
    }
}

fn bubble_tail(bubble: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let tail = point(bubble.center().x, bubble.bottom());
    let mut path = PathBuilder::fill();
    path.move_to(tail - point(px(5.), px(1.)));
    path.line_to(tail + point(px(5.), px(-1.)));
    path.line_to(tail + point(px(0.), px(5.)));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Where a bubble goes, and whether that is above the head. Under the top edge
/// of the map it goes beside the head instead, on a side where it
/// covers no name and no `others`.
fn bubble_spot(
    head: Point<Pixels>,
    size: Size<Pixels>,
    figure_width: Pixels,
    taken: &[Bounds<Pixels>],
    others: &[Bounds<Pixels>],
    view: Bounds<Pixels>,
) -> (Bounds<Pixels>, bool) {
    const EDGE: Pixels = px(4.);
    let above = head - point(size.width / 2., size.height + px(30.));
    let above = free_spot(Bounds::new(above, size), taken);
    if above.top() >= view.top() + EDGE {
        return (above, true);
    }
    let top = head.y.max(view.top() + EDGE);
    let aside = figure_width / 2. + EDGE;
    let right = Bounds::new(point(head.x + aside, top), size);
    let left = Bounds::new(point(head.x - aside - size.width, top), size);
    let is_free = |spot: &Bounds<Pixels>| {
        spot.left() >= view.left()
            && spot.right() <= view.right()
            && !taken
                .iter()
                .chain(others)
                .any(|other| other.intersects(spot))
    };
    let beside = [right, left].into_iter().find(is_free).unwrap_or(right);
    (beside, false)
}

/// Moves a pill up, a row at a time, until it covers no other.
fn free_spot(mut pill: Bounds<Pixels>, placed: &[Bounds<Pixels>]) -> Bounds<Pixels> {
    const ROWS: usize = 3;
    for _ in 0..ROWS {
        if !placed.iter().any(|other| other.intersects(&pill)) {
            break;
        }
        pill.origin.y -= pill.size.height + px(2.);
    }
    pill
}

fn name_pill(
    scene: &Scene,
    pill: &NamePill,
    line: &ShapedLine,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let origin = bounds.origin;
    window.paint_quad(fill(bounds, pill.plate).corner_radii(px(10.)));
    let dot = Bounds::new(origin + point(px(6.), px(5.5)), size(px(9.), px(9.)));
    if pill.is_quiet {
        paint_quiet(dot, white(), window);
    } else {
        paint_presence(
            pill.presence,
            dot,
            scene.tokens.presence_on_dark(pill.presence),
            window,
        );
    }
    paint_line(line, origin + point(px(19.), px(10.)), window, cx);
}

/// Covers the corners of the map with the card behind it, because images
/// cannot be clipped to a rounded shape.
fn round_corners(view: Bounds<Pixels>, surface: Hsla, window: &mut Window) {
    let radius = MAP_RADIUS;
    let corners = [
        (view.origin, 1., 1.),
        (view.top_right(), -1., 1.),
        (view.bottom_left(), 1., -1.),
        (view.bottom_right(), -1., -1.),
    ];
    for (corner, x, y) in corners {
        let mut path = PathBuilder::fill();
        path.move_to(corner);
        path.line_to(corner + point(radius * x, px(0.)));
        path.curve_to(
            corner + point(px(0.), radius * y),
            corner + point(radius * x * 0.18, radius * y * 0.18),
        );
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, surface);
        }
    }
}

fn shape(
    scene: &Scene,
    text: &SharedString,
    font_size: f32,
    weight: FontWeight,
    color: Hsla,
    window: &Window,
) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: Font {
            weight,
            ..scene.font.clone()
        },
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.clone(), px(font_size), &[run], None)
}

/// Paints a line whose left end is vertically centred on `middle`.
fn paint_line(line: &ShapedLine, middle: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let height = px(16.);
    let origin = middle - point(px(0.), height / 2.);
    if let Err(error) = line.paint(origin, height, TextAlign::Left, None, window, cx) {
        eprintln!("office label could not be painted: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speaking() -> Size<Pixels> {
        size(px(38.), px(34.))
    }

    fn view() -> Bounds<Pixels> {
        Bounds::new(point(px(100.), px(100.)), size(px(600.), px(400.)))
    }

    #[test]
    fn a_bubble_goes_above_the_head_and_beside_it_at_the_top_edge() {
        let low = point(px(300.), px(300.));
        let (bubble, is_above) = bubble_spot(low, speaking(), px(48.), &[], &[], view());
        assert!(is_above && bubble.bottom() < low.y);

        for y in [90., 105., 150.] {
            let head = point(px(300.), px(y));
            let name = Bounds::new(head - point(px(35.), px(22.)), size(px(70.), px(20.)));
            let (bubble, is_above) = bubble_spot(head, speaking(), px(48.), &[name], &[], view());
            assert!(!is_above);
            assert!(bubble.top() >= view().top() && !bubble.intersects(&name));
        }
    }

    #[test]
    fn a_name_moves_clear_of_the_label_of_a_room() {
        let label = Bounds::new(point(px(200.), px(300.)), size(px(240.), px(30.)));
        for y in [281., 295., 310., 329.] {
            let name = Bounds::new(point(px(400.), px(y)), size(px(60.), px(20.)));
            assert!(!free_spot(name, &[label]).intersects(&label));
        }
    }

    #[test]
    fn a_bubble_beside_the_head_avoids_the_edge_of_the_map_and_other_people() {
        let head = point(px(300.), px(110.));
        let neighbour = Bounds::new(head + point(px(55.), px(0.)), size(px(32.), px(32.)));
        let (bubble, _) = bubble_spot(head, speaking(), px(48.), &[], &[neighbour], view());
        assert!(bubble.right() < head.x);

        let head = point(px(680.), px(110.));
        let (bubble, _) = bubble_spot(head, speaking(), px(48.), &[], &[], view());

        assert!(bubble.right() < head.x);
    }
}
