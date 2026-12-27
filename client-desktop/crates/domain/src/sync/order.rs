//! The fewest moves that turn one order into another.

use std::{collections::HashMap, hash::Hash};

/// The places in `wanted` of what has to move, from the top down. All others are
/// a longest run that stands in the same order in `now`. Both hold the same
/// tasks, steps, or whatever it is. Nobody can have moved what `is_fixed`, so it only moves if
/// nothing else explains the order.
pub(crate) fn moves<T: Copy + Eq + Hash>(
    now: &[T],
    wanted: &[T],
    is_fixed: impl Fn(T) -> bool,
) -> Vec<usize> {
    let start = now.iter().zip(wanted).take_while(|(a, b)| a == b).count();
    if start == wanted.len() {
        return Vec::new();
    }
    let ends = now[start..].iter().rev().zip(wanted[start..].iter().rev());
    let end = wanted.len() - ends.take_while(|(a, b)| a == b).count();
    let (now, wanted) = (&now[start..end], &wanted[start..end]);

    // Someone drags one task at a time, which takes no search.
    let last = wanted.len() - 1;
    if now[..last] == wanted[1..] && !is_fixed(wanted[0]) {
        return vec![start];
    }
    if now[1..] == wanted[..last] && !is_fixed(wanted[last]) {
        return vec![start + last];
    }

    let places = now.iter().enumerate().map(|(ix, id)| (*id, ix));
    let places: HashMap<_, _> = places.collect();
    let heavy = wanted.len() + 1;
    // The weight of the best run that ends at a place in `now`, and the place in
    // `wanted` where it ends, as a tree of prefix maxima.
    let mut best: Vec<(usize, Option<usize>)> = vec![(0, None); now.len() + 1];
    let mut before = vec![None; wanted.len()];
    for (ix, id) in wanted.iter().enumerate() {
        let Some(place) = places.get(id) else {
            continue;
        };
        let mut found = (0, None);
        let mut node = *place;
        while node > 0 {
            found = found.max(best[node]);
            node &= node - 1;
        }
        before[ix] = found.1;
        let weight = found.0 + if is_fixed(*id) { heavy } else { 1 };
        let mut node = place + 1;
        while node <= now.len() {
            best[node] = best[node].max((weight, Some(ix)));
            node += node.isolate_lowest_one();
        }
    }
    let mut stays = vec![false; wanted.len()];
    let mut last = best.iter().max().and_then(|best| best.1);
    while let Some(ix) = last {
        stays[ix] = true;
        last = before[ix];
    }
    let moved = stays.iter().enumerate().filter(|(_, stays)| !**stays);
    moved.map(|(ix, _)| start + ix).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TaskId;

    fn ids(ids: &[u64]) -> Vec<TaskId> {
        ids.iter().copied().map(TaskId).collect()
    }

    fn moved(now: &[u64], wanted: &[u64], fixed: &[u64]) -> Vec<u64> {
        let places = moves(&ids(now), &ids(wanted), |id| fixed.contains(&id.0));
        places.into_iter().map(|ix| wanted[ix]).collect()
    }

    #[test]
    fn one_move_is_one_move() {
        assert_eq!(moved(&[1, 2, 3, 4, 5], &[1, 2, 3, 4, 5], &[]), [0; 0]);
        assert_eq!(moved(&[1, 2, 3, 4, 5], &[5, 1, 2, 3, 4], &[]), [5]);
        assert_eq!(moved(&[1, 2, 3, 4, 5], &[2, 3, 4, 1, 5], &[]), [1]);
        assert_eq!(moved(&[1, 2, 3, 4, 5], &[1, 4, 2, 3, 5], &[]), [4]);
    }

    #[test]
    fn what_nobody_can_move_stays() {
        assert_eq!(moved(&[1, 2], &[2, 1], &[1]), [2]);
        assert_eq!(moved(&[1, 2], &[2, 1], &[2]), [1]);
        assert_eq!(moved(&[1, 2, 3, 4], &[2, 3, 4, 1], &[1]), [2, 3, 4]);
    }

    #[test]
    fn the_moves_lead_to_the_order() {
        let mut seed = 7_u64;
        for size in 0..40_u64 {
            let now: Vec<u64> = (0..size).collect();
            let mut wanted = now.clone();
            for ix in (1..wanted.len()).rev() {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let other = usize::try_from(seed >> 33).expect("small") % (ix + 1);
                wanted.swap(ix, other);
            }
            let mut order = now.clone();
            for id in moved(&now, &wanted, &[]) {
                order.retain(|other| *other != id);
                let ix = wanted.iter().position(|it| *it == id).expect("it");
                let after = ix.checked_sub(1).map(|ix| wanted[ix]);
                let after = after.and_then(|id| order.iter().position(|it| *it == id));
                order.insert(after.map_or(0, |ix| ix + 1), id);
            }
            assert_eq!(order, wanted);
        }
    }
}
