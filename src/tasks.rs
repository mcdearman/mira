use std::sync::{
    mpsc::{channel, Receiver, Sender},
    Mutex,
};

/// Work done in the background, such as reading files, chunk generation and meshing, on
/// the threads the whole engine shares ([`Pool`](crate::ecs::Pool)): the same ones systems
/// run on, which take a frame's work first and leave a worker free for it. A resource, and
/// only a handle: every `TaskPool` hands its work to the same threads.
#[derive(Clone, Copy, Debug, Default)]
pub struct TaskPool;

impl TaskPool {
    /// A handle to the shared threads. The number is not used: how much is done at once is
    /// settled for the whole engine, not asked for by each part of it.
    pub fn new(_threads: usize) -> Self {
        Self
    }

    /// How many background jobs are done at once.
    pub fn threads(&self) -> usize {
        crate::ecs::Pool::global().background_threads()
    }

    /// Runs `work` in the background and delivers its result to `results`.
    pub fn spawn<T: Send + 'static>(
        &self,
        results: &Sender<T>,
        work: impl FnOnce() -> T + Send + 'static,
    ) {
        let results = results.clone();
        crate::ecs::Pool::global().spawn(move || {
            // The receiver is gone if the app is shutting down; nothing to do about it.
            let _ = results.send(work());
        });
    }

    /// As [`spawn`](Self::spawn), for work that takes a second or more, such as making a picture
    /// from nothing: all other work is begun before it.
    pub fn spawn_later<T: Send + 'static>(&self, results: &Sender<T>, work: impl FnOnce() -> T + Send + 'static) {
        let results = results.clone();
        crate::ecs::Pool::global().spawn_later(move || {
            let _ = results.send(work());
        });
    }

    /// As [`spawn`](Self::spawn), for work that may fail: its result, or what it panicked
    /// with, is delivered, so that whoever waits for it is never left waiting.
    pub fn spawn_fallible<T: Send + 'static>(
        &self,
        results: &Sender<Result<T, String>>,
        work: impl FnOnce() -> T + Send + 'static,
    ) {
        let results = results.clone();
        crate::ecs::Pool::global().spawn(move || {
            let _ = results.send(fallible(work));
        });
    }
}

/// What some work came to, or what it panicked with, which the log is told too.
pub fn fallible<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).map_err(|panic| {
        let why = panic
            .downcast_ref::<&str>()
            .map(|said| (*said).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "a task failed".to_owned());
        log::error!("a background task failed: {why}");
        why
    })
}

/// Both ends of a result channel, for storing in a resource.
pub struct Mailbox<T> {
    pub sender: Sender<T>,
    /// Behind a lock so that a resource holding a mailbox can be shared between threads; a
    /// receiver alone can only be moved between them.
    receiver: Mutex<Receiver<T>>,
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self {
            sender,
            receiver: Mutex::new(receiver),
        }
    }
}

impl<T> Mailbox<T> {
    fn receiver(&self) -> std::sync::MutexGuard<'_, Receiver<T>> {
        self.receiver
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A result that has arrived, if one has.
    pub fn try_recv(&self) -> Result<T, std::sync::mpsc::TryRecvError> {
        self.receiver().try_recv()
    }

    /// Waits for the next result.
    pub fn recv(&self) -> Result<T, std::sync::mpsc::RecvError> {
        self.receiver().recv()
    }

    /// Waits for the next result, for no longer than `patience`.
    pub fn recv_timeout(&self, patience: std::time::Duration) -> Result<T, std::sync::mpsc::RecvTimeoutError> {
        self.receiver().recv_timeout(patience)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task that panics is heard of, with what it said: whoever waits isn't left waiting.
    #[test]
    fn a_task_that_panics_is_heard_of() {
        let mailbox = Mailbox::<Result<u32, String>>::default();
        TaskPool.spawn_fallible(&mailbox.sender, || -> u32 { panic!("boom") });
        TaskPool.spawn_fallible(&mailbox.sender, || 7);
        let mut heard = Vec::new();
        for _ in 0..2 {
            heard.push(mailbox.recv_timeout(std::time::Duration::from_secs(10)).expect("not left waiting"));
        }
        assert!(heard.contains(&Ok(7)), "{heard:?}");
        assert!(heard.iter().any(|done| done.as_ref().is_err_and(|why| why.contains("boom"))), "{heard:?}");
    }
}
