//! What a Windows call takes and gives, as Rust's own types: a handle, a count,
//! a wait's time and an error.

use std::io;
use std::os::windows::io::{AsRawHandle as _, OwnedHandle};
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;

// Every target Verbatim builds for has a `usize` at least as wide as a
// `u32`, which `usize_from` relies on.
const _: () = assert!(usize::BITS >= u32::BITS);

/// A handle's raw value for a Windows call.
#[must_use]
pub fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// A `u32` from Windows (a byte count, a size or an attribute number) as a
/// `usize`, which holds every `u32` on the targets Verbatim builds for (a
/// compile-time check above); saturating at `usize::MAX` on any other.
#[must_use]
pub fn usize_from(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// `timeout` in the whole milliseconds a system wait takes, rounded up:
/// rounded down, a wait of less than a millisecond would be none, and a
/// caller looping to a deadline would spin. The system may still end a wait
/// up to a clock tick early, which [`crate::event::wait_any`] waits out.
/// Capped below `INFINITE`, which would wait for ever.
#[must_use]
pub fn wait_milliseconds(timeout: Duration) -> u32 {
    u32::try_from(timeout.as_micros().div_ceil(1_000)).unwrap_or(u32::MAX - 1)
}

/// A Windows error as an I/O error with its Win32 code, so its kind (a
/// broken pipe, say) is known.
#[must_use]
pub fn win32_error(error: windows::core::Error) -> io::Error {
    let code = error.code().0.cast_unsigned();
    // HRESULT_FROM_WIN32: facility 7, the Win32 code in the low 16 bits.
    if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error(i32::try_from(code & 0xFFFF).unwrap_or(0))
    } else {
        io::Error::other(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A timeout is waited in whole milliseconds rounded up, so a wait for
    /// a deadline less than a millisecond away waits rather than returning
    /// at once, and a caller looping to a deadline never spins.
    #[test]
    fn a_timeout_is_rounded_up_to_whole_milliseconds() {
        assert_eq!(wait_milliseconds(Duration::ZERO), 0);
        assert_eq!(wait_milliseconds(Duration::from_micros(1)), 1);
        assert_eq!(wait_milliseconds(Duration::from_micros(999)), 1);
        assert_eq!(wait_milliseconds(Duration::from_millis(1)), 1);
        assert_eq!(wait_milliseconds(Duration::from_micros(1_001)), 2);
        assert_eq!(wait_milliseconds(Duration::MAX), u32::MAX - 1);
    }
}
