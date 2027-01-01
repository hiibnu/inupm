//! How often a member may do something. Only in memory, and gone with the
//! process.

use std::{
    collections::HashMap,
    hash::Hash,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use inupm_protocol::{ConversationId, HookId, WorkspaceId};

use crate::{api::Reader, inbox::Felt};

/// Below this many buckets nobody looks which of them are full again.
const FEW: usize = 1_024;

pub struct Limits {
    pub commands: Buckets<Reader>,
    /// Channels, direct conversations, and groups that someone makes.
    pub conversations: Buckets<Reader>,
    /// Files that someone asks room for.
    pub uploads: Buckets<Reader>,
    pub searches: Buckets<Reader>,
    /// Calls that someone starts or joins.
    pub calls: Buckets<Reader>,
    /// Calls that ring for someone, for each direct conversation.
    pub rings: Buckets<(Reader, ConversationId)>,
    /// Items in inboxes, by whoever caused them. For 500 people a hundred calls
    /// at once, and 72 more in each hour.
    pub items: Buckets<Reader>,
    /// The same for each rule, so that whoever it runs as loses nothing.
    pub rule_items: Buckets<(WorkspaceId, i64)>,
    /// How often someone brings up the same words by reacting to them.
    pub raises: Buckets<(Reader, Felt)>,
    /// What GitHub sends from one repository.
    pub pushes: Buckets<(WorkspaceId, HookId)>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            commands: Buckets::new(600, Duration::from_millis(100)),
            conversations: Buckets::new(20, Duration::from_mins(3)),
            uploads: Buckets::new(100, Duration::from_secs(6)),
            searches: Buckets::new(20, Duration::from_millis(500)),
            calls: Buckets::new(10, Duration::from_secs(6)),
            rings: Buckets::new(10, Duration::from_mins(3)),
            items: Buckets::new(50_000, Duration::from_millis(100)),
            rule_items: Buckets::new(50_000, Duration::from_millis(100)),
            raises: Buckets::new(3, Duration::from_mins(20)),
            pushes: Buckets::new(30, Duration::from_secs(6)),
        }
    }
}

/// One bucket for each key, which holds `burst` and gets one back every so
/// often. A full one is the same as none, so it takes no memory.
pub struct Buckets<K> {
    burst: f64,
    /// How long one of it takes to come back.
    each: Duration,
    levels: Mutex<Levels<K>>,
}

struct Levels<K> {
    /// What was left, and when that was.
    left: HashMap<K, (f64, Instant)>,
    /// With this many it is time to look for full ones.
    many: usize,
}

impl<K: Eq + Hash> Buckets<K> {
    pub fn new(burst: u32, each: Duration) -> Self {
        Self {
            burst: f64::from(burst),
            each,
            levels: Mutex::new(Levels {
                left: HashMap::new(),
                many: FEW,
            }),
        }
    }

    /// Takes `count`, or says after how many seconds that will be possible.
    pub fn take(&self, key: K, count: u32) -> Result<(), u32> {
        self.take_at(key, count, Instant::now())
    }

    /// The same without taking anything.
    pub fn look(&self, key: &K, count: u32) -> Result<(), u32> {
        let levels = self.levels.lock().unwrap_or_else(PoisonError::into_inner);
        self.check(self.level(levels.left.get(key), Instant::now()), count)
    }

    fn take_at(&self, key: K, count: u32, now: Instant) -> Result<(), u32> {
        let mut levels = self.levels.lock().unwrap_or_else(PoisonError::into_inner);
        let level = self.level(levels.left.get(&key), now);
        self.check(level, count)?;
        self.set(&mut levels, key, level - f64::from(count), now);
        Ok(())
    }

    /// Takes `count` for what happened already, also with a debt.
    pub fn owe(&self, key: K, count: u32) {
        self.owe_at(key, count, Instant::now());
    }

    fn owe_at(&self, key: K, count: u32, now: Instant) {
        let mut levels = self.levels.lock().unwrap_or_else(PoisonError::into_inner);
        let level = self.level(levels.left.get(&key), now);
        self.set(&mut levels, key, level - f64::from(count), now);
    }

    fn set(&self, levels: &mut Levels<K>, key: K, left: f64, now: Instant) {
        if levels.left.len() >= levels.many {
            levels
                .left
                .retain(|_, it| self.level(Some(it), now) < self.burst);
            levels.many = FEW.max(levels.left.len() * 2);
        }
        levels.left.insert(key, (left, now));
    }

    fn level(&self, known: Option<&(f64, Instant)>, now: Instant) -> f64 {
        known.map_or(self.burst, |(left, at)| {
            let back = now
                .saturating_duration_since(*at)
                .div_duration_f64(self.each);
            (left + back).min(self.burst)
        })
    }

    /// Whoever wants more at once than a bucket holds needs a full one, and has
    /// to wait longer afterwards. Otherwise they could never have it.
    fn check(&self, level: f64, count: u32) -> Result<(), u32> {
        let missing = f64::from(count).min(self.burst) - level;
        if missing <= 0.0 {
            return Ok(());
        }
        let wait = self.each.mul_f64(missing);
        Err(u32::try_from(wait.as_secs()).map_or(u32::MAX, |it| it.saturating_add(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bucket_is_emptied_and_fills_again() {
        let buckets = Buckets::new(3, Duration::from_secs(10));
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(buckets.take_at('a', 3, at(0)), Ok(()));
        assert_eq!(buckets.take_at('a', 1, at(0)), Err(11));
        assert_eq!(buckets.take_at('b', 1, at(0)), Ok(()));
        // Whoever is refused loses nothing by asking.
        assert_eq!(buckets.take_at('a', 1, at(10)), Ok(()));
        assert_eq!(buckets.take_at('a', 1, at(10)), Err(11));
        // More than ever fits: only from a full one, and with a debt.
        assert_eq!(buckets.take_at('a', 5, at(20)), Err(21));
        assert_eq!(buckets.take_at('a', 5, at(40)), Ok(()));
        assert_eq!(buckets.take_at('a', 1, at(50)), Err(21));
        // What was done already is counted whatever is left.
        buckets.owe_at('b', 4, at(100));
        assert_eq!(buckets.take_at('b', 1, at(100)), Err(21));
    }

    #[test]
    fn full_buckets_are_forgotten() {
        let buckets = Buckets::new(1, Duration::from_secs(1));
        let start = Instant::now();
        for key in 0..FEW {
            buckets.take_at(key, 1, start).unwrap();
        }
        let later = start + Duration::from_secs(2);
        buckets.take_at(FEW, 1, later).unwrap();
        assert_eq!(buckets.levels.lock().unwrap().left.len(), 1);
    }
}
