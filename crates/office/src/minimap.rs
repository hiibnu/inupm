//! The whole floor in a corner of the map, drawn from the same plan and the
//! same positions as the map itself.

use gpui_kit::{
    BorderStyle, Bounds, ContentMask, Pixels, Point, Size, Window, fill, point, px, quad,
};
use inupm_domain::{Floor, Rect, RoomKind, Vec2};

use crate::paint::{Camera, Paint, Scene, WALL_CAP};

/// Width of the drawing. Its height follows the floor.
pub const WIDTH: f32 = 184.;

const WOOD: Paint = Paint::new(0x00EA_D5B8, 0x0048_3A38);
const MEETING: Paint = Paint::new(0x00C9_D5EA, 0x002F_3A5C);
const QUIET: Paint = Paint::new(0x00CA_DFCF, 0x002B_4640);
const PANTRY: Paint = Paint::new(0x00F6_F1E8, 0x0046_4756);
const FURNITURE: Paint = Paint::new(0x00C9_9A64, 0x0080_6650);

pub fn height(floor: &Floor) -> f32 {
    WIDTH * floor.bounds.h / floor.bounds.w
}

/// The spot on the floor under a point of the minimap.
pub fn to_world(at: Point<Pixels>, view: Bounds<Pixels>, floor: Rect) -> Vec2 {
    let share = |offset: Pixels, length: Pixels| f32::from(offset) / f32::from(length).max(1.);
    let offset = at - view.origin;
    Vec2::new(
        floor.x + floor.w * share(offset.x, view.size.width).clamp(0., 1.),
        floor.y + floor.h * share(offset.y, view.size.height).clamp(0., 1.),
    )
}

/// `map` is the size of the large map, whose visible part gets a frame.
pub fn paint(scene: &Scene, map: Size<Pixels>, view: Bounds<Pixels>, window: &mut Window) {
    let floor = &scene.floor;
    let scale = f32::from(view.size.width) / floor.bounds.w;
    let place = |at: Vec2| {
        view.origin
            + point(
                px((at.x - floor.bounds.x) * scale),
                px((at.y - floor.bounds.y) * scale),
            )
    };
    let area = |rect: Rect| {
        Bounds::from_corners(
            place(Vec2::new(rect.x, rect.y)),
            place(Vec2::new(rect.right(), rect.bottom())),
        )
    };
    let tokens = &scene.tokens;
    window.with_content_mask(Some(ContentMask { bounds: view }), |window| {
        window.paint_quad(fill(view, WOOD.on(tokens)).corner_radii(px(6.)));
        for room in &floor.rooms {
            let color = match room.kind {
                RoomKind::Meeting => MEETING,
                RoomKind::Quiet => QUIET,
                RoomKind::Pantry => PANTRY,
            };
            window.paint_quad(quad(
                area(room.bounds),
                px(2.),
                color.on(tokens),
                px(1.),
                WALL_CAP.on(tokens),
                BorderStyle::Solid,
            ));
        }
        let tables = floor.rooms.iter().filter_map(|room| room.table);
        for rect in floor.desks.iter().map(|desk| desk.bounds).chain(tables) {
            window.paint_quad(fill(area(rect), FURNITURE.on(tokens)).corner_radii(px(1.)));
        }

        window.paint_quad(quad(
            area(visible(scene.camera, floor.bounds, map)),
            px(4.),
            scene.colors.accent.opacity(0.1),
            px(1.5),
            scene.colors.accent,
            BorderStyle::Solid,
        ));

        let dot = |at: Vec2, radius: f32| {
            Bounds::new(
                place(at) - point(px(radius), px(radius)),
                Size::new(px(radius * 2.), px(radius * 2.)),
            )
        };
        let (me, others): (Vec<_>, Vec<_>) = scene
            .actors
            .iter()
            .filter(|actor| actor.member.is_some())
            .partition(|actor| actor.member == Some(scene.me));
        for actor in others {
            window.paint_quad(quad(
                dot(actor.position, 3.),
                px(3.),
                tokens.presence(actor.presence),
                px(1.),
                scene.colors.popover,
                BorderStyle::Solid,
            ));
        }
        for actor in me {
            window.paint_quad(quad(
                dot(actor.position, 4.5),
                px(4.5),
                scene.colors.accent,
                px(1.5),
                scene.colors.popover,
                BorderStyle::Solid,
            ));
        }
    });
}

/// The part of the floor the large map shows.
fn visible(camera: Camera, floor: Rect, map: Size<Pixels>) -> Rect {
    let camera = camera.within(floor, map);
    let (w, h) = (
        f32::from(map.width) / camera.zoom,
        f32::from(map.height) / camera.zoom,
    );
    let (left, top) = (
        (camera.center.x - w / 2.).max(floor.x),
        (camera.center.y - h / 2.).max(floor.y),
    );
    let (right, bottom) = (
        (camera.center.x + w / 2.).min(floor.right()),
        (camera.center.y + h / 2.).min(floor.bottom()),
    );
    Rect::new(left, top, (right - left).max(0.), (bottom - top).max(0.))
}

#[cfg(test)]
mod tests {
    use gpui_kit::size;

    use super::*;

    const FLOOR: Rect = Rect::new(0., 0., 1600., 1000.);

    #[test]
    fn a_point_on_the_minimap_is_a_spot_on_the_floor() {
        let view = Bounds::new(point(px(20.), px(10.)), size(px(160.), px(100.)));

        assert_eq!(
            to_world(point(px(100.), px(60.)), view, FLOOR),
            Vec2::new(800., 500.)
        );
        assert_eq!(
            to_world(point(px(900.), px(0.)), view, FLOOR),
            Vec2::new(1600., 0.)
        );
    }

    #[test]
    fn the_frame_never_leaves_the_floor() {
        let camera = Camera {
            center: Vec2::new(0., 0.),
            zoom: 0.5,
        };

        let whole = visible(camera, FLOOR, size(px(1200.), px(900.)));
        let part = visible(camera, FLOOR, size(px(400.), px(200.)));

        assert_eq!(whole, FLOOR);
        assert!(part.w < FLOOR.w && part.x >= FLOOR.x && part.y >= FLOOR.y);
    }
}
