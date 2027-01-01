//! A worker's thread, and the COM call it is stuck in cancelled from the
//! reader's main thread (`books/dev/src/explanation/design/containment.md`, "A
//! reader's clean shutdown").
//!
//! Every worker enables cancellation of its outgoing COM calls as its
//! platform is made ([`verbatim_reader_live::platform::worker`]). Its call is
//! cancelled when the root abandons it, and again every [`RECANCEL`] until
//! its thread ends ([`Cancelling`]); and at the reader's clean end, every
//! worker's, the same way, until each has ended ([`end_all`]). A cancel
//! waits on nothing (`CoCancelCall` with no timeout), so the main thread
//! stays responsive. The repeat is needed because one call of a program
//! may be two COM calls, such as a proxy's first, which makes `accParent`
//! before the call asked for, and a cancel ends only the one in flight;
//! the release of a proxy once its call is cancelled is a COM call too.
//! Every timed wake cancels, but the one due after the worker's thread has
//! ended, which finds it ended and joins it: one more wake per abandonment,
//! since a thread's end wakes nothing. A cancel wake cancels every
//! abandoned worker due within [`RECANCEL`] of it too ([`CancelWake`]), so
//! however many workers are stuck in calls no cancel ends, the main thread
//! wakes to cancel 20 times a second, not 20 times a second for each
//! (Claude, 2026-12-20).
//!
//! Only an MSAA call through a COM proxy into the application is ended, and
//! not the one that asks an object for its window
//! ([`verbatim_win32::cancel::Cancel::Unending`]). UI Automation calls and
//! window messages such as `WM_GETOBJECT` are not cancelled either
//! (`verbatim_win32::cancel`). A worker stuck in one keeps its thread until
//! the application answers or Core's shutdown limit ends the reader, and
//! each cancel of it is made all the same, since the call after it may be
//! one a cancel ends.

use std::thread::JoinHandle;
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::Time;
use verbatim_win32::cancel::{CallThread, Cancel};
use windows::core::HRESULT;

/// How long after a cancel the call is cancelled again while its thread
/// has not ended: NVDA's `RECOVER_ATTEMPT_INTERVAL`
/// (`nvda/source/watchdog.py`), the interval at which its watchdog cancels
/// the main thread's call until it returns. A proxy's first call, two COM
/// calls, ended after two cancels this far apart
/// (`experiments/cocancelcall-ends-an-msaa-com-call-but-not-a-window-message`).
pub const RECANCEL: Duration = Duration::from_millis(50);

/// A worker's thread, cancelled through its handle
/// ([`verbatim_win32::cancel::CallThread`]).
#[derive(Debug)]
pub struct WorkerThread {
    thread: CallThread<()>,
    said: Said,
}

/// Why a cancel did not end a thread's call, as the log says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unended {
    /// No cancel ends the call.
    Unending,
    /// The cancel failed, with its code.
    Failed(HRESULT),
}

/// What the log says of a thread's calls that a cancel did not end: each
/// once for the thread, since a stuck one is cancelled 20 times a second.
#[derive(Debug, Default)]
struct Said(Vec<Unended>);

impl Said {
    /// Says what `cancel` came to, when it did not end a call and the same
    /// is not said yet.
    fn say(&mut self, cancel: Cancel) {
        let unended = match cancel {
            Cancel::Cancelled | Cancel::NoCall | Cancel::Disabled => return,
            Cancel::Unending => Unended::Unending,
            Cancel::Failed(code) => Unended::Failed(code),
        };
        if self.0.contains(&unended) {
            return;
        }
        self.0.push(unended);
        match unended {
            Unended::Unending => log::handled!(
                Category::Processes,
                "a worker is in a call no cancel ends; it keeps its thread until the program answers"
            ),
            Unended::Failed(code) => log::warning!(
                Category::Processes,
                code = code.0,
                "a worker's call could not be cancelled"
            ),
        }
    }
}

impl WorkerThread {
    /// The thread `join` runs.
    ///
    /// # Errors
    ///
    /// When its id cannot be read, which a live thread's handle always
    /// gives.
    pub fn new(join: JoinHandle<()>) -> std::io::Result<Self> {
        CallThread::new(join)
            .map(|thread| Self {
                thread,
                said: Said::default(),
            })
            .ok_or_else(|| std::io::Error::other("a worker's thread id cannot be read"))
    }

    /// Whether its thread has ended.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.thread.finished()
    }

    /// Waits up to `timeout` for its thread to end: `true` once it has.
    #[must_use]
    pub fn ended_within(&self, timeout: Duration) -> bool {
        self.thread.ended_within(timeout)
    }

    /// Waits for its thread to end, giving what `JoinHandle::join` gives.
    ///
    /// # Errors
    ///
    /// The panic that unwound the thread's end.
    pub fn join(self) -> std::thread::Result<()> {
        self.thread.join()
    }

    /// Cancels the COM call its thread is in, if any, with no wait.
    fn cancel(&mut self) -> Cancel {
        let cancel = self.thread.cancel();
        self.said.say(cancel);
        cancel
    }
}

/// An abandoned worker's cancels: made at its abandonment, then due again
/// every [`RECANCEL`] while its thread has not ended. It lives in the
/// worker's record in the shell, so the worker's end drops it.
#[derive(Debug, PartialEq, Eq)]
pub struct Cancelling {
    /// When the call is next cancelled, on the run's clock.
    next: Time,
}

/// A wake of the main thread's, as the abandoned workers' cancels see it:
/// a cancel wake when one of them is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CancelWake {
    now: Time,
    cancels: bool,
}

