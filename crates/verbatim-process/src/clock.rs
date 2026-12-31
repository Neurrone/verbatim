//! The clock every Verbatim process stamps the times it compares across
//! processes with: a key's press in the hook, a read's start in an
//! outpost, a reply's arrival in Core. It is the performance counter, which is monotonic and the
//! same in every process on Windows 10 and later, plus one offset that
//! makes it read as microseconds since the Unix epoch. The offset is taken
//! once, by the first Verbatim process to need it, and handed to every
//! process it launches in [`OFFSET_VARIABLE`], which they inherit with the
//! rest of its environment: so every process of one Verbatim run reads
//! the same clock, however the system's own clock is set meanwhile, and
//! its times still name the moment they were taken closely enough for
//! logs and for the end-to-end harness to match them with its own.
//!
//! For latency, a key's press is stamped at the hook procedure, a tell at
//! the event's callback, a worker's job around it, Core's step once per
//! step, `said` as the shell applies the `Say`, and the speech stamps as
//! each callback arrives.

use std::env::VarError;
use std::fmt;
use std::num::{NonZeroU64, NonZeroU128, ParseIntError};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use verbatim_log::{self as log, Category};
pub use verbatim_recording::line::placed;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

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
    /// One moment by both of the clocks this process reads.
    met: Meeting,
}

/// One moment as an [`Instant`] and on the performance counter, by which every
/// instant is placed ([`at_us`]). Read once: on Windows an `Instant` is the same
/// counter, in whole nanoseconds from a zero of its own
/// (`library/std/src/sys/time/windows.rs` of Rust's source), so the two never drift
/// apart, over a sleep neither.
struct Meeting {
    at: Instant,
    /// The time from the counter's zero, in whole nanoseconds.
    since_start: Duration,
}

/// The most readings a [`Meeting`] is chosen from.
const MEETINGS: u32 = 64;

impl Clock {
    fn new(frequency: NonZeroU64, offset: u64) -> Self {
        let met = Meeting::read(frequency);
        Self {
            frequency,
            offset,
            met,
        }
    }
}

impl Meeting {
    /// Reads the counter, the instant and the counter again until the counter has
    /// not moved, so that the two are one count; or else takes the closest of
    /// [`MEETINGS`], since the thread can lose its processor between them. Every
    /// instant is then placed early by at most what the counter moved.
    fn read(frequency: NonZeroU64) -> Self {
        let read = || {
            let count = counter();
            let at = Instant::now();
            (counter().saturating_sub(count), count, at)
        };
        let mut closest = read();
        for _ in 1..MEETINGS {
            if closest.0 == 0 {
                break;
            }
            let next = read();
            if next.0 < closest.0 {
                closest = next;
            }
        }
        let (_, count, at) = closest;
        // The counter counts from the system's start, so it is never negative.
        let nanos = u128::try_from(count)
            .unwrap_or(0)
            .saturating_mul(1_000_000_000)
            / NonZeroU128::from(frequency);
        let since_start = Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX));
        Self { at, since_start }
    }
}

/// The run's clock, read once.
static CLOCK: OnceLock<Clock> = OnceLock::new();

/// Why the offset a launching process handed on cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OffsetError {
    /// The variable is not Unicode.
    NotUnicode,
    /// The variable is not a count of microseconds.
    NotACount(String, ParseIntError),
    /// No offset was handed on, and the system's clock reads before 1970,
    /// so none can be taken from it.
    BeforeEpoch,
}

impl fmt::Display for OffsetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUnicode => write!(f, "{OFFSET_VARIABLE} is not Unicode"),
            Self::NotACount(value, why) => {
                write!(
                    f,
                    "{OFFSET_VARIABLE} is {value:?}, not a count of microseconds: {why}"
                )
            }
            Self::BeforeEpoch => write!(f, "the system's clock reads before 1970"),
        }
    }
}

impl std::error::Error for OffsetError {}

