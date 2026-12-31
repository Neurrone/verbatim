//! Cancelling a thread's outgoing COM call (`CoEnableCallCancellation`,
//! `CoCancelCall`), as NVDA's watchdog cancels its main thread's calls
//! (`nvda/source/watchdog.py`, `_recoverAttempt` and `initialize`).
//!
//! A thread whose calls may be cancelled enables cancellation once, on
//! itself ([`enable_call_cancellation`]); another thread then cancels the
//! call it is waiting in ([`CallThread::cancel`], which holds the thread's
//! handle so the id it cancels by names no other thread), with no timeout, so the
//! cancelled call returns `RPC_E_CALL_CANCELED` at once and the canceller
//! never waits. Only a call made through a COM proxy into another process
//! is cancelled: a window message such as `WM_GETOBJECT`, and a call on
//! oleacc's in-process proxy of a standard control, are not COM calls and
//! go on (`experiments/cocancelcall-ends-an-msaa-com-call-but-not-a-window-message`).
//! A cancelled call is still made in the application once its thread is
//! free; only its answer is discarded.

use std::os::windows::io::AsRawHandle as _;
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{E_FAIL, HANDLE, RPC_E_NO_CONTEXT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Com::{CoCancelCall, CoEnableCallCancellation};
use windows::Win32::System::Threading::{GetThreadId, WaitForSingleObject};
use windows::core::HRESULT;

/// `CO_E_CANCEL_DISABLED`: the thread did not enable cancellation.
const CO_E_CANCEL_DISABLED: HRESULT = HRESULT(0x8001_0140_u32.cast_signed());

/// Lets this thread's outgoing COM calls be cancelled from another thread
/// until it ends. It costs every such call a little (the figure is in
/// `crates/verbatim-api-matrix/src/msaa/facts.rs`).
///
/// # Errors
///
/// When COM refuses it, as on a thread that has not joined an apartment.
pub fn enable_call_cancellation() -> windows::core::Result<()> {
    // SAFETY: no reserved pointer; it acts on the calling thread alone.
    unsafe { CoEnableCallCancellation(None) }
}

/// A thread another may cancel the COM call of: its `JoinHandle`, which
/// keeps the thread's id from naming another thread while it lives, paired
/// with that id. The pair is the only way to cancel, so no copy of the id
/// outlives the handle: once the thread is joined, its id may be reused,
/// and nothing is left to cancel through.
#[derive(Debug)]
pub struct CallThread<T> {
    join: JoinHandle<T>,
    id: u32,
}

/// What a cancel found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cancel {
    /// The thread's call was cancelled: it returns `RPC_E_CALL_CANCELED`.
    Cancelled,
    /// The thread was in no COM call (`RPC_E_NO_CONTEXT`), such as one
    /// waiting for a window message to be answered, or between calls.
    NoCall,
    /// The thread is in a COM call that no cancel ends (`E_FAIL`): an
    /// [input-synchronized one](https://learn.microsoft.com/en-us/windows/win32/com/call-synchronization),
    /// such as `IOleWindow::GetWindow`, which only a thread in a
    /// single-threaded apartment can make. For one in the multithreaded
    /// apartment oleacc has a thread of its own make it, so the cancel finds
    /// no call.
    Unending,
    /// The thread never enabled cancellation (`CO_E_CANCEL_DISABLED`).
    Disabled,
    /// Another failure, with its code.
    Failed(HRESULT),
}

impl<T> CallThread<T> {
    /// The thread `join` runs, or `None` when its id cannot be read, which
    /// a live thread's handle always gives; the thread then runs on
    /// detached.
    #[must_use]
    pub fn new(join: JoinHandle<T>) -> Option<Self> {
        let handle = HANDLE(join.as_raw_handle());
        // SAFETY: the thread's handle, which `join` holds open.
        let id = unsafe { GetThreadId(handle) };
        (id != 0).then_some(Self { join, id })
    }

    /// Cancels the COM call the thread is waiting in, with no timeout:
    /// returns at once.
    #[must_use]
    pub fn cancel(&self) -> Cancel {
        // SAFETY: the id of a thread whose handle `self` holds, so it names
        // no other; a timeout of 0, so the call waits on nothing.
        match unsafe { CoCancelCall(self.id, 0) } {
            Ok(()) => Cancel::Cancelled,
            Err(error) if error.code() == RPC_E_NO_CONTEXT => Cancel::NoCall,
            Err(error) if error.code() == CO_E_CANCEL_DISABLED => Cancel::Disabled,
            Err(error) if error.code() == E_FAIL => Cancel::Unending,
            Err(error) => Cancel::Failed(error.code()),
        }
    }

    /// Whether the thread has ended.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.join.is_finished()
    }

    /// Waits up to `timeout` for the thread to end: `true` once it has.
    #[must_use]
    pub fn ended_within(&self, timeout: Duration) -> bool {
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
        let handle = HANDLE(self.join.as_raw_handle());
        // SAFETY: the thread's handle, which `join` holds open; a bounded
        // wait.
        match unsafe { WaitForSingleObject(handle, millis) } {
            WAIT_OBJECT_0 => true,
            WAIT_TIMEOUT => false,
            // A failed wait on a live handle is no state the thread can be
            // in; the thread's own flag answers.
            _ => self.join.is_finished(),
        }
    }

    /// Waits for the thread to end, giving what `JoinHandle::join` gives.
    ///
    /// # Errors
    ///
    /// The panic that unwound the thread's end.
    pub fn join(self) -> std::thread::Result<T> {
        self.join.join()
    }
}

#[cfg(test)]
mod tests {
    use super::{CallThread, Cancel, enable_call_cancellation};
    use crate::threads::Mta;
    use std::time::Duration;

    /// A thread in no call answers `NoCall`, before it enabled
    /// cancellation and after, and its end is waited for within a bound.
    #[test]
    fn a_thread_in_no_call_answers_no_call_enabled_or_not() {
        let (go, gone) = std::sync::mpsc::channel::<()>();
        let (ready, readied) = std::sync::mpsc::channel::<()>();
        let (enabled, told) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let mta = Mta::join().expect("the apartment");
            ready.send(()).expect("the test waits");
            gone.recv().expect("the test goes on");
            enable_call_cancellation().expect("cancellation enabled");
            enabled.send(()).expect("the test waits");
            let _ = gone.recv();
            mta.leave();
        });
        let thread = CallThread::new(thread).expect("its id");
        readied.recv().expect("the thread is in the apartment");
        assert_eq!(thread.cancel(), Cancel::NoCall);
        go.send(()).expect("the thread waits");
        told.recv().expect("the thread enabled cancellation");
        assert_eq!(thread.cancel(), Cancel::NoCall);
        assert!(!thread.ended_within(Duration::ZERO));
        drop(go);
        assert!(thread.ended_within(Duration::from_secs(10)));
        thread.join().expect("the thread ends");
    }
}
