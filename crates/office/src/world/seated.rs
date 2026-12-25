//! Whoever is in a call that has a room sits in that room.

use inupm_domain::{MemberId, Rect, RoomId, Vec2};

use super::{
    Actor, ActorId, CLEARANCE, DOORSTEP, PERSONAL_SPACE, World, beside_door, is_blocked,
    table_seats,
};

/// Between two people who stand because every chair is taken.
const STANDING: f32 = 44.;
/// How far they keep from the walls.
const FROM_WALL: f32 = 40.;

impl World {
    /// The room whose call the current member is in. Its door is open for them.
    pub fn set_own_room(&mut self, room: Option<RoomId>) {
        self.own_room = room;
    }

    /// Puts someone into a room, or back at their desk, without a walk.
    pub fn place(&mut self, member: MemberId, room: Option<RoomId>) {
        let (Some(ix), Some(spot)) = (self.actor_ix(member), self.spot_for(member, room)) else {
            return;
        };
        let actor = &mut self.actors[ix];
        actor.position = spot;
        actor.route.clear();
        actor.walked = 0.;
        if ix == self.me {
            self.release_all();
            self.knock = None;
        }
        self.doors = self.door_targets();
    }

    /// Lets a colleague walk into a room, or back to their desk.
    pub fn send(&mut self, member: MemberId, room: Option<RoomId>) {
        let (Some(ix), Some(spot)) = (self.actor_ix(member), self.spot_for(member, room)) else {
            return;
        };
        let route = self
            .grid
            .route(self.actors[ix].position, spot, &[], |_| true);
        self.actors[ix].route =
            route.map_or_default(|route| route.into_iter().chain([spot]).collect());
    }

    fn actor_ix(&self, member: MemberId) -> Option<usize> {
        let id = ActorId::Member(member);
        self.actors.iter().position(|actor| actor.id == id)
    }

    fn spot_for(&self, member: MemberId, room: Option<RoomId>) -> Option<Vec2> {
        let Some(room) = room else {
            let mut desks = self.floor.desks.iter();
            let desk = desks.find(|desk| desk.owner == Some(member));
            return desk.map(|desk| desk.seat);
        };
        self.spot_in(room, ActorId::Member(member))
    }

    /// A chair, or a place to stand once all of them are taken.
    pub(super) fn spot_in(&self, room: RoomId, who: ActorId) -> Option<Vec2> {
        let room = self.room(room)?;
        let seats = room.table.map_or_default(table_seats);
        let seat = seats
            .into_iter()
            .find(|&seat| self.is_free_for(who, seat, PERSONAL_SPACE));
        seat.or_else(|| {
            let area = room.bounds.inflate(-FROM_WALL);
            let near = room.table.map_or(area.center(), inupm_domain::Rect::center);
            let mut spots: Vec<Vec2> = standing(area)
                .filter(|&spot| self.is_free_for(who, spot, STANDING) && self.is_open_floor(spot))
                .collect();
            spots.sort_by(|a, b| a.distance(near).total_cmp(&b.distance(near)));
            spots.first().copied()
        })
        .or_else(|| Some(beside_door(room, -DOORSTEP)))
    }

    /// Counts people where they are going, not where they walk right now.
    fn is_free_for(&self, who: ActorId, spot: Vec2, distance: f32) -> bool {
        let goal = |actor: &Actor| *actor.route.last().unwrap_or(&actor.position);
        let mut others = self.actors.iter().filter(|actor| actor.id != who);
        others.all(|actor| goal(actor).distance(spot) >= distance)
    }

    fn is_open_floor(&self, spot: Vec2) -> bool {
        let bounds = self.floor.bounds;
        !is_blocked(bounds, &self.walls, &self.furniture, spot, CLEARANCE)
    }
}

fn standing(area: Rect) -> impl Iterator<Item = Vec2> {
    let steps = |length: f32| {
        (0_u8..)
            .map(|ix| f32::from(ix) * STANDING)
            .take_while(move |at| *at <= length)
    };
    steps(area.h).flat_map(move |y| steps(area.w).map(move |x| Vec2::new(area.x + x, area.y + y)))
}
