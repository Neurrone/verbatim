//! Core's thread as its busy stamp shows it (ADR 0010, "The guardian"), and
//! the one limit it is judged by: the Core activity limit, how long Core's
//! thread may take over one turn at most. The guardian judges a stuck turn by
//! it, and the keyboard hook passes keys while a turn has run past it
//! (`books/dev/src/explanation/design/containment.md`, "Keys around a stuck
//! Core"), so both read this one value; the replay of a recording judges the
//! hook's recorded reads by it too.

use std::num::NonZeroU64;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The Core activity limit: a turn of Core's thread longer than it is a
/// defect, judged by the guardian and passed around by the hook; a turn
/// measured over it is reported as a budget overrun, never given a longer
/// limit.
pub const CORE_ACTIVITY_LIMIT: Duration = Duration::from_secs(1);

/// Core's thread, as one read of its busy stamp gives it. The stamp itself
/// stays an integer on the shared page, 0 while the thread waits, since
/// shared memory must be valid for any bits and be written in one store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreThread {
    /// Waiting for its next wake.
    Waiting,
    /// In a turn since the performance counter read `since`.
    Busy {
        /// The counter as the thread's wait returned.
        since: NonZeroU64,
    },
}

impl CoreThread {
    /// What a busy stamp's value `stamp` says.
    #[must_use]
    pub const fn of_stamp(stamp: u64) -> Self {
        match NonZeroU64::new(stamp) {
            Some(since) => Self::Busy { since },
            None => Self::Waiting,
        }
    }

    /// How long the thread has been in its turn when the counter reads
    /// `counter`, at `frequency` counts a second: none while it waits, and
    /// nothing for a counter read before the stamp was written.
    #[must_use]
    pub fn busy_for(self, counter: u64, frequency: NonZeroU64) -> Option<Duration> {
        match self {
            Self::Waiting => None,
            Self::Busy { since } => {
                let counts = u128::from(counter.saturating_sub(since.get()));
                let micros =
                    counts.saturating_mul(1_000_000) / std::num::NonZeroU128::from(frequency);
                Some(Duration::from_micros(
                    u64::try_from(micros).unwrap_or(u64::MAX),
                ))
            }
        }
    }
}

/// Whether Core's thread is keeping up, as the hook judges it for one key:
/// an input of that key's decision, never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreResponsiveness {
    /// Waiting, or in a turn no longer than the Core activity limit.
    Responsive,
    /// In a turn past the Core activity limit.
    Unresponsive,
}

/// What the hook read of Core's thread for one key, as its record holds
/// it: the busy stamp, and, only for a busy one, the performance counter
/// it was compared with. The replay judges a recorded key from this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CoreReading {
    /// The stamp said waiting, and the counter was not read.
    Waiting,
    /// The stamp said busy since `since`, and the counter read `counter`.
    Busy {
        /// The stamp.
        since: NonZeroU64,
        /// The counter.
        counter: u64,
    },
}

impl CoreReading {
    /// Reads Core's thread as `thread` shows it, reading the counter
    /// through `counter` only while the thread is busy.
    #[must_use]
    pub fn of(thread: CoreThread, counter: impl FnOnce() -> u64) -> Self {
        match thread {
            CoreThread::Waiting => Self::Waiting,
            CoreThread::Busy { since } => Self::Busy {
                since,
                counter: counter(),
            },
        }
    }

    /// Whether the thread is keeping up, at `frequency` counts a second:
    /// unresponsive once its turn has run past [`CORE_ACTIVITY_LIMIT`].
    #[must_use]
    pub fn responsiveness(self, frequency: NonZeroU64) -> CoreResponsiveness {
        let busy_for = match self {
            Self::Waiting => None,
            Self::Busy { since, counter } => {
                CoreThread::Busy { since }.busy_for(counter, frequency)
            }
        };
        if busy_for.is_some_and(|busy| busy > CORE_ACTIVITY_LIMIT) {
            CoreResponsiveness::Unresponsive
        } else {
            CoreResponsiveness::Responsive
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREQUENCY: NonZeroU64 = NonZeroU64::new(10_000_000).unwrap();

    fn busy(since: u64, counter: u64) -> CoreReading {
        CoreReading::Busy {
            since: NonZeroU64::new(since).unwrap(),
            counter,
        }
    }

    /// A stamp of 0 is waiting, any other a turn from it.
    #[test]
    fn a_stamp_reads_as_waiting_or_busy() {
        assert_eq!(CoreThread::of_stamp(0), CoreThread::Waiting);
        assert_eq!(
            CoreThread::of_stamp(7),
            CoreThread::Busy {
                since: NonZeroU64::new(7).unwrap()
            }
        );
    }

    /// The counter is read only for a busy thread.
    #[test]
    fn the_counter_is_read_only_while_busy() {
        let reading = CoreReading::of(CoreThread::Waiting, || unreachable!("not read"));
        assert_eq!(reading, CoreReading::Waiting);
        assert_eq!(CoreReading::of(CoreThread::of_stamp(5), || 9), busy(5, 9));
    }

    /// Core is unresponsive only past the limit: exactly 1 second is
    /// still responsive, a counter before the stamp is too.
    #[test]
    fn core_is_unresponsive_only_past_the_limit() {
        let second = FREQUENCY.get();
        assert_eq!(
            CoreReading::Waiting.responsiveness(FREQUENCY),
            CoreResponsiveness::Responsive
        );
        assert_eq!(
            busy(100, 100 + second).responsiveness(FREQUENCY),
            CoreResponsiveness::Responsive
        );
        assert_eq!(
            busy(100, 110 + second).responsiveness(FREQUENCY),
            CoreResponsiveness::Unresponsive
        );
        assert_eq!(
            busy(100, 50).responsiveness(FREQUENCY),
            CoreResponsiveness::Responsive
        );
    }

    /// A reading is written and read back as itself.
    #[test]
    fn a_reading_round_trips() {
        assert_eq!(
            serde_json::to_string(&CoreReading::Waiting).unwrap(),
            r#""waiting""#
        );
        let text = serde_json::to_string(&busy(3, 4)).unwrap();
        assert_eq!(text, r#"{"busy":{"since":3,"counter":4}}"#);
        assert_eq!(
            serde_json::from_str::<CoreReading>(&text).unwrap(),
            busy(3, 4)
        );
    }

    /// A reading with a field it does not hold is refused, not read as
    /// the reading without it.
    #[test]
    fn a_reading_with_an_unknown_field_is_refused() {
        assert!(
            serde_json::from_str::<CoreReading>(r#"{"busy":{"since":3,"counter":4,"x":1}}"#)
                .is_err()
        );
    }
}
