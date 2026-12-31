//! The system's screen-reader flag, raised and cleared once each.
//!
//! Raising or clearing it tells every window, so while the call lasts Windows may run the
//! guardian's own window's procedure on the thread that makes it, a session's end among
//! what it is told. So no lock is held across either call. NVDA, which has the same
//! broadcast, clears the flag once `core.main` has destroyed its window and returned
//! (`nvda/source/core.py` 1162, `nvda/source/nvda.pyw` 299 to 304); the guardian's window
//! is there still, since the clear is a recorded call, made before the guardian ends its log.

use std::io;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};
use std::time::Duration;

use verbatim_guardian_live::window::set_screen_reader_flag;
use verbatim_log::{self as log, Category};
use verbatim_recording::recorder::Recorder;

/// How long a thread waits for another's clear: Windows gives a console's close and a
/// session's end 5 seconds each, of which the log's end takes up to 1.1.
const CLEARED_WITHIN: Duration = Duration::from_secs(3);

/// The screen reader flag as the guardian left it.
static FLAG: ClearedOnce = ClearedOnce::new();

/// What the guardian did to the screen reader flag.
#[derive(Clone, Copy, Debug)]
enum FlagState {
    /// Not raised.
    Untouched,
    /// Raised, and to be cleared, by a call that this writes too: whichever
    /// thread clears it has nothing else to write it by.
    Raised(&'static Recorder),
    /// Being cleared, by this thread.
    Clearing(ThreadId),
    /// Cleared after it was raised.
    Cleared,
}

/// A flag that each way out clears, the first of them for all.
struct ClearedOnce {
    /// Held only to read or change it, never across a call of Windows'.
    state: Mutex<FlagState>,
    /// Told once it is cleared.
    cleared: Condvar,
}

impl ClearedOnce {
    const fn new() -> Self {
        Self {
            state: Mutex::new(FlagState::Untouched),
            cleared: Condvar::new(),
        }
    }

    /// The state, whose lock no holder can poison, since nothing under it panics; a
    /// poisoned lock still holds a valid state.
    fn state(&self) -> MutexGuard<'_, FlagState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Raises the flag with `call`, where `flag` says to; one that Windows refuses to
    /// raise is not cleared either.
    fn raise(
        &self,
        flag: Flag,
        recorder: &'static Recorder,
        call: impl FnOnce(&'static Recorder) -> io::Result<()>,
    ) {
        if flag == Flag::Raise {
            match call(recorder) {
                Ok(()) => *self.state() = FlagState::Raised(recorder),
                Err(error) => log::warning!(
                    Category::Processes,
                    %error, "the screen reader flag could not be raised"
                ),
            }
        }
    }

    /// Clears the flag with `call` if it is raised, once even where Windows refuses.
    /// Where another thread is clearing it, waits until it has, for `limit` at most.
    /// Where this thread is, `call` has run what asks again: Windows tells the windows
    /// "after updating the user profile" (`SystemParametersInfo`), so the flag is cleared
    /// by then.
    fn clear(&self, limit: Duration, call: impl FnOnce(&'static Recorder) -> io::Result<()>) {
        let own = thread::current().id();
        let mut state = self.state();
        match *state {
            FlagState::Raised(recorder) => {
                *state = FlagState::Clearing(own);
                drop(state);
                if let Err(error) = call(recorder) {
                    log::warning!(
                        Category::Processes,
                        %error, "the screen reader flag could not be cleared"
                    );
                }
                *self.state() = FlagState::Cleared;
                self.cleared.notify_all();
            }
            FlagState::Clearing(by) if by != own => {
                let clearing = |state: &mut FlagState| matches!(state, FlagState::Clearing(_));
                let waited = self.cleared.wait_timeout_while(state, limit, clearing);
                let (state, waited) = waited.unwrap_or_else(PoisonError::into_inner);
                drop(state);
                if waited.timed_out() {
                    log::warning!(
                        Category::Processes,
                        ?limit,
                        "another thread is still clearing the screen reader flag; it is not waited for"
                    );
                }
            }
            FlagState::Untouched | FlagState::Clearing(_) | FlagState::Cleared => {}
        }
    }
}

/// Whether the guardian raises Windows' screen reader flag: a test's
/// guardian leaves it, since the user may be running another screen
/// reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    /// Raised at the start and cleared at the exit.
    Raise,
    /// Left as it is.
    Leave,
}

/// Raises the screen reader flag, if the options say to. `recorder` writes this and the
/// clear. It comes before the console's handler and the guardian's window, which clear
/// the flag, so nothing clears it meanwhile.
pub fn raise_flag(flag: Flag, recorder: &'static Recorder) {
    FLAG.raise(flag, recorder, |recorder| {
        set_screen_reader_flag(true, recorder)
    });
}

/// Clears the screen reader flag if the guardian raised it; any thread
/// may call it, the first call clearing it and one on another thread waiting for that,
/// up to [`CLEARED_WITHIN`]. The guardian's thread does once no Core
/// runs and before its recorder quits, so that the call has its line, and `main` for a
/// thread that ended or panicked before it got there. A session's end or a console's close may
/// clear it at any other time, and its line is lost where the recorder has quit.
pub fn clear_flag() {
    FLAG.clear(CLEARED_WITHIN, |recorder| {
        set_screen_reader_flag(false, recorder)
    });
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::channel;

    use verbatim_recording::recorder::unrecorded;

    use super::*;

    /// How long a step of these tests may take.
    const BOUND: Duration = Duration::from_secs(5);

    /// A raised flag that nothing of Windows' stands behind.
    fn raised() -> &'static ClearedOnce {
        let flag: &'static ClearedOnce = Box::leak(Box::new(ClearedOnce::new()));
        flag.raise(Flag::Raise, unrecorded(), |_| Ok(()));
        flag
    }

