//! A wake that another thread sets, waited for by a thread that answers its
//! windows' messages while it waits, as a thread in a single-threaded
//! apartment must
//! ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/com/single-threaded-apartments)):
//! COM gives it a window, and a sender to that window waits for the answer.
//!
//! A wake says only that something may have changed. One set while nobody
//! waits ends the next wait, and several set before a wait end it once, so
//! a waiter reads its own condition before each wait, after what changed it
//! was in place before the set.

use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

use verbatim_log::{self as log, Category};
use windows::Win32::Foundation::{HANDLE, WAIT_FAILED};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT,
};

/// An event one thread sets to end another's wait, which takes the set back.
#[derive(Debug)]
pub struct Wake(OwnedHandle);

impl Wake {
    /// A wake that is not set.
    ///
    /// # Errors
    ///
    /// When Windows cannot make the event.
    pub fn new() -> std::io::Result<Self> {
        // SAFETY: an unnamed, unsecured auto-reset event, not set; the
        // handle returned is owned below.
        let event =
            unsafe { CreateEventW(None, false, false, None) }.map_err(std::io::Error::other)?;
        // SAFETY: a valid handle just returned, owned by nothing else.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(event.0) }))
    }

    /// Ends the wait under way, or the next one when nobody waits.
    pub fn set(&self) {
        // SAFETY: the event is open, owned by `self`.
        if let Err(error) = unsafe { SetEvent(self.handle()) } {
            log::defect!(Category::Processes, %error, "a wake could not be set");
        }
    }

    /// Waits until the wake is set, or until a message of this thread's
    /// windows came, which it answers: one posted is dispatched, and one
    /// sent is answered as Windows looks for the posted one. One that came
    /// before the wait counts. It gives back one message at a time, so that
    /// no stream of them keeps the waiter from its own condition.
    ///
    /// # Errors
    ///
    /// When Windows cannot wait, which it would tell at once again.
    pub fn wait_answering_messages(&self) -> windows::core::Result<()> {
        // SAFETY: the event is open for the wait, owned by `self`.
        let woke = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&[self.handle()]),
                INFINITE,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if woke == WAIT_FAILED {
            return Err(windows::core::Error::from_thread());
        }
        let mut message = MSG::default();
        // SAFETY: `message` outlives the call, which writes it.
        if unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: the message this thread just took.
            unsafe { DispatchMessageW(&raw const message) };
        }
        Ok(())
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}
