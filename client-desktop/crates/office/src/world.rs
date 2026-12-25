mod seated;

use std::{collections::HashSet, sync::Arc};

use inupm_domain::{Floor, Member, MemberId, Presence, Rect, Room, RoomId, RoomKind, Vec2};

use crate::path::Grid;

/// Free space a figure needs around its feet.
const CLEARANCE: f32 = 12.;
pub const WALL: f32 = 6.;
/// The part of a figure that answers to a click, around its feet.
pub const FIGURE: Rect = Rect::new(-18., -58., 36., 64.);
pub const HEARING_RANGE: f32 = 180.;
/// Nobody stops closer than this to someone else on purpose.
const PERSONAL_SPACE: f32 = 36.;
const WALK_SPEED: f32 = 210.;
/// Longest step simulated at once, so a stalled frame never jumps a wall.
const MAX_STEP: f32 = 0.05;
const WAVE_SECONDS: f32 = 2.4;
/// Until then a hand that is up just goes on when asked to wave again. A held
/// key asks many times a second.
const WAVE_AGAIN: f32 = WAVE_SECONDS / 2.;
/// Time before the first person waves back, and between one and the next.
const REACTION: f32 = 0.7;
const REACTION_GAP: f32 = 0.25;
/// How long people inside take to answer the door.
const KNOCK_SECONDS: f32 = 1.6;
/// Doors open or close completely in a fifth of a second.
const DOOR_SPEED: f32 = 5.;
/// Where people stand in front of a door.
const DOORSTEP: f32 = 38.;
const AT_DOOR: f32 = 140.;
/// A door that was opened for someone closes once they are this far away.
const LEFT_DOOR: f32 = 170.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActorId {
    Member(MemberId),
    /// An anonymous figure used only to load-test the map.
    Extra(u64),
}

#[derive(Clone, Debug)]
pub struct Actor {
    pub id: ActorId,
    pub position: Vec2,
    /// The way the figure looks: where it last walked.
    pub facing: Direction,
    /// Distance covered since the figure set off. Zero while it stands.
    pub walked: f32,
    route: Vec<Vec2>,
    /// Where a wandering extra goes next. Empty for everyone else.
    patrol: Vec<Vec2>,
}

impl Actor {
    fn new(id: ActorId, position: Vec2, patrol: Vec<Vec2>) -> Self {
        Self {
            id,
            position,
            facing: Direction::Down,
            walked: 0.,
            route: Vec::new(),
            patrol,
        }
    }

    /// Updates the walk after the figure moved here from `start`.
    fn record_step(&mut self, start: Vec2) {
        let (dx, dy) = (self.position.x - start.x, self.position.y - start.y);
        let distance = Vec2::new(dx, dy).length();
        if distance < 0.01 {
            self.walked = 0.;
            return;
        }
        self.walked += distance;
        // On a diagonal both axes are equal up to rounding, so the figure only
        // turns once the other axis clearly wins.
        let bias = match self.facing {
            Direction::Left | Direction::Right => 1.2,
            Direction::Up | Direction::Down => 1. / 1.2,
        };
        self.facing = facing(Vec2::default(), Vec2::new(dx * bias, dy));
    }
}

#[derive(Clone, Copy, Debug)]
struct Wave {
    who: MemberId,
    from: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Knock {
    /// On the way to the door.
    Walking(RoomId),
    /// Waiting for an answer until this time.
    Waiting(RoomId, f32),
}

/// How the current member can get into a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Inside,
    Open,
    /// In use, so it takes a knock.
    Shut,
    Knocking,
}

/// Movement, collision, and small encounters on one floor.
pub struct World {
    floor: Arc<Floor>,
    walls: Vec<Rect>,
    furniture: Vec<Rect>,
    grid: Grid,
    actors: Vec<Actor>,
    me: usize,
    held: HashSet<Direction>,
    /// Seconds simulated so far.
    clock: f32,
    waves: Vec<Wave>,
    knock: Option<Knock>,
    /// The room whose people last answered the current member's knock.
    admitted: Option<RoomId>,
    /// The room of the call that the current member is in.
    own_room: Option<RoomId>,
    /// How far each door is open, from 0 to 1, in the order of the rooms.
    doors: Vec<f32>,
}