/// The offset a launching process handed on, from the variable as the
/// environment gives it: none when it is not set.
fn handed_on(variable: Result<String, VarError>) -> Result<Option<u64>, OffsetError> {
    match variable {
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => Err(OffsetError::NotUnicode),
        Ok(value) => match value.parse() {
            Ok(offset) => Ok(Some(offset)),
            Err(why) => Err(OffsetError::NotACount(value, why)),
        },
    }
}

/// The clock with the `handed` offset, or else one taken now from the
/// system's clock.
///
/// # Errors
///
/// [`OffsetError::BeforeEpoch`] when none was handed on and the system's
/// clock reads before 1970.
fn read(handed: Option<u64>) -> Result<Clock, OffsetError> {
    let frequency = read_frequency();
    let offset = if let Some(offset) = handed {
        offset
    } else {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_before| OffsetError::BeforeEpoch)?;
        let wall = u64::try_from(since.as_micros()).unwrap_or(u64::MAX);
        wall.saturating_sub(counter_us(frequency))
    };
    Ok(Clock::new(frequency, offset))
}

/// Reads the run's clock, so that a process Verbatim launches fails its
/// start when it cannot read the offset handed on to it, rather than
/// stamp times on a clock of its own.
///
/// # Errors
///
/// The handed-on offset is set but is not a count of microseconds.
pub fn start() -> Result<(), OffsetError> {
    let handed = handed_on(std::env::var(OFFSET_VARIABLE))?;
    let clock = read(handed)?;
    CLOCK.get_or_init(|| clock);
    Ok(())
}

/// The clock, read once: the counter's frequency, and the offset handed on
/// by the process that launched this one, or else taken from the system's
/// clock. A process that read it at its [`start`] has had a malformed
/// offset refused; one that did not logs it as a defect.
fn clock() -> &'static Clock {
    CLOCK.get_or_init(|| {
        let handed = handed_on(std::env::var(OFFSET_VARIABLE)).unwrap_or_else(|error| {
            log::defect!(
                Category::General,
                %error,
                "the run's clock offset was not read at the process's start"
            );
            None
        });
        read(handed).unwrap_or_else(|error| {
            // A process that read the clock at its start was refused this.
            log::defect!(
                Category::General,
                %error,
                "the run's clock was not read at the process's start; it counts from 1970"
            );
            Clock::new(read_frequency(), 0)
        })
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
    placed(counter(), frequency, 0).unwrap_or(0)
}

/// This run's offset: the one handed on by the process that launched this
/// one, or else taken now from the system's clock.
#[must_use]
pub fn offset() -> u64 {
    clock().offset
}

/// The performance counter's frequency, in counts a second, which a
/// recording's header holds.
#[must_use]
pub fn frequency() -> NonZeroU64 {
    clock().frequency
}

/// Now, in microseconds since the Unix epoch on this run's clock.
#[must_use]
pub fn now_us() -> u64 {
    let clock = clock();
    clock.offset.saturating_add(counter_us(clock.frequency))
}

/// How long until `due`, in microseconds since the Unix epoch on this run's
/// clock: nothing once it has come.
#[must_use]
pub fn left_until(due: u64) -> Duration {
    Duration::from_micros(due.saturating_sub(now_us()))
}

/// When something was told outside every reducer, to the control plane or an
/// audio recorder, or when a speech callback whose own time cannot be placed
/// was told, which reaches Core only in a recorded hand-off. No reducer takes
/// this type: each steps at its turn's time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToldAt(u64);

impl ToldAt {
    /// Now.
    #[must_use]
    pub fn now() -> Self {
        Self(now_us())
    }

    /// The time, in microseconds since the Unix epoch on this run's clock.
    #[must_use]
    pub const fn micros(self) -> u64 {
        self.0
    }
}

/// Why [`at_us`] could not place an instant on the run's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unplaced {
    /// It is later than now.
    Later,
    /// It is before the clock's first value.
    BeforeTheClock,
}

