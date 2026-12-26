//! The tasks that outlive a request.

use std::{
    mem,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use tokio::{
    task::{AbortHandle, JoinError, JoinSet},
    time::timeout,
};

/// Owns every task of the server, so that none is lost and none is cut off
/// when it stops.
#[derive(Default)]
pub struct Running(Mutex<JoinSet<()>>);

impl Running {
    pub fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) -> AbortHandle {
        let mut tasks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(ended) = tasks.try_join_next() {
            report(ended);
        }
        tasks.spawn(task)
    }

    /// Waits for all of them, and ends whatever takes longer.
    pub async fn finish(&self, at_most: Duration) {
        let mut tasks = mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
        let all = async {
            while let Some(ended) = tasks.join_next().await {
                report(ended);
            }
        };
        if timeout(at_most, all).await.is_err() {
            tracing::warn!(left = tasks.len(), "some tasks did not end in time");
            tasks.shutdown().await;
        }
    }
}

fn report(ended: Result<(), JoinError>) {
    if let Err(error) = ended {
        // Without the message of the panic, which may quote anything.
        tracing::error!(panicked = error.is_panic(), "a task broke");
    }
}
