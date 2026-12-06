//! What Windows says of a process by its id, read with local calls: whether
//! it runs, when it was created and its executable, as the readers tell
//! Core of a process they meet (`verbatim_model::peer::Running`).

use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, FILETIME, HANDLE, STILL_ACTIVE};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

/// What Windows says of a process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessRead {
    /// It runs.
    Running {
        /// When Windows says it was created, in its own count of 100
        /// nanoseconds.
        created: u64,
        /// Its executable's full path.
        image: String,
    },
    /// Windows lets this process not open it.
    Refused,
    /// No process has the id, or it has exited.
    Ended,
}

/// What Windows says of process `pid`. Local calls.
#[must_use]
pub fn read_process(pid: u32) -> ProcessRead {
    // SAFETY: OpenProcess with a query-only right fails safely; the handle
    // is closed below.
    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(handle) => handle,
        Err(error) if error.code() == E_ACCESSDENIED => return ProcessRead::Refused,
        Err(_) => return ProcessRead::Ended,
    };
    let read = read_open(handle);
    // SAFETY: the handle opened above, closed once.
    let _ = unsafe { CloseHandle(handle) };
    read
}

/// [`read_process`] of a process just opened.
fn read_open(handle: HANDLE) -> ProcessRead {
    let mut code = 0u32;
    // SAFETY: an open handle with query access and a local out-parameter.
    if unsafe { GetExitCodeProcess(handle, &raw mut code) }.is_err()
        || code != STILL_ACTIVE.0.cast_unsigned()
    {
        return ProcessRead::Ended;
    }
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: an open handle and four local out-parameters.
    if unsafe { GetProcessTimes(handle, created, exited, kernel, user) }.is_err() {
        return ProcessRead::Ended;
    }
    let mut image = [0u16; 1024];
    let mut length = u32::try_from(image.len()).unwrap_or(0);
    let buffer = PWSTR(image.as_mut_ptr());
    // SAFETY: an open handle, and a buffer of the length given.
    if unsafe { QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buffer, &raw mut length) }
        .is_err()
    {
        return ProcessRead::Ended;
    }
    let length = usize::try_from(length).unwrap_or(0).min(image.len());
    ProcessRead::Running {
        created: u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime),
        image: String::from_utf16_lossy(&image[..length]),
    }
}

/// What an application is called, by its executable's path: the file's
/// name without `.exe`, in lower case, such as `explorer`.
#[must_use]
pub fn identity(image: &str) -> String {
    let file = image.rsplit('\\').next().unwrap_or(image);
    file.strip_suffix(".exe").unwrap_or(file).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::{ProcessRead, identity, read_process};

    /// This process runs, and its executable is the test binary's.
    #[test]
    fn this_process_runs() {
        let ProcessRead::Running { image, .. } = read_process(std::process::id()) else {
            panic!("this process does not run");
        };
        let path = std::env::current_exe().expect("this executable");
        assert_eq!(image, path.to_string_lossy());
    }

    /// An id no process has is ended: process ids are multiples of four.
    #[test]
    fn an_unused_id_is_ended() {
        assert_eq!(read_process(3), ProcessRead::Ended);
    }

    #[test]
    fn an_identity_is_the_executables_name() {
        assert_eq!(identity(r"C:\Windows\Explorer.EXE"), "explorer.exe");
        assert_eq!(identity(r"C:\Windows\notepad.exe"), "notepad");
    }
}