impl World {
    /// Seats every member who is here: in the room of the call they are in, and
    /// at their own desk otherwise.
    ///
    /// Returns nothing if `me` has no desk on this floor.
    pub fn new(
        floor: Arc<Floor>,
        members: &[Member],
        me: MemberId,
        seated: &[(MemberId, RoomId)],
    ) -> Option<Self> {
        let walls = walls(&floor);
        let furniture: Vec<Rect> = floor
            .desks
            .iter()
            .map(|desk| desk.bounds)
            .chain(floor.rooms.iter().filter_map(|room| room.table))
            .chain(
                floor
                    .decor
                    .iter()
                    .filter(|decor| decor.kind.is_solid())
                    .map(|decor| decor.bounds),
            )
            .collect();
        let grid = Grid::new(floor.bounds, |point| {
            is_blocked(floor.bounds, &walls, &furniture, point, CLEARANCE)
        });
        let actors: Vec<Actor> = members
            .iter()
            .filter(|member| member.id == me || member.presence != Presence::Offline)
            .filter_map(|member| {
                let mut desks = floor.desks.iter();
                let desk = desks.find(|desk| desk.owner == Some(member.id))?;
                Some(Actor::new(
                    ActorId::Member(member.id),
                    desk.seat,
                    Vec::new(),
                ))
            })
            .collect();
        let me = actors
            .iter()
            .position(|actor| actor.id == ActorId::Member(me))?;
        let mut world = Self {
            floor,
            walls,
            furniture,
            grid,
            actors,
            me,
            held: HashSet::new(),
            clock: 0.,
            waves: Vec::new(),
            knock: None,
            admitted: None,
            own_room: None,
            doors: Vec::new(),
        };
        for (member, room) in seated {
            world.place(*member, Some(*room));
        }
        world.doors = world.door_targets();
        Some(world)
    }

    /// Fills the floor with figures for load testing. The first `moving` of
    /// them walk back and forth for ever.
    pub fn add_extras(&mut self, count: usize, moving: usize) {
        let spots: Vec<Vec2> = self.floor.desks.iter().map(|desk| desk.seat).collect();
        for ix in 0..count {
            let position = spots[ix * 7 % spots.len()];
            let patrol = if ix < moving {
                vec![position, spots[(ix * 11 + 5) % spots.len()]]
            } else {
                Vec::new()
            };
            self.actors
                .push(Actor::new(ActorId::Extra(ix as u64), position, patrol));
        }
    }

    /// Whether someone standing here would be in a chair.
    pub fn is_seat(&self, at: Vec2) -> bool {
        self.seats().any(|seat| seat.distance(at) < 4.)
    }

    fn seats(&self) -> impl Iterator<Item = Vec2> {
        let tables = self.floor.rooms.iter().filter_map(|room| room.table);
        self.floor
            .desks
            .iter()
            .map(|desk| desk.seat)
            .chain(tables.flat_map(table_seats))
    }

    /// Whether someone other than the current member is this close.
    fn is_taken(&self, at: Vec2, distance: f32) -> bool {
        let others = self.actors.iter().filter(|actor| actor.id != self.me().id);
        others
            .into_iter()
            .any(|actor| actor.position.distance(at) < distance)
    }

    pub fn floor(&self) -> &Arc<Floor> {
        &self.floor
    }

    pub fn walls(&self) -> &[Rect] {
        &self.walls
    }

    pub fn actors(&self) -> &[Actor] {
        &self.actors
    }

    pub fn me(&self) -> &Actor {
        &self.actors[self.me]
    }

    pub fn hold(&mut self, direction: Direction) {
        self.held.insert(direction);
        self.actors[self.me].route.clear();
        self.knock = None;
    }

    pub fn release(&mut self, direction: Direction) {
        self.held.remove(&direction);
    }

    /// Forgets every held key. Needed whenever a key-up could be missed.
    pub fn release_all(&mut self) {
        self.held.clear();
    }

    /// Walks to a chair if the target is on a free one, next to a person if
    /// it is on somebody, and otherwise as close to the target as possible.
    /// Stops in front of a shut room and returns it.
    pub fn walk_to(&mut self, target: Vec2) -> Option<RoomId> {
        self.knock = None;
        let shut = self.floor.rooms.iter().find(|room| {
            self.is_shut(room) && closed_areas(room).iter().any(|area| area.contains(target))
        });
        if let Some((id, step)) = shut.map(|room| (room.id, doorstep(room))) {
            self.set_route(step, None);
            return Some(id);
        }
        let seat = self.seats().find(|&seat| {
            let chair = Rect::new(seat.x - 22., seat.y - 50., 44., 60.);
            chair.contains(target) && !self.is_taken(seat, PERSONAL_SPACE)
        });
        let goal = seat.unwrap_or_else(|| self.beside_people(target));
        self.set_route(goal, seat);
        None
    }

    /// Sets off, whichever keys are still held.
    fn set_route(&mut self, goal: Vec2, seat: Option<Vec2>) {
        self.release_all();
        let closed = self.closed_off();
        // Squeezing past a corner is fine. Narrow gaps have no other way out.
        let is_clear = |point| {
            !is_blocked(
                self.floor.bounds,
                &self.walls,
                &self.furniture,
                point,
                CLEARANCE / 2.,
            ) && !closed.iter().any(|area| area.contains(point))
        };
        let route = self.grid.route(self.me().position, goal, &closed, is_clear);
        // Routes end in the middle of a grid cell, which is rarely exactly
        // where the chair is.
        self.actors[self.me].route =
            route.map_or_default(|route| route.into_iter().chain(seat).collect());
    }