    /// The flag is the user's, whom another screen reader may serve: the guardian clears
    /// only one that it raised, and once. One that Windows refuses to clear is not asked
    /// for again, so that no later way out waits for Windows a second time.
    #[test]
    fn only_a_flag_the_guardian_raised_is_cleared_and_once() {
        let refused = || io::Error::other("Windows refuses");
        for (flag, raises, clears, raised, cleared) in [
            (Flag::Raise, true, true, 1, 1),
            (Flag::Raise, true, false, 1, 1),
            (Flag::Raise, false, true, 1, 0),
            (Flag::Leave, true, true, 0, 0),
        ] {
            let left = ClearedOnce::new();
            let asked = [AtomicUsize::new(0), AtomicUsize::new(0)];
            let call = |of: usize, taken: bool| {
                asked[of].fetch_add(1, Ordering::Relaxed);
                assert!(left.state.try_lock().is_ok(), "no lock is held in the call");
                taken.then_some(()).ok_or_else(refused)
            };
            left.raise(flag, unrecorded(), |_| call(0, raises));
            for _ in 0..2 {
                left.clear(BOUND, |_| call(1, clears));
            }
            assert_eq!(
                asked.map(AtomicUsize::into_inner),
                [raised, cleared],
                "{flag:?}, raised: {raises}, cleared: {clears}"
            );
        }
    }

    /// The clear's broadcast may bring the guardian's window the session's end, which
    /// clears the flag again on the same thread: that returns at once, and calls nothing.
    #[test]
    fn a_clear_inside_the_clear_returns() {
        let flag = raised();
        let (ended, ends) = channel();
        thread::spawn(move || {
            let calls = AtomicUsize::new(0);
            let call = |_: &'static Recorder| {
                calls.fetch_add(1, Ordering::Relaxed);
                Ok(())
            };
            flag.clear(BOUND, |recorder| {
                flag.clear(BOUND, call);
                call(recorder)
            });
            flag.clear(BOUND, call);
            let _ = ended.send(calls.into_inner());
        });
        assert_eq!(
            ends.recv_timeout(BOUND.div_f32(2.0)),
            Ok(1),
            "it waits for itself"
        );
    }

    /// A clear on another thread, as a console's close is, returns once the first has
    /// cleared the flag, and no later than its limit where the first hangs.
    #[test]
    fn a_clear_on_another_thread_waits_for_the_first() {
        let flag = raised();
        let (begun, begins) = channel();
        let (go_on, goes_on) = channel::<()>();
        let first = thread::spawn(move || {
            flag.clear(BOUND, |_| {
                begun.send(()).expect("the test waits");
                goes_on.recv_timeout(BOUND).expect("it is let go on");
                Ok(())
            });
        });
        begins.recv_timeout(BOUND).expect("the first clears");
        let never = |_: &'static Recorder| panic!("it is cleared once");
        flag.clear(Duration::from_millis(1), never);
        assert!(matches!(*flag.state(), FlagState::Clearing(_)));
        let (cleared, clears) = channel();
        let second = thread::spawn(move || {
            flag.clear(BOUND, never);
            let _ = cleared.send(matches!(*flag.state(), FlagState::Cleared));
        });
        clears
            .recv_timeout(Duration::from_millis(50))
            .expect_err("the first has not cleared it");
        go_on.send(()).expect("the first waits");
        assert_eq!(clears.recv_timeout(BOUND), Ok(true));
        first.join().expect("the first ends");
        second.join().expect("the second ends");
    }
}
