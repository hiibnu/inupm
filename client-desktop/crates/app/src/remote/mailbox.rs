//! A bounded queue from threads that may wait to the interface, which may not.

use std::{
    collections::VecDeque,
    future::poll_fn,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    task::{Poll, Waker},
};

struct Queue<T> {
    waiting: VecDeque<T>,
    most: usize,
    senders: usize,
    is_closed: bool,
    waker: Option<Waker>,
}

struct Shared<T> {
    queue: Mutex<Queue<T>>,
    room: Condvar,
}

pub struct Sender<T>(Arc<Shared<T>>);
pub struct Receiver<T>(Arc<Shared<T>>);

pub fn mailbox<T>(most: usize) -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(Shared {
        queue: Mutex::new(Queue {
            waiting: VecDeque::new(),
            most,
            senders: 1,
            is_closed: false,
            waker: None,
        }),
        room: Condvar::new(),
    });
    (Sender(shared.clone()), Receiver(shared))
}

impl<T> Shared<T> {
    fn queue(&self) -> MutexGuard<'_, Queue<T>> {
        // Nobody can panic halfway through a change of it.
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T> Sender<T> {
    /// Waits until there is room. False if nobody listens any more.
    pub fn send(&self, item: T) -> bool {
        let queue = self.0.queue();
        let is_full = |it: &mut Queue<T>| it.waiting.len() >= it.most && !it.is_closed;
        let queue = self.0.room.wait_while(queue, is_full);
        let mut queue = queue.unwrap_or_else(PoisonError::into_inner);
        if queue.is_closed {
            return false;
        }
        queue.waiting.push_back(item);
        let waker = queue.waker.take();
        drop(queue);
        if let Some(waker) = waker {
            waker.wake();
        }
        true
    }
}

impl<T> Sender<T> {
    /// Whether anyone still listens.
    pub fn is_heard(&self) -> bool {
        !self.0.queue().is_closed
    }
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        self.0.queue().senders += 1;
        Self(self.0.clone())
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let mut queue = self.0.queue();
        queue.senders -= 1;
        let waker = queue.waker.take().filter(|_| queue.senders == 0);
        drop(queue);
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Receiver<T> {
    /// `None` once every sender is gone.
    pub async fn next(&mut self) -> Option<T> {
        poll_fn(|cx| {
            let mut queue = self.0.queue();
            if let Some(item) = queue.waiting.pop_front() {
                drop(queue);
                self.0.room.notify_one();
                return Poll::Ready(Some(item));
            }
            if queue.senders == 0 {
                return Poll::Ready(None);
            }
            queue.waker = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        self.0.queue().is_closed = true;
        self.0.room.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        pin::pin,
        sync::mpsc,
        task::{Context, Wake},
        thread,
        time::Duration,
    };

    struct Unpark(thread::Thread);

    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    fn wait<T>(future: impl Future<Output = T>) -> T {
        let waker = Arc::new(Unpark(thread::current())).into();
        let mut future = pin!(future);
        loop {
            if let Poll::Ready(it) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
                return it;
            }
            thread::park();
        }
    }

    #[test]
    fn everything_arrives_in_order_and_the_end_is_noticed() {
        let (sender, mut receiver) = mailbox(2);
        let sending = thread::spawn(move || (0..500).all(|number| sender.send(number)));
        let all: Vec<_> = std::iter::from_fn(|| wait(receiver.next())).collect();
        assert!(all.into_iter().eq(0..500));
        assert!(sending.join().unwrap());
    }

    #[test]
    fn a_full_queue_holds_the_sender_until_nobody_listens() {
        let (sender, receiver) = mailbox(1);
        assert!(sender.send(1));
        let (done, is_done) = mpsc::channel();
        let sending = thread::spawn(move || done.send(sender.send(2)));
        assert!(is_done.recv_timeout(Duration::from_millis(50)).is_err());
        drop(receiver);
        assert_eq!(is_done.recv(), Ok(false));
        sending.join().unwrap().unwrap();
    }
}
