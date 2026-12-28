use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
#[cfg(any(windows, test))]
use std::time::Duration;

#[derive(Debug, Default)]
pub struct PollPressure {
    consecutive: AtomicU32,
    pub failures: AtomicU32,
    pub restart: AtomicBool,
}

impl PollPressure {
    pub fn stalled(&self) -> bool {
        self.consecutive.load(Ordering::Acquire) != 0 || self.restart.load(Ordering::Acquire)
    }

    #[cfg(any(windows, test))]
    pub(crate) fn observe(&self, failed: bool) -> Option<Duration> {
        if !failed {
            if self.consecutive.load(Ordering::Relaxed) != 0 {
                self.consecutive.store(0, Ordering::Release);
            }
            return None;
        }
        self.failures.fetch_add(1, Ordering::Relaxed);
        let previous = self.consecutive.fetch_add(1, Ordering::AcqRel);
        if previous >= 12 {
            self.restart.store(true, Ordering::Release);
        }
        Some(Duration::from_millis((50u64 << previous.min(4)).min(500)))
    }
}

#[test]
fn resource_pressure_retries_and_latches_persistent_failure() {
    let pressure = PollPressure::default();
    assert_eq!(pressure.observe(true), Some(Duration::from_millis(50)));
    assert!(pressure.stalled());
    pressure.observe(false);
    assert!(!pressure.stalled());
    for _ in 0..13 {
        assert!(pressure.observe(true).unwrap() <= Duration::from_millis(500));
    }
    pressure.observe(false);
    assert!(pressure.restart.load(Ordering::Acquire));
}
