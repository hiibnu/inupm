//! How long to wait before something is tried again.

use std::time::Duration;

const LONGEST: Duration = Duration::from_secs(30);

/// Grows with every failure and begins anew after a success.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pauses {
    failures: u32,
}

impl Pauses {
    pub fn is_first(self) -> bool {
        self.failures == 0
    }

    pub fn reset(&mut self) {
        self.failures = 0;
    }

    /// 1, 2, 4, 8, 16, and then always 30 seconds, each shortened by a random
    /// part of up to a half. Otherwise everyone would return in the same moment
    /// after the server restarted.
    pub fn next(&mut self, random: u32) -> Duration {
        let whole = Duration::from_secs(1 << self.failures.min(5)).min(LONGEST);
        self.failures = self.failures.saturating_add(1);
        whole.mul_f64(1. - f64::from(random) / f64::from(u32::MAX) / 2.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_grow_and_are_never_shorter_than_a_half() {
        let mut pauses = Pauses::default();
        let longest: Vec<_> = (0..8).map(|_| pauses.next(0).as_secs()).collect();
        assert_eq!(longest, [1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(pauses.next(u32::MAX), Duration::from_secs(15));
        pauses.reset();
        assert!(pauses.is_first());
        assert_eq!(pauses.next(u32::MAX), Duration::from_millis(500));
    }
}
