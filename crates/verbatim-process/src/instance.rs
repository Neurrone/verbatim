//! Whether a Verbatim runs in this session: it holds a named mutex while it
//! does.

use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND};
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::core::{PCWSTR, Result, w};

/// The mutex a running Verbatim holds.
pub const MUTEX: PCWSTR = w!(r"Local\Verbatim");

/// Whether a Verbatim runs in this session.
///
/// # Errors
///
/// Returns an error if Windows cannot say.
pub fn is_running() -> Result<bool> {
    exists(MUTEX)
}

fn exists(mutex: PCWSTR) -> Result<bool> {
    // SAFETY: a NUL-terminated name.
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, mutex) } {
        Ok(opened) => {
            // SAFETY: the handle just opened, closed once.
            unsafe { CloseHandle(opened) }?;
            Ok(true)
        }
        Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(false),
        // It is there, held by a Verbatim with more rights.
        Err(error) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => Ok(true),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::HSTRING;

    use super::*;

    #[test]
    fn a_mutex_exists_while_it_is_held() {
        let name = HSTRING::from(format!(r"Local\verbatim-test-{}", std::process::id()));
        let name = PCWSTR(name.as_ptr());
        assert_eq!(exists(name), Ok(false));
        // SAFETY: a NUL-terminated name.
        let held = unsafe { CreateMutexW(None, false, name) }.expect("a mutex");
        assert_eq!(exists(name), Ok(true));
        // SAFETY: the handle just made, closed once.
        unsafe { CloseHandle(held) }.expect("closes");
        assert_eq!(exists(name), Ok(false));
    }
}
