//! Lines from tasks that hold others up to the tasks that wait for them.

use gpui_kit::{
    App, Bounds, ContentMask, Entity, Hsla, IntoElement, PathBuilder, Pixels, Point, Styled,
    Window, canvas, component::ActiveTheme, point, px,
};
use inupm_domain::{Relation, Row, TaskId};

use super::{TasksView, draw::ROW};

/// How far a line runs before it turns, in rem.
const STUB: f32 = 0.5;
/// The size of an arrowhead, in rem.
const HEAD: f32 = 0.3125;

/// From the end of one bar to the beginning of another.
struct Arrow {
    from: Point<Pixels>,
    to: Point<Pixels>,
    /// Whether it touches the selected task.
    is_near: bool,
}

/// Draws the lines of the rows on screen below those rows. They follow the
/// scroll position, which is final only when everything has been laid out, so
/// nothing is worked out before painting.
pub(super) fn arrows(view: Entity<TasksView>) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let rem = window.rem_size();
            let arrows = view.read(cx).arrows(bounds, rem, cx);
            let theme = cx.theme();
            let (calm, near) = (theme.muted_foreground.opacity(0.55), theme.link);
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                for arrow in arrows {
                    let color = if arrow.is_near { near } else { calm };
                    paint(&arrow, rem, color, window);
                }
            });
        },
    )
}

impl TasksView {
    fn arrows(&self, bounds: Bounds<Pixels>, rem: Pixels, cx: &App) -> Vec<Arrow> {
        let data = self.workspace.read(cx);
        let row = rem * ROW;
        let offset = self.timeline.scroll.0.borrow().base_handle.offset().y;
        let top_of = |ix: usize| row * f32::from(u16::try_from(ix).unwrap_or(u16::MAX)) + offset;
        let on_screen = |ix: usize| top_of(ix) + row > px(0.) && top_of(ix) < bounds.size.height;
        let axis = &self.timeline.axis;
        let end_of = |id: TaskId, is_due: bool| {
            let task = data.task(id)?;
            let days = task.days()?;
            let ix = *self.timeline.places.get(&id)?;
            let (left, right) = (axis.x(*days.start()), axis.x(*days.end() + 1));
            let half = rem * (super::bar::BAR / 2.);
            let middle = (left + right) / 2.;
            let x = match (task.start.is_some(), is_due) {
                (true, true) => right - px(1.),
                (true, false) => left + px(1.),
                (false, true) => middle + half,
                (false, false) => middle - half,
            };
            let y = top_of(ix) + row / 2.;
            Some(bounds.origin + point(x, y))
        };
        let rows = self.rows.iter().enumerate();
        // Most rows are far above or below the page.
        let seen = rows
            .skip_while(|(ix, _)| !on_screen(*ix))
            .take_while(|(ix, _)| on_screen(*ix));
        let mut pairs = Vec::new();
        for (_, row) in seen {
            let Row::Task(id) = *row else {
                continue;
            };
            for (relation, other) in data.relations(id) {
                let pair = match relation {
                    Relation::BlockedBy => (other.id, id),
                    Relation::Blocks => (id, other.id),
                    Relation::Related => continue,
                };
                if !pairs.contains(&pair) {
                    pairs.push(pair);
                }
            }
        }
        pairs
            .into_iter()
            // Finished work holds nothing up.
            .filter(|(from, to)| data.blockers(*to).any(|task| task.id == *from))
            .filter_map(|(from, to)| {
                Some(Arrow {
                    from: end_of(from, true)?,
                    to: end_of(to, false)?,
                    is_near: self.selected == Some(from) || self.selected == Some(to),
                })
            })
            .collect()
    }
}

/// A line with soft corners. Where the second task begins too early it runs
/// back between the rows.
fn paint(arrow: &Arrow, rem: Pixels, color: Hsla, window: &mut Window) {
    let (from, to) = (arrow.from, arrow.to);
    let (stub, head) = (rem * STUB, rem * HEAD);
    let tip = to.x - px(1.);
    let mut turns = vec![from];
    if tip - stub * 2. >= from.x {
        let x = tip - stub * 1.5;
        turns.extend([point(x, from.y), point(x, to.y)]);
    } else {
        let half = rem * (ROW / 2.);
        let between = if to.y >= from.y {
            to.y - half
        } else {
            to.y + half
        };
        turns.extend([
            point(from.x + stub, from.y),
            point(from.x + stub, between),
            point(tip - stub * 1.5, between),
            point(tip - stub * 1.5, to.y),
        ]);
    }
    turns.push(point(tip - head, to.y));

    let mut line = PathBuilder::stroke(px(1.5));
    line.move_to(turns[0]);
    for corner in turns.windows(3) {
        let [before, at, after] = [corner[0], corner[1], corner[2]];
        let radius = rem * 0.3125;
        line.line_to(towards(at, before, radius));
        line.curve_to(towards(at, after, radius), at);
    }
    if let Some(end) = turns.last() {
        line.line_to(*end);
    }
    let mut tip_shape = PathBuilder::fill();
    let back = to.x - px(1.) - head;
    tip_shape.move_to(point(tip, to.y));
    tip_shape.line_to(point(back, to.y - head * 0.75));
    tip_shape.line_to(point(back, to.y + head * 0.75));
    tip_shape.close();
    for path in [line.build(), tip_shape.build()].into_iter().flatten() {
        window.paint_path(path, color);
    }
}

/// A point on the way from one corner to the next, at most halfway.
fn towards(from: Point<Pixels>, to: Point<Pixels>, distance: Pixels) -> Point<Pixels> {
    let step = |from: Pixels, to: Pixels| {
        let way = to - from;
        let length = distance.min(way.abs() / 2.);
        if way < px(0.) {
            from - length
        } else {
            from + length
        }
    };
    // Lines run straight along one side or the other.
    point(step(from.x, to.x), step(from.y, to.y))
}