    /// Walks up to someone, or to the door of the shut room they are in, which
    /// it returns.
    pub fn walk_to_member(&mut self, member: MemberId) -> Option<RoomId> {
        let position = self.actor(member)?.position;
        self.walk_to(position)
    }

    /// Walks to a free chair in a room, or stands there if there is none. Does
    /// nothing to get into a shut room.
    pub fn enter(&mut self, room: RoomId) {
        let is_open = self.room(room).is_some_and(|room| !self.is_shut(room));
        if let Some(spot) = self.spot_in(room, self.me().id).filter(|_| is_open) {
            self.walk_to(spot);
        }
    }

    /// Walks to the door of a shut room and knocks.
    pub fn knock(&mut self, room: RoomId) {
        let Some(step) = self
            .room(room)
            .filter(|room| self.is_shut(room))
            .map(doorstep)
        else {
            return;
        };
        if !matches!(self.knock, Some(Knock::Walking(id) | Knock::Waiting(id, _)) if id == room) {
            self.set_route(step, None);
            self.knock = Some(Knock::Walking(room));
        }
    }

    /// The room whose door the current member is at or on the way to.
    pub fn knocking(&self) -> Option<RoomId> {
        self.knock.map(|knock| match knock {
            Knock::Walking(room) | Knock::Waiting(room, _) => room,
        })
    }

    /// Whether the current member has knocked and waits for an answer.
    pub fn is_waiting(&self) -> bool {
        matches!(self.knock, Some(Knock::Waiting(..)))
    }

    pub fn admitted(&self) -> Option<RoomId> {
        self.admitted
    }

    pub fn entry(&self, room: &Room) -> Entry {
        if room.bounds.contains(self.me().position) {
            Entry::Inside
        } else if self.knocking() == Some(room.id) {
            Entry::Knocking
        } else if self.is_shut(room) {
            Entry::Shut
        } else {
            Entry::Open
        }
    }

