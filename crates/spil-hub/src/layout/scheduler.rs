//! One worker per busy button, shared across surfaces. The lock protects only
//! admission and handoff; job factories, futures and discarded jobs run outside it.
use std::collections::{HashMap, VecDeque};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use spil_model::{button::PressPolicy, id::ButtonId};
use tokio::sync::watch;

const MAX_PENDING: usize = 16;
const MAX_ACTIVE: usize = 256;

type Job = Box<dyn FnOnce(Cancellation) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send>;
type Buttons = Mutex<HashMap<ButtonId, Slot>>;

#[derive(Clone, Default)]
pub(crate) struct Scheduler(Arc<Buttons>);

impl std::fmt::Debug for Scheduler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scheduler").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Slot {
    // Dropping the sole receiver also signals cancellation on hub shutdown.
    running: Option<watch::Receiver<()>>,
    pending: VecDeque<Job>,
}

impl Slot {
    fn begin(&mut self) -> Cancellation {
        let (signal, running) = watch::channel(());
        self.running = Some(running);
        Cancellation(signal)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Submission {
    Started,
    Queued,
    Ignored,
    Cancelled,
    Full,
}

/// Check before each step. Once an action is accepted, await its terminal
/// result before checking again; never race the action against cancellation.
#[derive(Debug)]
pub(crate) struct Cancellation(watch::Sender<()>);

impl Cancellation {
    pub(crate) fn cancelled(&self) -> bool {
        self.0.is_closed()
    }

    pub(crate) async fn delay(&self, duration: Duration) -> bool {
        tokio::select! {
            _ = self.0.closed() => false,
            _ = tokio::time::sleep(duration) => !self.cancelled(),
        }
    }
}

impl Scheduler {
    /// An idle button always starts. A busy restart replaces the queue and
    /// returns `Queued` until the previous job reaches a step boundary.
    pub(crate) fn submit<Fut>(
        &self,
        id: ButtonId,
        policy: PressPolicy,
        job: impl FnOnce(Cancellation) -> Fut + Send + 'static,
    ) -> Submission
    where
        Fut: Future<Output = ()> + Send + 'static,
    {
        let job: Job = Box::new(move |cancel| Box::pin(job(cancel)));
        // Captures can re-enter the scheduler on drop. Declare these before
        // the guard so even early returns release the lock first.
        let _discarded;
        let mut buttons = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = buttons.get_mut(&id) {
            match policy {
                PressPolicy::Ignore => return Submission::Ignored,
                PressPolicy::Queue if slot.pending.len() >= MAX_PENDING => return Submission::Full,
                PressPolicy::Queue => {}
                PressPolicy::Restart | PressPolicy::Cancel => {
                    slot.running = None;
                    _discarded = std::mem::take(&mut slot.pending);
                    if policy == PressPolicy::Cancel {
                        return Submission::Cancelled;
                    }
                }
            }
            slot.pending.push_back(job);
            return Submission::Queued;
        }
        if buttons.len() >= MAX_ACTIVE {
            return Submission::Full;
        }
        let mut slot = Slot::default();
        let cancel = slot.begin();
        buttons.insert(id.clone(), slot);
        drop(buttons);

        let worker = Worker {
            id,
            buttons: Arc::downgrade(&self.0),
        };
        tokio::spawn(worker.run(job, cancel));
        Submission::Started
    }
}

struct Worker {
    id: ButtonId,
    buttons: Weak<Buttons>,
}

impl Worker {
    async fn run(mut self, mut job: Job, mut cancel: Cancellation) {
        loop {
            if !cancel.cancelled() {
                job(cancel).await;
            }
            let Some(next) = self.next() else { return };
            (job, cancel) = next;
        }
    }

    fn next(&mut self) -> Option<(Job, Cancellation)> {
        let scheduler = self.buttons.upgrade()?;
        let mut buttons = scheduler.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = buttons.get_mut(&self.id)?;
        if let Some(job) = slot.pending.pop_front() {
            return Some((job, slot.begin()));
        }
        // Retire atomically with the empty check. Disarm Drop before a new
        // worker can claim the same id.
        buttons.remove(&self.id);
        self.buttons = Weak::new();
        None
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // A panic or runtime teardown must not leave the button busy forever.
        if let Some(scheduler) = self.buttons.upgrade() {
            let _abandoned = scheduler
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&self.id);
        }
    }
}

#[cfg(test)]
#[path = "scheduler/tests.rs"]
mod tests;