impl CancelWake {
    /// The wake at `now` of a thread whose abandoned workers' cancels are
    /// `cancelling`: a cancel wake when any is due by `now`.
    #[must_use]
    pub fn at<'a>(now: Time, cancelling: impl IntoIterator<Item = &'a Cancelling>) -> Self {
        let cancels = cancelling
            .into_iter()
            .any(|cancelling| cancelling.next.0 <= now.0);
        Self { now, cancels }
    }
}

impl Cancelling {
    /// Cancels `thread`'s call at once, at `now`, the root having
    /// abandoned it.
    #[must_use]
    pub fn begin(thread: &mut WorkerThread, now: Time) -> Self {
        let cancel = thread.cancel();
        log::debug!(
            Category::Processes,
            ?cancel,
            "an abandoned worker's call cancelled"
        );
        Self { next: after(now) }
    }

    /// Cancels `thread`'s call again when `wake` cancels it, and gives
    /// when it is next due.
    pub fn at(&mut self, thread: &mut WorkerThread, wake: CancelWake) -> Time {
        if self.take(wake) {
            let _ = thread.cancel();
        }
        self.next
    }

    /// Whether `wake` cancels the call: a cancel wake, with this one due
    /// within [`RECANCEL`] of it, which is then next due [`RECANCEL`]
    /// after it.
    fn take(&mut self, wake: CancelWake) -> bool {
        let cancels = wake.cancels && self.next.0 <= after(wake.now).0;
        if cancels {
            self.next = after(wake.now);
        }
        cancels
    }
}

/// [`RECANCEL`] after `now`.
fn after(now: Time) -> Time {
    let interval = u64::try_from(RECANCEL.as_micros()).unwrap_or(u64::MAX);
    Time(now.0.saturating_add(interval))
}

/// The reader's clean end of its workers, each with its lease dropped and
/// the end of its jobs posted, or sent its end by the root before: cancels the call of each worker whose thread has not
/// ended, then waits up to [`RECANCEL`] for the first of them, until all
/// have ended, and joins them. A worker stuck in a call no cancel ends,
/// such as a window message, holds this until Core's shutdown limit ends
/// the reader.
pub fn end_all(mut threads: Vec<WorkerThread>) {
    loop {
        let (finished, mut running): (Vec<_>, Vec<_>) =
            threads.into_iter().partition(WorkerThread::finished);
        // A panic that escaped a worker's own catch has ended the process
        // through its hook already.
        for thread in finished {
            let _ = thread.join();
        }
        for thread in &mut running {
            let _ = thread.cancel();
        }
        let Some(first) = running.first() else {
            return;
        };
        let _ = first.ended_within(RECANCEL);
        threads = running;
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::Time;
    use verbatim_win32::cancel::Cancel;

    use windows::core::HRESULT;

    use super::{CancelWake, Cancelling, RECANCEL, Said, after};

    /// A thread stuck in a call no cancel ends is named once in the log,
    /// though a call before it was ended, and not at each of its cancels;
    /// so is each failure of a cancel, whatever was said before it.
    #[test]
    fn each_reason_a_call_is_not_ended_is_said_once() {
        let mut said = Said::default();
        let ((), lines) = verbatim_test_log::logged(|| {
            said.say(Cancel::Cancelled);
            for _ in 0..20 {
                said.say(Cancel::Unending);
                said.say(Cancel::Failed(HRESULT(-1)));
                said.say(Cancel::Failed(HRESULT(-2)));
            }
        });
        assert_eq!(lines.len(), 3, "{lines:?}");
    }

    /// Abandoned workers stuck in calls no cancel ends, abandoned at
    /// scattered times, are cancelled again at most [`RECANCEL`] apart,
    /// while the main thread's timed wakes to cancel them stay at 20 a
    /// second, not 20 a second for each.
    #[test]
    fn many_stuck_workers_share_the_main_threads_cancel_wakes() {
        let ms = |ms: u64| Time(ms * 1_000);
        let interval = u64::try_from(RECANCEL.as_micros()).expect("short");
        // Each abandonment's cancel is made at its turn: no timed wake.
        let abandoned = [0, 7, 19, 26, 33, 41, 48].map(ms);
        let mut cancelling: Vec<(Cancelling, Time)> = Vec::new();
        let mut abandonments = abandoned.iter().copied().peekable();
        let mut wakes = 0;
        let end = ms(1_000);
        loop {
            let due = cancelling.iter().map(|(each, _)| each.next).min();
            let next = match (due, abandonments.peek()) {
                (Some(due), Some(at)) if at.0 < due.0 => None,
                (Some(due), _) => Some(due),
                (None, Some(_)) => None,
                (None, None) => break,
            };
            let Some(now) = next else {
                let at = abandonments.next().expect("one is next");
                cancelling.push((Cancelling { next: after(at) }, at));
                continue;
            };
            if now.0 > end.0 {
                break;
            }
            let wake = CancelWake::at(now, cancelling.iter().map(|(each, _)| each));
            assert!(wake.cancels, "a timed wake at {now:?} cancels nothing");
            wakes += 1;
            for (each, last) in &mut cancelling {
                if each.take(wake) {
                    assert!(now.0 - last.0 <= interval, "cancelled late at {now:?}");
                    *last = now;
                }
            }
        }
        for (_, last) in &cancelling {
            assert!(end.0 - last.0 <= interval, "a call left uncancelled");
        }
        assert!(wakes <= 21, "{wakes} cancel wakes in a second");
    }
}