    /// The nearest shut door within reach.
    pub fn shut_door_nearby(&self) -> Option<&Room> {
        let me = self.me().position;
        let distance = |room: &Room| room.door.center().distance(me);
        self.floor
            .rooms
            .iter()
            .filter(|room| distance(room) <= AT_DOOR && self.is_shut(room))
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    /// Meeting rooms shut their door while people meet in them. It opens for
    /// whoever was let in, and never closes on someone who is in the way.
    fn is_shut(&self, room: &Room) -> bool {
        let me = self.me().position;
        room.kind == RoomKind::Meeting
            && self.admitted != Some(room.id)
            && self.own_room != Some(room.id)
            && !room.bounds.contains(me)
            && !room.door.inflate(CLEARANCE).contains(me)
            && self
                .actors
                .iter()
                .any(|actor| room.bounds.contains(actor.position))
    }

    /// Where the current member cannot go without an answered knock.
    fn closed_off(&self) -> Vec<Rect> {
        let shut = self.floor.rooms.iter().filter(|room| self.is_shut(room));
        shut.flat_map(closed_areas).collect()
    }

    fn door_targets(&self) -> Vec<f32> {
        let rooms = self.floor.rooms.iter();
        rooms
            .map(|room| if self.is_shut(room) { 0. } else { 1. })
            .collect()
    }

    /// How far each door is open, from 0 to 1, in the order of the rooms.
    pub fn doors(&self) -> &[f32] {
        &self.doors
    }

    /// Raises the current member's hand, unless it only just went up.
    pub fn wave(&mut self) {
        let ActorId::Member(me) = self.me().id else {
            return;
        };
        if self.waving(me).is_some_and(|elapsed| elapsed < WAVE_AGAIN) {
            return;
        }
        self.waves.retain(|wave| wave.who != me);
        self.waves.push(Wave {
            who: me,
            from: self.clock,
        });
    }

    /// Has people wave back shortly, one after the other. Whoever is already
    /// waving just goes on.
    pub fn wave_back(&mut self, people: impl IntoIterator<Item = MemberId>) {
        let mut from = self.clock + REACTION;
        for who in people {
            if !self.waves.iter().any(|wave| wave.who == who) {
                self.waves.push(Wave { who, from });
                from += REACTION_GAP;
            }
        }
    }

    /// Seconds since this person raised their hand, while it is up.
    pub fn waving(&self, member: MemberId) -> Option<f32> {
        let wave = self.waves.iter().find(|wave| wave.who == member)?;
        let elapsed = self.clock - wave.from;
        (elapsed >= 0.).then_some(elapsed)
    }

    pub fn actor(&self, member: MemberId) -> Option<&Actor> {
        let id = ActorId::Member(member);
        self.actors.iter().find(|actor| actor.id == id)
    }

    pub fn room(&self, id: RoomId) -> Option<&Room> {
        self.floor.rooms.iter().find(|room| room.id == id)
    }

    fn beside_people(&self, target: Vec2) -> Vec2 {
        if !self.is_taken(target, PERSONAL_SPACE) {
            return target;
        }
        [(56., 0.), (-56., 0.), (0., -56.), (0., 56.)]
            .into_iter()
            .map(|(x, y)| Vec2::new(target.x + x, target.y + y))
            .find(|&spot| {
                !self.is_taken(spot, PERSONAL_SPACE)
                    && !is_blocked(
                        self.floor.bounds,
                        &self.walls,
                        &self.furniture,
                        spot,
                        CLEARANCE,
                    )
            })
            .unwrap_or(target)
    }

    pub fn walk_to_my_desk(&mut self) {
        let ActorId::Member(me) = self.me().id else {
            return;
        };
        let seat = self
            .floor
            .desks
            .iter()
            .find(|desk| desk.owner == Some(me))
            .map(|desk| desk.seat);
        if let Some(seat) = seat {
            self.walk_to(seat);
        }
    }

    /// Whether the next step can change anything. When this is false the map
    /// must stop asking for frames.
    pub fn is_moving(&self) -> bool {
        !self.held.is_empty()
            || !self.waves.is_empty()
            || self.knock.is_some()
            || self.doors != self.door_targets()
            || self.actors.iter().any(|actor| {
                !actor.route.is_empty() || !actor.patrol.is_empty() || actor.walked > 0.
            })
    }

    pub fn step(&mut self, seconds: f32) {
        self.clock += seconds.max(0.);
        let seconds = seconds.clamp(0., MAX_STEP);
        let distance = WALK_SPEED * seconds;
        let start = self.me().position;
        let closed = self.closed_off();
        self.walk_by_keys(distance, &closed);
        for (ix, actor) in self.actors.iter_mut().enumerate() {
            let from = if ix == self.me { start } else { actor.position };
            if actor.route.is_empty() && !actor.patrol.is_empty() {
                actor.patrol.rotate_left(1);
                actor.route = self
                    .grid
                    .route(actor.position, actor.patrol[0], &[], |_| true)
                    .unwrap_or_default();
            }
            follow_route(actor, distance);
            // A door can shut after the route was found.
            if ix == self.me && closed.iter().any(|area| area.contains(actor.position)) {
                actor.position = from;
                actor.route.clear();
            }
            actor.record_step(from);
        }
        self.step_encounters(seconds);
    }

    fn step_encounters(&mut self, seconds: f32) {
        let clock = self.clock;
        self.waves.retain(|wave| clock - wave.from < WAVE_SECONDS);

        match self.knock {
            Some(Knock::Walking(id)) if self.me().route.is_empty() => {
                let me = self.me().position;
                let step = self.room(id).map(doorstep);
                self.knock = step
                    .filter(|step| step.distance(me) < DOORSTEP)
                    .map(|_| Knock::Waiting(id, clock + KNOCK_SECONDS));
                if let Some(door) = self.room(id).map(|room| room.door.center())
                    && self.knock.is_some()
                {
                    self.actors[self.me].facing = facing(me, door);
                }
            }
            Some(Knock::Waiting(id, until)) if clock >= until => {
                self.knock = None;
                self.admitted = Some(id);
            }
            _ => {}
        }

        let me = self.me().position;
        let has_left =
            |room: &Room| !room.bounds.contains(me) && room.door.center().distance(me) > LEFT_DOOR;
        if self
            .admitted
            .and_then(|id| self.room(id))
            .is_some_and(has_left)
        {
            self.admitted = None;
        }

        let targets = self.door_targets();
        for (door, target) in self.doors.iter_mut().zip(targets) {
            let change = (target - *door).clamp(-seconds * DOOR_SPEED, seconds * DOOR_SPEED);
            *door += change;
        }
    }

    fn walk_by_keys(&mut self, distance: f32, closed: &[Rect]) {
        let axis = |negative, positive| {
            f32::from(i8::from(self.held.contains(&positive)))
                - f32::from(i8::from(self.held.contains(&negative)))
        };
        let direction = Vec2::new(
            axis(Direction::Left, Direction::Right),
            axis(Direction::Up, Direction::Down),
        );
        let length = direction.length();
        if length == 0. {
            return;
        }
        // Each axis is tried on its own, so walking into a wall at an angle
        // slides along it.
        let mut position = self.me().position;
        for (dx, dy) in [(direction.x, 0.), (0., direction.y)] {
            let next = Vec2::new(
                position.x + dx / length * distance,
                position.y + dy / length * distance,
            );
            if !is_blocked(
                self.floor.bounds,
                &self.walls,
                &self.furniture,
                next,
                CLEARANCE,
            ) && !closed.iter().any(|area| area.contains(next))
            {
                position = next;
            }
        }
        self.actors[self.me].position = position;
    }

    pub fn room_at(&self, point: Vec2) -> Option<&Room> {
        self.floor
            .rooms
            .iter()
            .find(|room| room.bounds.contains(point))
    }

    /// Members who would hear the current member: everyone in the same room,
    /// or everyone close by outside of rooms.
    pub fn hearing(&self) -> impl Iterator<Item = MemberId> {
        let me = self.me();
        let my_room = self.room_at(me.position).map(|room| room.id);
        self.actors.iter().filter_map(move |actor| {
            let ActorId::Member(id) = actor.id else {
                return None;
            };
            let same_place = self.room_at(actor.position).map(|room| room.id) == my_room;
            let near = my_room.is_some() || actor.position.distance(me.position) <= HEARING_RANGE;
            (actor.id != me.id && same_place && near).then_some(id)
        })
    }
}

/// Where people sit on the far side of a table, facing the viewer.
pub fn table_seats(table: Rect) -> Vec<Vec2> {
    let count = if table.w > 160. { 3_u8 } else { 2 };
    (0..count)
        .map(|ix| {
            // Close to the ends of the table, so names have room.
            let share = 0.13 + 0.74 * f32::from(ix) / f32::from(count - 1);
            Vec2::new(table.x + table.w * share, table.y - 16.)
        })
        .collect()
}

/// A room and its doorway, where a figure would stand in the door.
fn closed_areas(room: &Room) -> [Rect; 2] {
    [room.bounds, room.door.inflate(CLEARANCE)]
}

/// In front of a door, or behind it for a negative `distance`.
fn beside_door(room: &Room, distance: f32) -> Vec2 {
    let door = room.door.center();
    let center = room.bounds.center();
    if room.door.w > room.door.h {
        let away = (door.y - center.y).signum();
        Vec2::new(door.x, door.y + away * distance)
    } else {
        let away = (door.x - center.x).signum();
        Vec2::new(door.x + away * distance, door.y)
    }
}

fn doorstep(room: &Room) -> Vec2 {
    beside_door(room, DOORSTEP)
}

fn facing(from: Vec2, to: Vec2) -> Direction {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    match (dx.abs() > dy.abs(), dx > 0., dy > 0.) {
        (true, true, _) => Direction::Right,
        (true, false, _) => Direction::Left,
        (false, _, true) => Direction::Down,
        (false, _, false) => Direction::Up,
    }
}

fn follow_route(actor: &mut Actor, mut distance: f32) {
    while distance > 0. && !actor.route.is_empty() {
        let next = actor.route[0];
        let remaining = actor.position.distance(next);
        if remaining <= distance {
            actor.position = next;
            actor.route.remove(0);
            distance -= remaining;
        } else {
            let share = distance / remaining;
            actor.position.x += (next.x - actor.position.x) * share;
            actor.position.y += (next.y - actor.position.y) * share;
            return;
        }
    }
}

fn is_blocked(floor: Rect, walls: &[Rect], furniture: &[Rect], point: Vec2, radius: f32) -> bool {
    let inside = point.x >= floor.x + radius
        && point.y >= floor.y + radius
        && point.x <= floor.right() - radius
        && point.y <= floor.bottom() - radius;
    !inside
        || walls
            .iter()
            .chain(furniture)
            .any(|rect| rect.inflate(radius).contains(point))
}

/// Room outlines with a gap at each door.
fn walls(floor: &Floor) -> Vec<Rect> {
    let mut walls = Vec::with_capacity(floor.rooms.len() * 5);
    for room in &floor.rooms {
        let Rect { x, y, w, h } = room.bounds;
        let half = WALL / 2.;
        let sides = [
            Rect::new(x - half, y - half, w + WALL, WALL),
            Rect::new(x - half, y + h - half, w + WALL, WALL),
            Rect::new(x - half, y - half, WALL, h + WALL),
            Rect::new(x + w - half, y - half, WALL, h + WALL),
        ];
        for side in sides {
            if !side.intersects(room.door) {
                walls.push(side);
            } else if side.w > side.h {
                walls.push(Rect::new(side.x, side.y, room.door.x - side.x, WALL));
                let end = room.door.right();
                walls.push(Rect::new(end, side.y, side.right() - end, WALL));
            } else {
                walls.push(Rect::new(side.x, side.y, WALL, room.door.y - side.y));
                let end = room.door.bottom();
                walls.push(Rect::new(side.x, end, WALL, side.bottom() - end));
            }
        }
    }
    walls
}

#[cfg(test)]
mod tests {
    use inupm_domain::mock;

