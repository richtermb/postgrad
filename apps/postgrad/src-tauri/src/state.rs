use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use postgrad_core::Postgrad;

/// Shared between the commands, the tray, the shake listener and captures.
#[derive(Clone)]
pub struct AppState {
    pub core: Postgrad,
    /// True while the shake listener is watching the cursor.
    pub listening: Arc<AtomicBool>,
    /// True while a capture is being taken: one at a time.
    pub capturing: Arc<AtomicBool>,
}

impl AppState {
    pub fn new(core: Postgrad) -> Self {
        Self {
            core,
            listening: Arc::new(AtomicBool::new(false)),
            capturing: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_listening(&self) -> bool {
        self.listening.load(Ordering::Relaxed)
    }

    pub fn is_capturing(&self) -> bool {
        self.capturing.load(Ordering::Relaxed)
    }

    /// Claims the single capture slot; `None` when a capture is under way.
    /// The slot is released when the guard is dropped.
    pub fn begin_capture(&self) -> Option<CaptureGuard> {
        self.capturing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| CaptureGuard(self.capturing.clone()))
    }
}

pub struct CaptureGuard(Arc<AtomicBool>);

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_capture_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(crate::testutil::open_core(dir.path()));

        let first = state.begin_capture();
        assert!(first.is_some());
        assert!(state.is_capturing());
        assert!(state.begin_capture().is_none());
        drop(first);
        assert!(!state.is_capturing());
        assert!(state.begin_capture().is_some());
    }
}
