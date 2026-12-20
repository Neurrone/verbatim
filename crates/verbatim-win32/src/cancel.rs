//! Cancelling a thread's outgoing COM call (`CoEnableCallCancellation`,
//! `CoCancelCall`), as NVDA's watchdog cancels its main thread's calls
//! (`nvda/source/watchdog.py`, `_recoverAttempt` and `initialize`).
//!
//! A thread whose calls may be cancelled enables cancellation once, on
//! itself ([`enable_call_cancellation`]); another thread then cancels the
//! call it is waiting in ([`CallThread::cancel`]), with no timeout, so the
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

use windows::Win32::Foundation::{HANDLE, RPC_E_NO_CONTEXT, WAIT_OBJECT_0, WAIT_TIMEOUT};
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

/// A thread another may cancel the COM call of, by its id: the id of a
/// thread whose `JoinHandle` is held, so that it names no other thread
/// while the handle lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallThread(u32);

/// What a cancel found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cancel {
    /// The thread's call was cancelled: it returns `RPC_E_CALL_CANCELED`.
    Cancelled,
    /// The thread was in no COM call (`RPC_E_NO_CONTEXT`), such as one
    /// waiting for a window message to be answered, or between calls.
    NoCall,
    /// The thread never enabled cancellation (`CO_E_CANCEL_DISABLED`).
    Disabled,
    /// Another failure, with its code.
    Failed(HRESULT),
}

impl CallThread {
    /// The thread `join` runs, or `None` when its id cannot be read.
    #[must_use]
    pub fn of<T>(join: &JoinHandle<T>) -> Option<Self> {
        let handle = HANDLE(join.as_raw_handle());
        // SAFETY: the thread's handle, which `join` holds open.
        let id = unsafe { GetThreadId(handle) };
        (id != 0).then_some(Self(id))
    }

    /// Cancels the COM call the thread is waiting in, with no timeout:
    /// returns at once.
    #[must_use]
    pub fn cancel(self) -> Cancel {
        // SAFETY: a thread id; a timeout of 0, so the call waits on nothing.
        match unsafe { CoCancelCall(self.0, 0) } {
            Ok(()) => Cancel::Cancelled,
            Err(error) if error.code() == RPC_E_NO_CONTEXT => Cancel::NoCall,
            Err(error) if error.code() == CO_E_CANCEL_DISABLED => Cancel::Disabled,
            Err(error) => Cancel::Failed(error.code()),
        }
    }
}

/// Waits up to `timeout` for the thread `join` runs to end: `true` once it
/// has.
#[must_use]
pub fn ended_within<T>(join: &JoinHandle<T>, timeout: Duration) -> bool {
    let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    let handle = HANDLE(join.as_raw_handle());
    // SAFETY: the thread's handle, which `join` holds open; a bounded wait.
    match unsafe { WaitForSingleObject(handle, millis) } {
        WAIT_OBJECT_0 => true,
        WAIT_TIMEOUT => false,
        // A failed wait on a live handle is no state the thread can be in;
        // the thread's own flag answers.
        _ => join.is_finished(),
    }
}

#[cfg(test)]
mod tests {
    use super::{CallThread, Cancel, enable_call_cancellation, ended_within};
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
        let call = CallThread::of(&thread).expect("its id");
        readied.recv().expect("the thread is in the apartment");
        assert_eq!(call.cancel(), Cancel::NoCall);
        go.send(()).expect("the thread waits");
        told.recv().expect("the thread enabled cancellation");
        assert_eq!(call.cancel(), Cancel::NoCall);
        assert!(!ended_within(&thread, Duration::ZERO));
        drop(go);
        assert!(ended_within(&thread, Duration::from_secs(10)));
        thread.join().expect("the thread ends");
    }
}