    use super::*;

    fn world() -> World {
        let workspace = mock::workspace();
        World::new(
            workspace.floor().clone(),
            workspace.members(),
            workspace.me(),
            &workspace.seated(),
        )
        .expect("the current member has a desk")
    }

    fn run(world: &mut World, seconds: f32) {
        let frames = (0..).take_while(|frame| f32::from(*frame) / 60. < seconds);
        for _ in frames.map(|frame: u16| frame) {
            world.step(1. / 60.);
        }
    }

    fn is_clear(world: &World, point: Vec2) -> bool {
        !is_blocked(
            world.floor.bounds,
            &world.walls,
            &world.furniture,
            point,
            CLEARANCE,
        )
    }

    #[test]
    fn everyone_starts_where_they_can_move() {
        let world = world();

        // Two of the sixteen members are offline.
        assert_eq!(world.actors().len(), 14);
        for actor in world.actors() {
            assert!(is_clear(&world, actor.position), "{:?} is stuck", actor.id);
        }
    }

    #[test]
    fn walking_never_enters_walls_or_furniture() {
        for direction in [
            Direction::Up,
            Direction::Down,
            Direction::Left,
            Direction::Right,
        ] {
            let mut world = world();
            world.hold(direction);
            for _ in 0..600 {
                world.step(1. / 60.);
                assert!(is_clear(&world, world.me().position));
            }
        }
    }

