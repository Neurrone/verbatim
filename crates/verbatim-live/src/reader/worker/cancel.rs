//! A worker's thread, and the COM call it is stuck in cancelled from the
//! reader's main thread (containment's design, section 5.2).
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
//! since a thread's end wakes nothing.
//!
//! Only an MSAA call through a COM proxy into the application is ended.
//! UI Automation calls and window messages such as `WM_GETOBJECT` are not
//! cancelled (`verbatim_win32::cancel`), and a worker stuck in one keeps
//! its thread, as before, until Core's shutdown limit ends the reader.

use std::thread::JoinHandle;
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::Time;
use verbatim_win32::cancel::{CallThread, Cancel, ended_within};

/// How long after a cancel the call is cancelled again while its thread
/// has not ended: NVDA's `RECOVER_ATTEMPT_INTERVAL`
/// (`nvda/source/watchdog.py`), the interval at which its watchdog cancels
/// the main thread's call until it returns. A proxy's first call, two COM
/// calls, ended after two cancels this far apart
/// (`experiments/cocancelcall-ends-an-msaa-com-call-but-not-a-window-message`).
pub const RECANCEL: Duration = Duration::from_millis(50);

/// A worker's thread, with the id its COM call is cancelled by.
#[derive(Debug)]
pub struct WorkerThread {
    join: JoinHandle<()>,
    call: CallThread,
}

impl WorkerThread {
    /// The thread `join` runs.
    ///
    /// # Errors
    ///
    /// When its id cannot be read, which a live thread's handle always
    /// gives.
    pub fn new(join: JoinHandle<()>) -> std::io::Result<Self> {
        let call = CallThread::of(&join)
            .ok_or_else(|| std::io::Error::other("a worker's thread id cannot be read"))?;
        Ok(Self { join, call })
    }

    /// Whether its thread has ended.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.join.is_finished()
    }

    /// Waits for its thread to end, giving what `JoinHandle::join` gives.
    ///
    /// # Errors
    ///
    /// The panic that unwound the thread's end.
    pub fn join(self) -> std::thread::Result<()> {
        self.join.join()
    }

    /// Cancels the COM call its thread is in, if any, with no wait.
    fn cancel(&self) -> Cancel {
        let cancel = self.call.cancel();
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

    /// Cancels `thread`'s call again when it is due at `now`, and gives
    /// when it is next due.
    pub fn at(&mut self, thread: &WorkerThread, now: Time) -> Time {
        if now.0 >= self.next.0 {
            let _ = thread.cancel();
            self.next = after(now);
        }
        self.next
    }
}

/// [`RECANCEL`] after `now`.
fn after(now: Time) -> Time {
    let interval = u64::try_from(RECANCEL.as_micros()).unwrap_or(u64::MAX);
    Time(now.0.saturating_add(interval))
}

/// The reader's clean end of its workers, each already sent its end with
/// its lease dropped: cancels the call of each worker whose thread has not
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
        let _ = ended_within(&first.join, RECANCEL);
        threads = running;
    }
}