/// When `at` was, in microseconds since the Unix epoch on this run's
/// clock. An [`Instant`] is a reading of the performance counter too, so one
/// pair of readings places every one ([`Meeting`]): the same instant is always
/// the same time, two are in the order they were taken, and one is no later than
/// what [`now_us`] reads after it.
///
/// # Errors
///
/// [`Unplaced`], for an instant later than now or before the clock's first
/// value, which only a defect gives.
pub fn at_us(at: Instant) -> Result<u64, Unplaced> {
    Instant::now()
        .checked_duration_since(at)
        .ok_or(Unplaced::Later)?;
    let clock = clock();
    let met = &clock.met;
    let since_start = if at >= met.at {
        met.since_start.checked_add(at.duration_since(met.at))
    } else {
        met.since_start.checked_sub(met.at.duration_since(at))
    };
    since_start
        .and_then(|since_start| u64::try_from(since_start.as_micros()).ok())
        .and_then(|us| clock.offset.checked_add(us))
        .ok_or(Unplaced::BeforeTheClock)
}

/// Hands this run's offset on to every process launched from now on.
///
/// # Safety
///
/// It sets an environment variable, so no other thread may be reading or
/// writing the environment: call it first thing in `main`, before any
/// thread starts.
///
/// # Errors
///
/// This process was handed an offset that is not a count of microseconds
/// ([`start`]).
pub unsafe fn hand_on() -> Result<(), OffsetError> {
    start()?;
    let offset = offset();
    // SAFETY: the caller guarantees no other thread touches the
    // environment.
    unsafe { std::env::set_var(OFFSET_VARIABLE, offset.to_string()) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offset_not_set_is_none_and_one_set_is_its_count() {
        assert_eq!(handed_on(Err(VarError::NotPresent)), Ok(None));
        assert_eq!(
            handed_on(Ok("1765000000000000".to_owned())),
            Ok(Some(1_765_000_000_000_000))
        );
    }

    #[test]
    fn an_offset_that_is_not_a_count_is_refused() {
        let Err(error) = handed_on(Ok("soon".to_owned())) else {
            panic!("a malformed offset was read");
        };
        assert!(matches!(error, OffsetError::NotACount(..)), "{error:?}");
        let said = error.to_string();
        assert!(
            said.contains(OFFSET_VARIABLE) && said.contains("soon"),
            "{said}"
        );
        assert_eq!(
            handed_on(Err(VarError::NotUnicode(std::ffi::OsString::new()))),
            Err(OffsetError::NotUnicode)
        );
    }

    /// A reading is placed after the offset at its frequency; a negative
    /// one, and one past the clock's range, is not placed.
    #[test]
    fn a_counter_reading_is_placed_on_the_run_clock() {
        let ten = std::num::NonZeroU64::new(10).unwrap();
        assert_eq!(super::placed(30, ten, 1_000), Some(3_001_000));
        assert_eq!(super::placed(-1, ten, 1_000), None);
        assert_eq!(super::placed(30, ten, u64::MAX), None);
    }

    /// One instant is one time, however often and whenever it is placed, and one
    /// from before the clock was read is as far from it as it was taken.
    #[test]
    fn an_instant_placed_many_times_is_one_time() {
        let at = Instant::now();
        let first = at_us(at).unwrap();
        for _ in 0..10_000 {
            assert_eq!(at_us(at), Ok(first));
        }
        let earlier = at.checked_sub(Duration::from_secs(10)).unwrap();
        assert_eq!(at_us(earlier), Ok(first - 10_000_000));
    }

    /// An instant is no later than the clock's next reading. It may be before the
    /// one in front of it, by what the counter moved as the two clocks were read
    /// together ([`Meeting::read`]): nothing on most machines.
    #[test]
    fn an_instant_is_placed_in_order_among_the_clocks_readings() {
        for _ in 0..10_000 {
            let before = now_us();
            let at = at_us(Instant::now()).unwrap();
            let after = now_us();
            assert!(at <= after, "{before} {at} {after}");
            assert!(before <= at + 1, "{before} {at} {after}");
        }
    }
}