    #[test]
    fn diagonal_walking_is_not_faster() {
        let mut straight = world();
        straight.hold(Direction::Right);
        let start = straight.me().position;
        straight.step(0.02);
        let straight_distance = straight.me().position.distance(start);

        let mut diagonal = world();
        diagonal.hold(Direction::Right);
        diagonal.hold(Direction::Down);
        diagonal.step(0.02);

        assert!(diagonal.me().position.distance(start) <= straight_distance + 0.01);
    }

    #[test]
    fn a_long_stall_does_not_jump_through_walls() {
        let mut world = world();
        world.hold(Direction::Right);
        let start = world.me().position;

        world.step(30.);

        assert!(world.me().position.distance(start) <= WALK_SPEED * MAX_STEP + 0.01);
    }

    #[test]
    fn a_figure_looks_where_it_walks_and_then_stands_still() {
        let mut world = world();
        world.hold(Direction::Left);
        world.step(1. / 60.);
        assert_eq!(world.me().facing, Direction::Left);
        assert!(world.me().walked > 0.);

        world.release_all();
        assert!(world.is_moving(), "one more frame draws the resting pose");
        world.step(1. / 60.);

        assert!(world.me().walked.abs() < f32::EPSILON);
        assert!(!world.is_moving());
    }

    #[test]
    fn walking_diagonally_does_not_flicker_between_poses() {
        let mut world = world();
        world.hold(Direction::Right);
        world.hold(Direction::Up);
        world.step(0.008);
        let facing = world.me().facing;

        for frame in 0_u8..20 {
            world.step(0.008 + f32::from(frame % 3) * 0.0007);
            assert_eq!(world.me().facing, facing);
        }
    }

    #[test]
    fn walking_to_a_free_chair_ends_in_it() {
        let seats: Vec<Vec2> = world().seats().collect();
        for seat in seats {
            let mut world = world();
            if world.is_taken(seat, PERSONAL_SPACE) {
                continue;
            }
            world.walk_to(seat);
            run(&mut world, 14.);

            assert!(world.is_seat(world.me().position), "missed {seat:?}");
        }
    }

    #[test]
    fn walking_to_someone_stops_beside_them() {
        let mut world = world();
        let other = usize::from(world.me == 0);
        let target = world.actors[other].position;

        world.walk_to(target);
        run(&mut world, 14.);

        assert!(world.me().position.distance(target) >= PERSONAL_SPACE);
    }

    #[test]
    fn people_in_conversation_sit_together() {
        let world = world();

        let meeting = world
            .actors()
            .iter()
            .filter(|actor| world.room_at(actor.position).is_some())
            .count();

        assert_eq!(meeting, 3);
    }

    #[test]
    fn releasing_everything_stops_a_stuck_key() {
        let mut world = world();
        world.hold(Direction::Left);
        assert!(world.is_moving());

        world.release_all();

        assert!(!world.is_moving());
    }

    #[test]
    fn walking_into_a_room_goes_through_its_door() {
        let mut world = world();
        let inside = Vec2::new(420., 240.);
        assert_eq!(world.walk_to(inside), None);
        assert!(world.is_moving());

        run(&mut world, 12.);

        assert!(!world.is_moving());
        assert_eq!(
            world.room_at(world.me().position).map(|room| &*room.name),
            Some("Rinjani")
        );
    }

    /// Three people meet here from the start.
    const IN_USE: RoomId = RoomId(1);
    const EMPTY: RoomId = RoomId(2);

