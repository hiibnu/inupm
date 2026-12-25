use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

use inupm_domain::{Rect, Vec2};

const CELL: f32 = 20.;
const STRAIGHT: u32 = 10;
const DIAGONAL: u32 = 14;
/// How many cells away a place to stand is looked for. The narrow strip behind
/// a bookshelf takes seven.
const REACH: i32 = 9;

type Cell = (i32, i32);

/// Which parts of the floor a person can stand on.
pub struct Grid {
    columns: i32,
    rows: i32,
    blocked: Vec<bool>,
}

impl Grid {
    pub fn new(bounds: Rect, is_blocked: impl Fn(Vec2) -> bool) -> Self {
        let columns = cell_index(bounds.w);
        let rows = cell_index(bounds.h);
        let blocked = (0..rows)
            .flat_map(|y| (0..columns).map(move |x| center((x, y))))
            .map(is_blocked)
            .collect();
        Self {
            columns,
            rows,
            blocked,
        }
    }

    fn is_open(&self, (x, y): Cell) -> bool {
        (0..self.columns).contains(&x)
            && (0..self.rows).contains(&y)
            && usize::try_from(y * self.columns + x).is_ok_and(|ix| !self.blocked[ix])
    }

    /// The shortest walk between two points, or nothing if they are not
    /// connected. It avoids the closed areas and sets off in a straight line
    /// that is clear, so it never begins on the other side of a wall.
    pub fn route(
        &self,
        from: Vec2,
        to: Vec2,
        closed: &[Rect],
        is_clear: impl Fn(Vec2) -> bool,
    ) -> Option<Vec<Vec2>> {
        let is_open =
            |cell| self.is_open(cell) && !closed.iter().any(|area| area.contains(center(cell)));
        let is_straight = |cell| is_line_clear(from, center(cell), &is_clear);
        let start = nearest(from, |cell| is_open(cell) && is_straight(cell))?;
        let goal = nearest(to, is_open)?;
        let mut open = BinaryHeap::from([Reverse((estimate(start, goal), start))]);
        let mut best = HashMap::from([(start, (0_u32, start))]);

        while let Some(Reverse((_, cell))) = open.pop() {
            if cell == goal {
                let mut route = trace(&best, start, goal);
                // Going to the middle of the first cell is often a detour.
                let starts_clear = match route.get(1) {
                    Some(&second) => is_line_clear(from, second, &is_clear),
                    None => start == cell_at(from),
                };
                if starts_clear {
                    route.remove(0);
                }
                return Some(route);
            }
            let cost = best[&cell].0;
            for (next, step) in neighbours(cell, is_open) {
                let next_cost = cost + step;
                if best.get(&next).is_none_or(|&(known, _)| next_cost < known) {
                    best.insert(next, (next_cost, cell));
                    open.push(Reverse((next_cost + estimate(next, goal), next)));
                }
            }
        }
        None
    }
}

fn neighbours((x, y): Cell, is_open: impl Fn(Cell) -> bool) -> impl Iterator<Item = (Cell, u32)> {
    (-1..=1)
        .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
        .filter(|&step| step != (0, 0))
        .filter_map(move |(dx, dy)| {
            let next = (x + dx, y + dy);
            // A diagonal step needs both corners free, or it would cut
            // through the end of a wall.
            let clear = is_open(next) && is_open((x + dx, y)) && is_open((x, y + dy));
            let cost = if dx != 0 && dy != 0 {
                DIAGONAL
            } else {
                STRAIGHT
            };
            clear.then_some((next, cost))
        })
}

/// The cell closest to a point that fits.
fn nearest(point: Vec2, fits: impl Fn(Cell) -> bool) -> Option<Cell> {
    let (x, y) = cell_at(point);
    let distance = |cell: Cell| center(cell).distance(point);
    (0..REACH).find_map(|radius: i32| {
        (-radius..=radius)
            .flat_map(|dx| (-radius..=radius).map(move |dy| (dx, dy)))
            .filter(|(dx, dy)| dx.abs().max(dy.abs()) == radius)
            .map(|(dx, dy)| (x + dx, y + dy))
            .filter(|&cell| fits(cell))
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
    })
}

/// Whether every point on the way is clear, looking closely enough for the
/// short lines at the start of a route.
fn is_line_clear(from: Vec2, to: Vec2, is_clear: impl Fn(Vec2) -> bool) -> bool {
    (1_u8..=16).all(|ix| {
        let share = f32::from(ix) / 16.;
        is_clear(Vec2::new(
            from.x + (to.x - from.x) * share,
            from.y + (to.y - from.y) * share,
        ))
    })
}

fn trace(best: &HashMap<Cell, (u32, Cell)>, start: Cell, goal: Cell) -> Vec<Vec2> {
    let mut cell = goal;
    let mut route = vec![center(goal)];
    while cell != start {
        cell = best[&cell].1;
        route.push(center(cell));
    }
    route.reverse();
    route
}

fn estimate(a: Cell, b: Cell) -> u32 {
    let (dx, dy) = (a.0.abs_diff(b.0), a.1.abs_diff(b.1));
    STRAIGHT * dx.max(dy) + (DIAGONAL - STRAIGHT) * dx.min(dy)
}

fn cell_at(point: Vec2) -> Cell {
    (cell_index(point.x), cell_index(point.y))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "floor coordinates are a few thousand units at most"
)]
fn cell_index(value: f32) -> i32 {
    (value / CELL).floor() as i32
}

#[expect(
    clippy::cast_precision_loss,
    reason = "cell indexes are far below the exact range of f32"
)]
fn center((x, y): Cell) -> Vec2 {
    Vec2::new((x as f32 + 0.5) * CELL, (y as f32 + 0.5) * CELL)
}
