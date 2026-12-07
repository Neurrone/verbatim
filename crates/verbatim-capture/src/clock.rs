//! The recording's clock: the high-resolution counter, which every process
//! reads alike, so that whatever drives the run gives its times on it.

use serde::Serialize;
use verbatim_world::format::WorldTime;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// The clock, from the recording's start.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Clock {
    /// The counter at the recording's start.
    pub origin: i64,
    /// Its counts a second.
    pub frequency: i64,
}

impl Clock {
    /// A clock that starts now.
    #[must_use]
    pub fn start() -> Self {
        let mut frequency = 0;
        // SAFETY: a local out-parameter; it never fails on Windows 11.
        let _ = unsafe { QueryPerformanceFrequency(&raw mut frequency) };
        Self {
            origin: counter(),
            frequency,
        }
    }

    /// The time.
    #[must_use]
    pub fn now(&self) -> WorldTime {
        let counted = i128::from(counter().saturating_sub(self.origin));
        let microseconds = (counted.saturating_mul(1_000_000))
            .checked_div(i128::from(self.frequency))
            .and_then(|microseconds| u64::try_from(microseconds).ok());
        WorldTime(microseconds.unwrap_or(0))
    }
}

fn counter() -> i64 {
    let mut counter = 0;
    // SAFETY: a local out-parameter; it never fails on Windows 11.
    let _ = unsafe { QueryPerformanceCounter(&raw mut counter) };
    counter
}