    fn entry(world: &World, room: RoomId) -> Entry {
        world.entry(world.room(room).expect("a room"))
    }

    #[test]
    fn a_room_in_use_is_shut_until_someone_answers_the_knock() {
        let mut world = world();
        assert_eq!(entry(&world, IN_USE), Entry::Shut);
        assert_eq!(entry(&world, EMPTY), Entry::Open);

        assert_eq!(world.walk_to(Vec2::new(100., 240.)), Some(IN_USE));
        run(&mut world, 12.);
        assert_eq!(entry(&world, IN_USE), Entry::Shut, "walking is not enough");

        world.knock(IN_USE);
        assert_eq!(entry(&world, IN_USE), Entry::Knocking);
        run(&mut world, KNOCK_SECONDS + 1.);
        assert_eq!(world.admitted(), Some(IN_USE));
        assert_eq!(entry(&world, IN_USE), Entry::Open);
        assert!(!world.is_moving());

        world.enter(IN_USE);
        run(&mut world, 12.);
        assert_eq!(entry(&world, IN_USE), Entry::Inside);
        assert_eq!(world.hearing().count(), 3);
    }

    #[test]
    fn a_knock_starts_at_the_door_from_anywhere() {
        let mut world = world();

        world.knock(IN_USE);
        assert!(!world.is_waiting());
        run(&mut world, 14.);

        assert_eq!(world.admitted(), Some(IN_USE));
        assert_eq!(world.me().facing, Direction::Up);
    }

    #[test]
    fn walking_away_gives_up_the_knock() {
        let mut world = world();
        world.knock(IN_USE);

        world.hold(Direction::Down);
        world.release_all();
        run(&mut world, 5.);

        assert_eq!(world.knocking(), None);
        assert_eq!(world.admitted(), None);
    }

    #[test]
    fn keys_cannot_push_through_a_shut_door() {
        let mut world = world();
        let me = world.me;
        world.actors[me].position = doorstep(world.room(IN_USE).expect("a room"));

        world.hold(Direction::Up);
        run(&mut world, 2.);

        assert_eq!(entry(&world, IN_USE), Entry::Shut);
    }

    #[test]
    fn the_door_closes_behind_a_guest_and_never_on_them() {
        let mut world = world();
        world.knock(IN_USE);
        run(&mut world, 14.);
        world.enter(IN_USE);
        run(&mut world, 12.);

        world.walk_to_my_desk();
        while world.is_moving() {
            world.step(1. / 60.);
            assert!(is_clear(&world, world.me().position));
        }

        assert_eq!(entry(&world, IN_USE), Entry::Shut);
        assert!(world.is_seat(world.me().position), "back at the desk");
    }

    #[test]
    fn a_wave_is_answered_and_then_both_hands_go_down() {
        let mut world = world();
        let ActorId::Member(me) = world.me().id else {
            panic!("the current member is a member");
        };
        let other = world.hearing().next().expect("someone is near");

        world.wave();
        world.wave_back([other]);
        assert!(world.waving(me).is_some());
        assert!(world.waving(other).is_none(), "people take a moment");

        run(&mut world, REACTION + 0.1);
        assert!(world.waving(other).is_some());

        run(&mut world, REACTION + WAVE_SECONDS);
        assert!(world.waving(me).is_none() && world.waving(other).is_none());
        assert!(!world.is_moving());
    }

    #[test]
    fn every_room_and_desk_can_be_reached() {
        let world = world();
        let start = world.me().position;

        for desk in &world.floor.desks {
            assert!(world.grid.route(start, desk.seat, &[], |_| true).is_some());
        }
        for room in &world.floor.rooms {
            let corner = Vec2::new(room.bounds.right() - 40., room.bounds.y + 90.);
            assert!(
                world.grid.route(start, corner, &[], |_| true).is_some(),
                "{} is closed off",
                room.name
            );
        }
    }

    #[test]
    fn walls_stop_sound() {
        let mut world = world();
        let me = world.me;
        world.actors[me].position = Vec2::new(200., 270.);
        let other = usize::from(me == 0);
        world.actors[other].position = Vec2::new(200., 330.);
        let ActorId::Member(id) = world.actors[other].id else {
            panic!("members come first");
        };
        assert!(!world.hearing().any(|heard| heard == id));

        world.actors[other].position = Vec2::new(340., 80.);

        assert!(world.hearing().any(|heard| heard == id));
    }
    fn solid(world: &World, point: Vec2) -> bool {
        let mut rects = world.walls.iter().chain(&world.furniture);
        rects.any(|rect| rect.contains(point))
    }

    fn place(world: &mut World, at: Vec2) {
        let me = world.me;
        world.actors[me].position = at;
    }

