//! A high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`),
//! whose resolution is well under a millisecond, rather than the system
//! timer's 15.6 ms tick: the recording process's frame slots wait on it
//! (`docs/design/recording.md`, section 7.5).

use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
    TIMER_ALL_ACCESS, WaitForSingleObject,
};
use windows::core::PCWSTR;

/// A high-resolution timer, used by one thread.
#[derive(Debug)]
pub struct HighResolution(OwnedHandle);

impl HighResolution {
    /// A new timer.
    ///
    /// # Errors
    ///
    /// The timer could not be made.
    pub fn new() -> io::Result<Self> {
        // SAFETY: no attributes and no name; documented flags and rights;
        // the handle is owned below.
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        }
        .map_err(io::Error::from)?;
        // SAFETY: a valid handle just made, owned by nothing else.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(timer.0) }))
    }

    /// Returns once `after` has passed; at once for none.
    ///
    /// # Errors
    ///
    /// The timer could not be set or waited on.
    pub fn wait(&self, after: Duration) -> io::Result<()> {
        if after.is_zero() {
            return Ok(());
        }
        let timer = HANDLE(self.0.as_raw_handle());
        // Relative due times are negative, in 100-nanosecond units.
        let relative = -i64::try_from(after.as_nanos() / 100).unwrap_or(i64::MAX);
        // SAFETY: the live timer this value owns; the due time is read
        // during the call only; no completion routine.
        unsafe { SetWaitableTimer(timer, &raw const relative, 0, None, None, false) }
            .map_err(io::Error::from)?;
        // SAFETY: waits on the live timer just set.
        if unsafe { WaitForSingleObject(timer, INFINITE) } == WAIT_OBJECT_0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}
