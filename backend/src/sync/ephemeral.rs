//! Who is there and who writes. Nothing of it has a number, and nothing of it
//! is ever written down: it is gone together with the sender that owns it.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    time::Duration,
};

use inupm_protocol::{Lane, MemberId, ServerFrame};
use tokio::time::Instant;

use crate::chat::Talk;

/// How long someone still counts as there after their last connection ended.
/// Networks change, and applications load again.
const GRACE: Duration = Duration::from_secs(30);
/// How long changes are gathered before anyone hears of them.
const GATHERING: Duration = Duration::from_secs(1);
/// Lanes whose people are kept in memory.
const TALKS: usize = 1_000;

/// Who is in the places where someone writes, as of the last pass.
#[derive(Default)]
pub struct Talks(HashMap<Lane, Talk>);

impl Talks {
    /// After any change of the workspace, because it may be one of rights.
    pub fn forget(&mut self) {
        self.0.clear();
    }

    pub fn get(&self, lane: Lane) -> Option<&Talk> {
        self.0.get(&lane)
    }

    pub fn keep(&mut self, lane: Lane, talk: Talk) {
        if self.0.len() >= TALKS {
            self.0.clear();
        }
        self.0.insert(lane, talk);
    }
}

/// Who has the application open.
#[derive(Default)]
pub struct Presence {
    /// With the moment when the last connection ended, if none is left.
    there: BTreeMap<MemberId, Option<Instant>>,
    /// What everyone heard.
    told: BTreeSet<MemberId>,
    /// When the next change is told.
    due: Option<Instant>,
}

/// Who came and who left.
pub struct Changes {
    came: Vec<MemberId>,
    left: Vec<MemberId>,
}

impl Presence {
    /// `open` are the readers of all connections.
    pub fn look(&mut self, open: &BTreeSet<MemberId>, now: Instant) {
        for (member, since) in &mut self.there {
            if !open.contains(member) {
                since.get_or_insert(now);
            }
        }
        for member in open {
            self.there.insert(*member, None);
        }
        self.plan(now);
    }

    /// Everyone who counts as there, or did not work here any more by now.
    pub fn people(&self) -> impl Iterator<Item = MemberId> {
        self.there.keys().copied()
    }

    /// Whoever does not work here any more is gone at once.
    pub fn retain(&mut self, is_active: impl Fn(MemberId) -> bool, now: Instant) {
        self.there.retain(|member, _| is_active(*member));
        self.plan(now);
    }

    fn is_there(since: Option<Instant>, now: Instant) -> bool {
        since.is_none_or(|it| now < it + GRACE)
    }

    fn plan(&mut self, now: Instant) {
        let there = |member: &MemberId| {
            let since = self.there.get(member);
            since.is_some_and(|it| Self::is_there(*it, now))
        };
        let is_changed = self.told.iter().any(|it| !there(it))
            || self
                .there
                .keys()
                .any(|it| there(it) && !self.told.contains(it));
        if is_changed {
            let soon = now + GATHERING;
            self.due = Some(self.due.map_or(soon, |it| it.min(soon)));
        } else {
            let ends = self.there.values().flatten().map(|it| *it + GRACE);
            self.due = ends.min();
        }
    }

    /// When [`Self::changes`] has to be asked again.
    pub fn due(&self) -> Option<Instant> {
        self.due
    }

    /// What changed since the last time.
    pub fn changes(&mut self, now: Instant) -> Option<Changes> {
        self.there.retain(|_, since| Self::is_there(*since, now));
        let there: BTreeSet<_> = self.there.keys().copied().collect();
        let came = there.difference(&self.told).copied().collect::<Vec<_>>();
        let left = self.told.difference(&there).copied().collect::<Vec<_>>();
        self.told = there;
        self.due = None;
        self.plan(now);
        (!came.is_empty() || !left.is_empty()).then_some(Changes { came, left })
    }

    /// For someone who knows nothing yet.
    pub fn whole(&self, now: Instant) -> ServerFrame {
        let there = self.there.iter();
        let there = there.filter(|(_, since)| Self::is_there(**since, now));
        ServerFrame::Presence {
            is_whole: true,
            came: there.map(|(member, _)| *member).collect(),
            left: Vec::new(),
        }
    }
}

impl From<Changes> for ServerFrame {
    fn from(Changes { came, left }: Changes) -> Self {
        Self::Presence {
            is_whole: false,
            came,
            left,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_is_there_until_a_while_after_their_last_connection() {
        let [rani, dewi] = [1_u64, 2].map(|it| MemberId::new(it).unwrap());
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut presence = Presence::default();
        let mut look = |open: &[MemberId], millis| {
            presence.look(&open.iter().copied().collect(), at(millis));
            let due = presence.due();
            let changes = due.filter(|it| *it <= at(millis));
            let changes = changes.and_then(|_| presence.changes(at(millis)));
            changes.map(|it| (it.came, it.left))
        };
        // Told together after a second, and only once.
        assert_eq!(look(&[rani], 0), None);
        assert_eq!(look(&[rani, dewi], 500), None);
        let both = (vec![rani, dewi], vec![]);
        assert_eq!(look(&[rani, dewi], 1_000), Some(both));
        assert_eq!(look(&[rani, dewi], 5_000), None);
        // Away for less than the grace: nobody hears of it.
        assert_eq!(look(&[rani], 10_000), None);
        assert_eq!(look(&[rani, dewi], 39_000), None);
        assert_eq!(look(&[rani, dewi], 100_000), None);
        // Of two devices only the last one counts.
        assert_eq!(look(&[rani], 200_000), None);
        assert_eq!(look(&[rani], 229_999), None);
        assert_eq!(look(&[rani], 230_000), Some((vec![], vec![dewi])));
        assert_eq!(look(&[rani], 300_000), None);
    }

    #[test]
    fn whoever_does_not_work_here_any_more_is_gone_at_once() {
        let [rani, dewi] = [1_u64, 2].map(|it| MemberId::new(it).unwrap());
        let now = Instant::now();
        let mut presence = Presence::default();
        presence.look(&[rani, dewi].into(), now);
        assert!(presence.changes(now).is_some());
        presence.retain(|it| it == rani, now);
        assert_eq!(presence.due(), Some(now + GATHERING));
        let changes = presence.changes(now + GATHERING).unwrap();
        assert_eq!((changes.came, changes.left), (vec![], vec![dewi]));
    }
}