    /// Points all over the floor, off the grid that routes follow.
    fn spots(world: &World) -> Vec<Vec2> {
        let Rect { w, h, .. } = world.floor.bounds;
        let along = |length: f32| {
            (0_u16..)
                .map(|ix| f32::from(ix) * 19.3 + 0.4)
                .take_while(move |at| *at < length)
        };
        along(w)
            .flat_map(|x| along(h).map(move |y| Vec2::new(x, y)))
            .collect()
    }

    #[test]
    fn no_double_click_leads_through_a_shut_door() {
        let fresh = world();
        let room = fresh.room(IN_USE).expect("a room").clone();
        let door = room.door.inflate(CLEARANCE);
        let mut world = world();
        for target in spots(&fresh) {
            let shut = world.walk_to(target);

            let route = &world.me().route;
            assert!(
                !route
                    .iter()
                    .any(|&at| room.bounds.contains(at) || door.contains(at)),
                "a click on {target:?} walks into the room"
            );
            if door.contains(target) {
                assert_eq!(shut, Some(IN_USE), "the door itself is shut too");
            }
        }
    }

    #[test]
    fn a_door_that_shuts_on_the_way_stops_the_walk() {
        let mut world = world();
        world.knock(IN_USE);
        run(&mut world, 14.);
        world.walk_to(Vec2::new(310., 400.));
        run(&mut world, 3.);
        world.enter(IN_USE);
        world.admitted = None;

        run(&mut world, 14.);

        assert_eq!(entry(&world, IN_USE), Entry::Shut);
        assert!(!world.is_moving());
    }

    #[test]
    fn routes_start_on_the_near_side_of_a_wall() {
        let mut world = world();
        let room = world.room(IN_USE).expect("a room").clone();
        // Behind a bookshelf, and in the gap beside it.
        let narrow = [Vec2::new(1039., 21.4), Vec2::new(1027.9, 41.5)];
        // Nobody fits through the gaps that lead behind the pantry counter.
        let sealed = Rect::new(1300., 650., 330., 75.);
        for start in spots(&world).into_iter().chain(narrow) {
            let is_inside = room.bounds.contains(start) || sealed.contains(start);
            if !is_clear(&world, start) || is_inside {
                continue;
            }
            place(&mut world, start);
            if !world.is_shut(&room) {
                continue;
            }
            let goal = Vec2::new(1200., 500.);
            world.walk_to(goal);
            let is_there = start.distance(goal) < 40.;
            assert!(is_there || world.is_moving(), "stuck at {start:?}");
            for _ in 0..30 {
                world.step(1. / 60.);
                let at = world.me().position;
                assert!(!solid(&world, at), "{start:?} leads into a wall at {at:?}");
                assert!(world.is_shut(&room), "{start:?} leads into the shut door");
            }
        }
    }

    #[test]
    fn a_walk_from_the_edge_of_a_shut_door_or_wall_stays_outside() {
        for start in [Vec2::new(350., 298.5), Vec2::new(1015.9, 13.8)] {
            let mut world = world();
            place(&mut world, start);
            let room = world.room_at(start).map(|room| room.id);

            world.walk_to_my_desk();
            for _ in 0..60 {
                world.step(1. / 60.);
                let at = world.me().position;
                assert_eq!(world.room_at(at).map(|room| room.id), room);
                assert_eq!(entry(&world, IN_USE), Entry::Shut);
            }
        }
    }

    #[test]
    fn a_command_takes_over_from_a_held_key_until_it_is_pressed_again() {
        let mut world = world();
        place(&mut world, Vec2::new(710., 310.));
        world.hold(Direction::Right);
        world.step(1. / 60.);

        world.walk_to_my_desk();
        run(&mut world, 10.);
        assert!(world.is_seat(world.me().position));
        assert!(!world.is_moving());

        world.walk_to(Vec2::new(710., 310.));
        world.hold(Direction::Right);
        assert!(world.me().route.is_empty(), "the key takes over");
    }

    #[test]
    fn a_knock_stops_a_held_key() {
        let mut world = world();
        let step = doorstep(world.room(IN_USE).expect("a room"));
        place(&mut world, step);
        world.hold(Direction::Right);
        world.step(1. / 60.);

        world.knock(IN_USE);
        run(&mut world, KNOCK_SECONDS + 1.);

        assert_eq!(world.admitted(), Some(IN_USE));
        assert!(world.me().position.distance(step) < DOORSTEP);
    }

    #[test]
    fn waving_again_at_once_lets_the_hand_go_on() {
        let mut world = world();
        let ActorId::Member(me) = world.me().id else {
            panic!("the current member is a member");
        };
        let mut longest = 0_f32;
        for _ in 0..60 {
            world.wave();
            run(&mut world, 0.08);
            longest = longest.max(world.waving(me).unwrap_or_default());
        }

        assert!(longest > 1., "the hand never gets to wave: {longest}");
    }
}
