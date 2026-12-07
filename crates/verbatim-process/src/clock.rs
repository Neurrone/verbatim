//! The clock every Verbatim process stamps the times it compares across
//! processes with: a key's press in the hook, a read's start in an
//! outpost, a reply's arrival in Core (`books/dev/src/explanation/design/terminal-model.md`,
//! "Keys"). It is the performance counter, which is monotonic and the
//! same in every process on Windows 10 and later, plus one offset that
//! makes it read as microseconds since the Unix epoch. The offset is taken
//! once, by the first Verbatim process to need it, and handed to every
//! process it launches in [`OFFSET_VARIABLE`], which they inherit with the
//! rest of its environment: so every process of one Verbatim run reads
//! the same clock, however the system's own clock is set meanwhile, and
//! its times still name the moment they were taken closely enough for
//! logs and for the end-to-end harness to match them with its own.

use std::num::NonZeroU64;
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// What time it is on the run's shared clock, in microseconds
/// ([`now_us`]), for the stamp an observation is judged at: the shared
/// clock unless a test sets its own.
pub type ObservationClock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The environment variable a launching process hands its offset on in.
pub const OFFSET_VARIABLE: &str = "VERBATIM_CLOCK_OFFSET_US";

/// This process's reading of the run's clock, taken once.
struct Clock {
    /// The performance counter's frequency, in counts a second, fixed at
    /// the system's start.
    frequency: NonZeroU64,
    /// The offset from the performance counter's microseconds to the Unix
    /// epoch's.
    offset: u64,
}

/// The clock, read once: the counter's frequency, and the offset handed on
/// by the process that launched this one, or else taken from the system's
/// clock.
fn clock() -> &'static Clock {
    static CLOCK: OnceLock<Clock> = OnceLock::new();
    CLOCK.get_or_init(|| {
        let frequency = read_frequency();
        let offset = std::env::var(OFFSET_VARIABLE)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| {
                let wall = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |since| {
                        u64::try_from(since.as_micros()).unwrap_or(u64::MAX)
                    });
                wall.saturating_sub(counter_us(frequency))
            });
        Clock { frequency, offset }
    })
}

/// The performance counter, which every process reads alike.
#[must_use]
pub fn counter() -> i64 {
    let mut count = 0;
    // SAFETY: a valid out-pointer for the call, which never fails on Windows
    // XP and later.
    unsafe {
        let _ = QueryPerformanceCounter(&raw mut count);
    }
    count
}

/// Reads the performance counter's frequency.
#[expect(
    clippy::expect_used,
    reason = "QueryPerformanceFrequency always succeeds and answers a frequency above zero on \
              Windows XP and later (Microsoft's documentation), and `now_us`, which a reading \
              of every process's clock calls, has no error path"
)]
fn read_frequency() -> NonZeroU64 {
    let mut frequency = 0;
    // SAFETY: a valid out-pointer for the call.
    unsafe { QueryPerformanceFrequency(&raw mut frequency) }
        .expect("the performance counter's frequency");
    u64::try_from(frequency)
        .ok()
        .and_then(NonZeroU64::new)
        .expect("a performance counter frequency above zero")
}

/// The performance counter in microseconds since the system started, at
/// its `frequency`.
fn counter_us(frequency: NonZeroU64) -> u64 {
    // The counter counts from the system's start, so it is never negative.
    let count = u128::try_from(counter()).unwrap_or(0);
    let frequency = std::num::NonZeroU128::from(frequency);
    u64::try_from(count.saturating_mul(1_000_000) / frequency).unwrap_or(u64::MAX)
}

/// This run's offset: the one handed on by the process that launched this
/// one, or else taken now from the system's clock.
#[must_use]
pub fn offset() -> u64 {
    clock().offset
}

/// Now, in microseconds since the Unix epoch on this run's clock.
#[must_use]
pub fn now_us() -> u64 {
    let clock = clock();
    clock.offset.saturating_add(counter_us(clock.frequency))
}

/// Hands this run's offset on to every process launched from now on.
///
/// # Safety
///
/// It sets an environment variable, so no other thread may be reading or
/// writing the environment: call it first thing in `main`, before any
/// thread starts.
pub unsafe fn hand_on() {
    let offset = offset();
    // SAFETY: the caller guarantees no other thread touches the
    // environment.
    unsafe { std::env::set_var(OFFSET_VARIABLE, offset.to_string()) };
}
