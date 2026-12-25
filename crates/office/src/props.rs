//! Turns the floor plan into the things that stand on it.

use inupm_domain::{DecorKind, Desk, Floor, Rect, RoomKind, Vec2};

use crate::{
    art::Sprite,
    world::{WALL, table_seats},
};

pub const WALL_HEIGHT: f32 = 52.;
const GLASS_HEIGHT: f32 = 32.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Sprite(Sprite),
    Wall,
    /// A wall running away from the viewer, of which only the top shows.
    WallEnd,
    Glass,
    /// The door of a meeting room, by its place in the list of rooms.
    Door(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prop {
    pub shape: Shape,
    /// Where it is drawn, including its height.
    pub bounds: Rect,
    /// Where it touches the floor. Things further down stand in front.
    pub base: f32,
}

impl Prop {
    /// Lies on the floor, so people always walk over it.
    pub fn is_flat(&self) -> bool {
        matches!(
            self.shape,
            Shape::Sprite(Sprite::Decor {
                kind: DecorKind::Rug,
                ..
            })
        )
    }

    /// Centres a drawing on `x` with its lower edge on `bottom`.
    fn sprite(sprite: Sprite, x: f32, bottom: f32, base: f32) -> Self {
        let (w, h) = sprite.size();
        Self {
            shape: Shape::Sprite(sprite),
            bounds: Rect::new(x - w / 2., bottom - h, w, h),
            base,
        }
    }
}

/// Everything on the floor except people, from back to front.
pub fn props(floor: &Floor, walls: &[Rect]) -> Vec<Prop> {
    let mut props = vec![back_wall(floor)];
    props.extend(walls.iter().filter_map(|wall| wall_prop(floor, *wall)));
    let doors = floor.rooms.iter().enumerate();
    props.extend(
        doors
            .filter(|(_, room)| room.kind == RoomKind::Meeting)
            .map(|(ix, room)| Prop {
                shape: Shape::Door(ix),
                bounds: Rect::new(
                    room.door.x,
                    room.door.center().y - WALL / 2. - GLASS_HEIGHT,
                    room.door.w,
                    GLASS_HEIGHT + WALL,
                ),
                base: room.door.center().y + WALL / 2.,
            }),
    );
    for desk in &floor.desks {
        props.extend(desk_props(desk));
    }
    for room in &floor.rooms {
        let Some(table) = room.table else { continue };
        let sprite = Sprite::Table {
            w: units(table.w),
            h: units(table.h),
        };
        props.push(Prop::sprite(
            sprite,
            table.center().x,
            table.bottom() + 6.,
            table.bottom(),
        ));
        for Vec2 { x, y } in table_seats(table) {
            props.push(Prop::sprite(Sprite::ChairFront, x, y + 5., y - 3.));
            if room.kind == RoomKind::Meeting {
                let y = table.bottom() + 22.;
                props.push(Prop::sprite(Sprite::ChairBack, x, y + 5., y + 3.));
            }
        }
    }
    props.extend(floor.decor.iter().map(|decor| {
        let Rect { w, h, .. } = decor.bounds;
        let sprite = Sprite::Decor {
            kind: decor.kind,
            w: units(w),
            h: units(h),
        };
        let bottom = decor.bounds.bottom();
        let (lower_edge, base) = if decor.kind.is_on_wall() {
            (decor.bounds.y - 9., decor.bounds.y + WALL)
        } else if decor.kind == DecorKind::Rug {
            (bottom, decor.bounds.y)
        } else {
            (bottom + 5., bottom)
        };
        Prop::sprite(sprite, decor.bounds.center().x, lower_edge, base)
    }));
    props.sort_by(|a, b| a.base.total_cmp(&b.base));
    props
}

fn back_wall(floor: &Floor) -> Prop {
    let Rect { x, y, w, .. } = floor.bounds;
    Prop {
        shape: Shape::Wall,
        bounds: Rect::new(x, y - WALL_HEIGHT, w, WALL_HEIGHT + WALL / 2.),
        // Behind the walls between rooms, which start just above the floor.
        base: y - WALL,
    }
}

fn desk_props(desk: &Desk) -> [Prop; 2] {
    let variant = u8::try_from(desk.id.0 * 7 / 3 % 4).unwrap_or(0);
    let bottom = desk.bounds.bottom();
    [
        Prop::sprite(
            Sprite::ChairFront,
            desk.seat.x,
            desk.seat.y + 5.,
            desk.seat.y - 3.,
        ),
        Prop::sprite(
            Sprite::Desk(variant),
            desk.bounds.center().x,
            bottom + 6.,
            bottom,
        ),
    ]
}

/// The near side of a room is glass, so the people inside stay visible.
fn wall_prop(floor: &Floor, wall: Rect) -> Option<Prop> {
    if wall.w < wall.h {
        return Some(Prop {
            shape: Shape::WallEnd,
            bounds: Rect::new(wall.x, wall.y - WALL_HEIGHT, wall.w, wall.h + WALL_HEIGHT),
            base: wall.y,
        });
    }
    let line = wall.center().y;
    if (line - floor.bounds.y).abs() < 1. {
        // The back wall of the building already stands here.
        return None;
    }
    let is_near_side = floor
        .rooms
        .iter()
        .any(|room| (room.bounds.bottom() - line).abs() < 1.);
    let (shape, height) = if is_near_side {
        (Shape::Glass, GLASS_HEIGHT)
    } else {
        (Shape::Wall, WALL_HEIGHT)
    };
    Some(Prop {
        shape,
        bounds: Rect::new(wall.x, wall.y - height, wall.w, wall.h + height),
        base: wall.bottom(),
    })
}

fn units(value: f32) -> u16 {
    // Furniture is a few hundred units wide at most.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the floor plan holds small positive sizes"
    )]
    let units = value as u16;
    units
}

#[cfg(test)]
mod tests {
    use inupm_domain::mock;

    use super::*;
    use crate::world::World;

    #[test]
    fn props_are_sorted_from_back_to_front() {
        let workspace = mock::workspace();
        let floor = workspace.floor().clone();
        let world = World::new(floor.clone(), workspace.members(), workspace.me(), &[])
            .expect("the current member has a desk");

        let props = props(&floor, world.walls());

        assert!(props.is_sorted_by(|a, b| a.base <= b.base));
        assert_eq!(props[0].shape, Shape::Wall);
    }
}
