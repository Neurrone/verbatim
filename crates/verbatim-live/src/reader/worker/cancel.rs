//! A worker's thread, and the COM call it is stuck in cancelled from the
//! reader's main thread (`books/dev/src/explanation/design/containment.md`, "A
//! reader's clean shutdown").
//!
//! Every worker enables cancellation of its outgoing COM calls as its
//! platform is made ([`crate::reader::platform::worker`]). Its call is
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
//! Only an MSAA call through a COM proxy into the application is ended.
//! UI Automation calls and window messages such as `WM_GETOBJECT` are not
//! cancelled (`verbatim_win32::cancel`), and a worker stuck in one keeps
//! its thread, as before, until Core's shutdown limit ends the reader.

use std::thread::JoinHandle;
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::Time;
use verbatim_win32::cancel::{CallThread, Cancel};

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
pub struct WorkerThread(CallThread<()>);

impl WorkerThread {
    /// The thread `join` runs.
    ///
    /// # Errors
    ///
    /// When its id cannot be read, which a live thread's handle always
    /// gives.
    pub fn new(join: JoinHandle<()>) -> std::io::Result<Self> {
        CallThread::new(join)
            .map(Self)
            .ok_or_else(|| std::io::Error::other("a worker's thread id cannot be read"))
    }

    /// Whether its thread has ended.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.0.finished()
    }

    /// Waits up to `timeout` for its thread to end: `true` once it has.
    #[must_use]
    pub fn ended_within(&self, timeout: Duration) -> bool {
        self.0.ended_within(timeout)
    }

    /// Waits for its thread to end, giving what `JoinHandle::join` gives.
    ///
    /// # Errors
    ///
    /// The panic that unwound the thread's end.
    pub fn join(self) -> std::thread::Result<()> {
        self.0.join()
    }

    /// Cancels the COM call its thread is in, if any, with no wait.
    fn cancel(&self) -> Cancel {
        let cancel = self.0.cancel();
        if let Cancel::Failed(code) = cancel {
            log::warning!(
                Category::Processes,
                code = code.0,
                "a worker's call could not be cancelled"
            );
        }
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
    pub fn begin(thread: &WorkerThread, now: Time) -> Self {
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
    pub fn at(&mut self, thread: &WorkerThread, wake: CancelWake) -> Time {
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
/// its channel closed, or sent its end by the root before: cancels the call of each worker whose thread has not
/// ended, then waits up to [`RECANCEL`] for the first of them, until all
/// have ended, and joins them. A worker stuck in a call no cancel ends,
/// such as a window message, holds this until Core's shutdown limit ends
/// the reader.
pub fn end_all(mut threads: Vec<WorkerThread>) {
    loop {
        let (finished, running): (Vec<_>, Vec<_>) =
            threads.into_iter().partition(WorkerThread::finished);
        // A panic that escaped a worker's own catch has ended the process
        // through its hook already.
        for thread in finished {
            let _ = thread.join();
        }
        let Some(first) = running.first() else {
            return;
        };
        for thread in &running {
            let _ = thread.cancel();
        }
        let _ = first.ended_within(RECANCEL);
        threads = running;
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::Time;

    use super::{CancelWake, Cancelling, RECANCEL, after};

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
