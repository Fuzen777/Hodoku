//! Pausing and resuming archive extractions cleanly between chunks or child process polls.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::cancel::CancelToken;

/// Shared pause flag with a condvar so paused worker threads sleep without spinning.
#[derive(Debug, Clone, Default)]
pub struct PauseToken(Arc<PauseState>);

#[derive(Debug, Default)]
struct PauseState {
    paused: AtomicBool,
    lock: Mutex<bool>,
    changed: Condvar,
}

impl PauseToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pause(&self) {
        let mut guard = self
            .0
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = true;
        self.0.paused.store(true, Ordering::SeqCst);
        self.0.changed.notify_all();
    }

    pub fn resume(&self) {
        let mut guard = self
            .0
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = false;
        self.0.paused.store(false, Ordering::SeqCst);
        self.0.changed.notify_all();
    }

    pub fn is_paused(&self) -> bool {
        self.0.paused.load(Ordering::SeqCst)
    }

    /// Blocks while paused. Returns `false` promptly if `cancel` is triggered, or `true` once resumed.
    pub fn wait_if_paused(&self, cancel: &CancelToken) -> bool {
        if cancel.is_cancelled() {
            return false;
        }
        if !self.is_paused() {
            return true;
        }
        let mut guard = self
            .0
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while *guard {
            if cancel.is_cancelled() {
                return false;
            }
            let (next_guard, _) = self
                .0
                .changed
                .wait_timeout(guard, Duration::from_millis(50))
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard = next_guard;
        }
        !cancel.is_cancelled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Instant;

    #[test]
    fn wait_if_paused_blocks_until_resumed() {
        let pause = PauseToken::new();
        let cancel = CancelToken::new();
        pause.pause();

        let resumer = pause.clone();
        let started = Instant::now();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(80));
            resumer.resume();
        });

        assert!(pause.wait_if_paused(&cancel));
        assert!(started.elapsed() >= Duration::from_millis(60));
    }

    #[test]
    fn wait_if_paused_exits_false_on_cancel() {
        let pause = PauseToken::new();
        let cancel = CancelToken::new();
        pause.pause();

        let canceller = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(60));
            canceller.cancel();
        });

        assert!(!pause.wait_if_paused(&cancel));
    }
}
