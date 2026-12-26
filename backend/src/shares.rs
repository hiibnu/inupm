//! That nobody takes all of something that everyone needs.

use std::{
    collections::HashMap,
    hash::Hash,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::Duration,
};

use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::timeout,
};

use crate::{Error, Result};

/// The same number of places for each key. One that nobody uses takes no
/// memory.
pub struct Shares<K> {
    places: usize,
    taken: Mutex<HashMap<K, Weak<Semaphore>>>,
}

impl<K: Eq + Hash> Shares<K> {
    pub fn new(places: usize) -> Self {
        Self {
            places,
            taken: Mutex::default(),
        }
    }

    /// Waits for a place, first come, first served.
    pub async fn wait(&self, key: K, at_most: Duration) -> Result<OwnedSemaphorePermit> {
        let place = timeout(at_most, self.of(key).acquire_owned()).await;
        place
            .ok()
            .and_then(Result::ok)
            .ok_or(Error::Busy("too many wait for the same"))
    }

    pub fn take(&self, key: K) -> Result<OwnedSemaphorePermit> {
        let place = self.of(key).try_acquire_owned();
        place.map_err(|_| Error::Busy("someone has too much of the same"))
    }

    fn of(&self, key: K) -> Arc<Semaphore> {
        let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = taken.get(&key).and_then(Weak::upgrade) {
            return known;
        }
        // Whoever has or waits for a place keeps the semaphore alive.
        taken.retain(|_, it| it.strong_count() > 0);
        let new = Arc::new(Semaphore::new(self.places));
        taken.insert(key, Arc::downgrade(&new));
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_share_is_given_back_and_forgotten() {
        let shares = Shares::new(1);
        let first = shares.take('a').unwrap();
        assert!(shares.take('a').is_err());
        let late = shares.wait('a', Duration::from_millis(1)).await;
        assert!(late.is_err());
        let other = shares.take('b').unwrap();
        drop(first);
        drop(other);
        let again = shares.wait('a', Duration::from_secs(1)).await.unwrap();
        assert!(shares.take('a').is_err());
        assert_eq!(shares.taken.lock().unwrap().len(), 1);
        drop(again);
    }
}
