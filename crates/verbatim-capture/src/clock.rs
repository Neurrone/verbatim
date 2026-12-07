//! The recording's clock: the high-resolution counter, which every process
//! reads alike, so that whatever drives the run gives its times on it.

use std::fmt;
use std::num::{NonZeroU64, NonZeroU128};

use serde::{Deserialize, Serialize};
use verbatim_process::child::end_without_detach;
use verbatim_process::report_error;
use verbatim_world::format::WorldTime;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// Why the clock gives no time.
#[derive(Debug, PartialEq, Eq)]
pub enum ClockFault {
    /// Reading the counter's frequency failed.
    Frequency(String),
    /// The counter's frequency is 0.
    NoFrequency,
    /// Reading the counter failed.
    Counter(String),
    /// The counter read less than at the recording's start.
    RanBack,
    /// The time is past what a world's time holds.
    TooLate,
}

impl fmt::Display for ClockFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Frequency(error) => write!(f, "the counter's frequency: {error}"),
            Self::NoFrequency => write!(f, "the counter's frequency is 0"),
            Self::Counter(error) => write!(f, "the counter: {error}"),
            Self::RanBack => write!(f, "the counter ran back past the recording's start"),
            Self::TooLate => write!(f, "the time is past what a world holds"),
        }
    }
}

/// The clock, from the recording's start, as the recorder's `ready` line
/// gives it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Clock {
    /// The counter at the recording's start.
    origin: i64,
    /// Its counts a second.
    frequency: NonZeroU64,
}

impl Clock {
    /// A clock that starts now.
    ///
    /// # Errors
    ///
    /// When the counter or its frequency cannot be read, or the frequency is
    /// 0, which Windows documents never happens.
    pub fn start() -> Result<Self, ClockFault> {
        let frequency = u64::try_from(frequency()?).ok().and_then(NonZeroU64::new);
        Ok(Self {
            origin: counter()?,
            frequency: frequency.ok_or(ClockFault::NoFrequency)?,
        })
    }

    /// The counter's counts a second.
    #[must_use]
    pub const fn frequency(&self) -> NonZeroU64 {
        self.frequency
    }

    /// The time. The counter never runs back and never fails, as Windows
    /// documents; where it does, the recording cannot be timed, and the
    /// recorder reports it and ends unrecorded, as it does when an
    /// application does not answer at the end.
    #[must_use]
    pub fn now(&self) -> WorldTime {
        match counter().and_then(|counter| self.at(counter)) {
            Ok(t) => t,
            Err(fault) => {
                report_error!("not recorded: the clock: {fault}");
                end_without_detach(1)
            }
        }
    }

    /// The time when the counter reads `read`.
    ///
    /// # Errors
    ///
    /// The counter reads before the recording's start, or past the time a
    /// world holds.
    #[expect(
        clippy::map_err_ignore,
        reason = "a failed integer conversion says only that the count is out of range, which \
                  the fault names"
    )]
    pub fn at(&self, read: i64) -> Result<WorldTime, ClockFault> {
        let since = read.checked_sub(self.origin).ok_or(ClockFault::RanBack)?;
        let counted = u128::try_from(since).map_err(|_| ClockFault::RanBack)?;
        // A count below 2 to the 64th times a million cannot overflow.
        let microseconds = counted.saturating_mul(1_000_000) / NonZeroU128::from(self.frequency);
        u64::try_from(microseconds)
            .map(WorldTime)
            .map_err(|_| ClockFault::TooLate)
    }
}

fn frequency() -> Result<i64, ClockFault> {
    let mut frequency = 0;
    // SAFETY: a local out-parameter.
    unsafe { QueryPerformanceFrequency(&raw mut frequency) }
        .map_err(|error| ClockFault::Frequency(error.to_string()))?;
    Ok(frequency)
}

fn counter() -> Result<i64, ClockFault> {
    let mut counter = 0;
    // SAFETY: a local out-parameter.
    unsafe { QueryPerformanceCounter(&raw mut counter) }
        .map_err(|error| ClockFault::Counter(error.to_string()))?;
    Ok(counter)
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use verbatim_world::format::WorldTime;

    use super::{Clock, ClockFault};

    fn clock() -> Clock {
        Clock {
            origin: 1_000,
            frequency: NonZeroU64::new(10_000_000).expect("not 0"),
        }
    }

    #[test]
    fn a_count_since_the_start_is_its_microseconds() {
        assert_eq!(clock().at(1_000), Ok(WorldTime(0)));
        assert_eq!(clock().at(1_025), Ok(WorldTime(2)));
        assert_eq!(clock().at(11_001_000), Ok(WorldTime(1_100_000)));
    }

    #[test]
    fn a_counter_before_the_start_is_a_fault() {
        assert_eq!(clock().at(999), Err(ClockFault::RanBack));
        assert_eq!(clock().at(i64::MIN), Err(ClockFault::RanBack));
    }

    #[test]
    fn a_time_past_what_a_world_holds_is_a_fault() {
        // A counter of one count a second reaches past `u64::MAX`
        // microseconds after about 584,942 years.
        let slow = Clock {
            origin: 0,
            frequency: NonZeroU64::new(1).expect("not 0"),
        };
        assert_eq!(
            slow.at(18_446_744_073_709),
            Ok(WorldTime(18_446_744_073_709_000_000))
        );
        assert_eq!(slow.at(18_446_744_073_710), Err(ClockFault::TooLate));
    }
}
