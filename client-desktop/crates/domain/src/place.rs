use crate::codec::stored;
use std::sync::Arc;

use crate::{ConversationId, DeskId, MemberId, RoomId};

/// Office coordinates in world units. One unit is one logical pixel at zoom 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn length(self) -> f32 {
        self.x.hypot(self.y)
    }

    pub fn distance(self, other: Self) -> f32 {
        Self::new(self.x - other.x, self.y - other.y).length()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn center(self) -> Vec2 {
        Vec2::new(self.x + self.w / 2., self.y + self.h / 2.)
    }

    pub fn contains(self, point: Vec2) -> bool {
        point.x >= self.x && point.x < self.right() && point.y >= self.y && point.y < self.bottom()
    }

    pub fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    #[must_use]
    pub fn inflate(self, by: f32) -> Self {
        Self::new(self.x - by, self.y - by, self.w + by * 2., self.h + by * 2.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomKind {
    Meeting,
    Quiet,
    Pantry,
}

#[derive(Clone, Debug)]
pub struct Room {
    pub id: RoomId,
    pub kind: RoomKind,
    pub name: Arc<str>,
    pub bounds: Rect,
    /// The gap in the wall people walk through.
    pub door: Rect,
    pub table: Option<Rect>,
    pub channel: Option<ConversationId>,
}

#[derive(Clone, Copy, Debug)]
pub struct Desk {
    pub id: DeskId,
    pub owner: Option<MemberId>,
    pub bounds: Rect,
    pub seat: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecorKind {
    Plant,
    TallPlant,
    Sofa,
    CoffeeTable,
    Bookshelf,
    Whiteboard,
    Window,
    Counter,
    Fridge,
    Beanbag,
    Lamp,
    Rug,
}

impl DecorKind {
    pub fn is_on_wall(self) -> bool {
        matches!(self, Self::Whiteboard | Self::Window)
    }

    /// Whether people walk around it.
    pub fn is_solid(self) -> bool {
        !self.is_on_wall() && !matches!(self, Self::Rug | Self::Beanbag)
    }
}

/// Furniture that belongs to nobody. `bounds` is its footprint on the floor.
#[derive(Clone, Copy, Debug)]
pub struct Decor {
    pub kind: DecorKind,
    pub bounds: Rect,
}

#[derive(Clone, Debug)]
pub struct Floor {
    pub bounds: Rect,
    pub rooms: Vec<Room>,
    pub desks: Vec<Desk>,
    pub decor: Vec<Decor>,
}

impl Floor {
    /// A small office for a few people, with free desks for those who come
    /// later.
    pub(crate) fn small(people: &[MemberId]) -> Self {
        let rooms = vec![
            Room {
                id: RoomId(1),
                kind: RoomKind::Meeting,
                name: "Melati".into(),
                bounds: Rect::new(0., 0., 380., 280.),
                door: Rect::new(270., 274., 80., 12.),
                table: Some(Rect::new(96., 130., 188., 78.)),
                channel: None,
            },
            Room {
                id: RoomId(2),
                kind: RoomKind::Pantry,
                name: "Pantry".into(),
                bounds: Rect::new(660., 0., 340., 280.),
                door: Rect::new(690., 274., 80., 12.),
                table: Some(Rect::new(772., 134., 146., 72.)),
                channel: None,
            },
        ];
        let mut owners = people.iter().copied();
        let mut desks = Vec::with_capacity(8);
        for row in 0_u8..2 {
            for column in 0_u8..4 {
                let x = 110. + f32::from(column) * 210.;
                let y = 440. + f32::from(row) * 150.;
                desks.push(Desk {
                    id: DeskId(u64::from(row) * 4 + u64::from(column) + 1),
                    owner: owners.next(),
                    bounds: Rect::new(x, y, 120., 44.),
                    seat: Vec2::new(x + 60., y - 16.),
                });
            }
        }
        let decor = [
            (DecorKind::Rug, 410., 104., 220., 140.),
            (DecorKind::Sofa, 445., 112., 150., 36.),
            (DecorKind::CoffeeTable, 480., 176., 80., 36.),
            (DecorKind::TallPlant, 612., 44., 28., 18.),
            (DecorKind::Plant, 24., 640., 26., 18.),
        ];
        let decor = decor.map(|(kind, x, y, w, h)| Decor {
            kind,
            bounds: Rect::new(x, y, w, h),
        });
        Self {
            bounds: Rect::new(0., 0., 1000., 700.),
            rooms,
            desks,
            decor: decor.to_vec(),
        }
    }
}

/// No office is that large. Finding a way through it would take forever.
const FARTHEST: f32 = 20_000.;

stored! {
    struct Floor { bounds, rooms, desks, decor }
    struct Rect { x, y, w, h } if (|it| [it.x, it.y, it.w, it.h].iter().all(|it| it.abs() <= FARTHEST))
    struct Room { id, kind, name, bounds, door, table, channel }
    struct Desk { id, owner, bounds, seat }
    struct Vec2 { x, y } if (|it| it.x.abs() <= FARTHEST && it.y.abs() <= FARTHEST)
    struct Decor { kind, bounds }
}

stored! {
    enum RoomKind { Meeting, Quiet, Pantry }
    enum DecorKind {
        Plant, TallPlant, Sofa, CoffeeTable, Bookshelf, Whiteboard, Window, Counter, Fridge,
        Beanbag, Lamp, Rug,
    }
}
