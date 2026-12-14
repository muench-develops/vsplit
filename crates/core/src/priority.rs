//! Scheduling priority of the separation threads, so a long run leaves the machine usable.

use std::thread::{self, JoinHandle};

use serde::Deserialize;
use thread_priority::{ThreadPriority, get_current_thread_priority, set_current_thread_priority};

/// Priority of the threads of a separation, below normal unless asked otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    #[default]
    BelowNormal,
    Normal,
}

impl Priority {
    /// Lowers the calling thread to `self` until the returned guard drops. Failing to
    /// change the priority is not worth failing a separation, so it leaves it as it is.
    // shortcut: unprivileged Linux threads cannot raise their priority again, so a job worker stays lowered after a below-normal job; run each job on its own thread if that matters.
    pub(crate) fn lower_current_thread(self) -> Option<Restore> {
        if self == Self::Normal {
            return None;
        }
        let previous = get_current_thread_priority().ok()?;
        // 20..=39 is below normal on Windows and a niceness of about 7 on Linux.
        let below_normal = ThreadPriority::Crossplatform(30u8.try_into().ok()?);
        set_current_thread_priority(below_normal).ok()?;
        Some(Restore(previous))
    }
}

pub(crate) struct Restore(ThreadPriority);

impl Drop for Restore {
    fn drop(&mut self) {
        let _ = set_current_thread_priority(self.0);
    }
}

/// Spawns the inference threads of ONNX Runtime at a [`Priority`].
pub(crate) struct Threads(pub Priority);

impl ort::environment::ThreadManager for Threads {
    type Thread = JoinHandle<()>;

    fn create(&self, work: impl FnOnce() + Send + 'static) -> ort::Result<Self::Thread> {
        let priority = self.0;
        Ok(thread::spawn(move || {
            let _lowered = priority.lower_current_thread();
            work();
        }))
    }

    fn join(thread: Self::Thread) -> ort::Result<()> {
        let _ = thread.join();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use ort::environment::ThreadManager;

    use super::*;

    #[test]
    fn runtime_threads_run_below_normal() {
        let normal = get_current_thread_priority().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();

        let thread = Threads(Priority::BelowNormal)
            .create(move || tx.send(get_current_thread_priority().unwrap()).unwrap())
            .unwrap();
        Threads::join(thread).unwrap();

        assert_ne!(rx.recv().unwrap(), normal);
    }
}
