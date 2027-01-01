//! An event one process makes and another it starts inherits: the events of
//! a Core's run, of a recording's and of a crash.

use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::time::Duration;

use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForSingleObject};

use crate::values::{raw, win32_error};

/// A manual-reset event, unnamed, handed from its maker to a process it
/// starts.
#[derive(Debug)]
pub struct Signal(OwnedHandle);

impl Signal {
    /// A new event, not set, that no other process can open by name.
    ///
    /// # Errors
    ///
    /// The error of an event that cannot be made.
    pub fn new() -> io::Result<Self> {
        // SAFETY: a manual-reset event, unnamed, not set, with default
        // security; owned below.
        let event = unsafe { CreateEventW(None, true, false, None) }.map_err(win32_error)?;
        // SAFETY: a valid handle just made, owned by nothing else.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(event.0) }))
    }

    /// `event`, taken already from a link's argument.
    ///
    /// # Safety
    ///
    /// `event` must be a manual-reset event's handle, with the rights to set
    /// it and to wait on it: of any other handle every call here fails or
    /// answers for what it is no signal of.
    #[must_use]
    pub const unsafe fn owned(event: OwnedHandle) -> Self {
        Self(event)
    }

    /// Takes an event this process inherited, as its value.
    ///
    /// # Safety
    ///
    /// `value` must be an event this process inherited and that nothing
    /// else owns, taken once.
    ///
    /// # Errors
    ///
    /// The value names no open handle.
    pub unsafe fn inherited(value: usize) -> io::Result<Self> {
        // SAFETY: the caller's promise.
        Ok(Self(unsafe { crate::inheriting::take_inherited(value) }?))
    }

    /// Sets it.
    ///
    /// # Errors
    ///
    /// The error of a set that failed.
    pub fn set(&self) -> io::Result<()> {
        // SAFETY: the event this value owns.
        unsafe { SetEvent(raw(&self.0)) }.map_err(win32_error)
    }

    /// Resets it.
    ///
    /// # Errors
    ///
    /// The error of a reset that failed.
    pub fn reset(&self) -> io::Result<()> {
        // SAFETY: the event this value owns.
        unsafe { ResetEvent(raw(&self.0)) }.map_err(win32_error)
    }

    /// Whether it is set, read with a zero wait.
    #[must_use]
    pub fn is_set(&self) -> bool {
        // SAFETY: the event this value owns; a zero wait only reads it.
        unsafe { WaitForSingleObject(raw(&self.0), 0) == WAIT_OBJECT_0 }
    }

    /// Waits up to `within` for it to be set, and says whether it is.
    ///
    /// # Errors
    ///
    /// The wait's error.
    pub fn wait(&self, within: Duration) -> io::Result<bool> {
        let limit = u32::try_from(within.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the event this value owns.
        match unsafe { WaitForSingleObject(raw(&self.0), limit) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// Its handle, for a wait.
    #[must_use]
    pub const fn handle(&self) -> &OwnedHandle {
        &self.0
    }
}
