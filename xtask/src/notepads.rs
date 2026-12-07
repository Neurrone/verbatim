//! The Notepad processes alive now. A new `notepad.exe` hands its window to
//! a Notepad already running and opens none while that one does not answer
//! (`books/dev/src/how-to/troubleshooting.md`), so a scenario with a Notepad
//! fixture names them rather than only timing out.

use std::fmt;

use windows::Win32::Foundation::{CloseHandle, FILETIME, SYSTEMTIME};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Time::FileTimeToSystemTime;

/// A live `Notepad.exe`.
pub struct Notepad {
    pid: u32,
    started: Started,
}

/// When a process started, as Windows answers it.
enum Started {
    /// In UTC.
    At(SYSTEMTIME),
    /// Windows did not tell, with its error.
    Unknown(String),
}

impl fmt::Display for Notepad {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Notepad.exe pid {}, ", self.pid)?;
        match &self.started {
            Started::At(at) => write!(
                formatter,
                "started {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
                at.wYear, at.wMonth, at.wDay, at.wHour, at.wMinute, at.wSecond
            ),
            Started::Unknown(error) => write!(formatter, "start time unknown: {error}"),
        }
    }
}

/// Every `Notepad.exe` alive now.
///
/// # Errors
///
/// When the process list cannot be read.
pub fn live() -> Result<Vec<Notepad>, String> {
    // SAFETY: takes a snapshot; no pointer is passed.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map_err(|error| format!("the process list: {error}"))?;
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).expect("a small struct"),
        ..Default::default()
    };
    let mut found = Vec::new();
    // SAFETY: `entry` is sized as the call requires and outlives it.
    let mut next = unsafe { Process32FirstW(snapshot, &raw mut entry) };
    while next.is_ok() {
        let length = entry.szExeFile.iter().position(|unit| *unit == 0);
        let name = String::from_utf16_lossy(&entry.szExeFile[..length.unwrap_or(0)]);
        if name.eq_ignore_ascii_case("notepad.exe") {
            found.push(Notepad {
                pid: entry.th32ProcessID,
                started: started(entry.th32ProcessID),
            });
        }
        // SAFETY: as above.
        next = unsafe { Process32NextW(snapshot, &raw mut entry) };
    }
    // SAFETY: the snapshot is this function's.
    let _ = unsafe { CloseHandle(snapshot) };
    Ok(found)
}

/// When process `pid` started.
fn started(pid: u32) -> Started {
    // SAFETY: opens a process by id; no pointer is passed.
    let process = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(process) => process,
        Err(error) => return Started::Unknown(error.to_string()),
    };
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: each pointer is to a local that outlives the call.
    let read = unsafe {
        GetProcessTimes(
            process,
            &raw mut *created,
            &raw mut *exited,
            &raw mut *kernel,
            &raw mut *user,
        )
    };
    // SAFETY: the handle is this function's.
    let _ = unsafe { CloseHandle(process) };
    if let Err(error) = read {
        return Started::Unknown(error.to_string());
    }
    let mut at = SYSTEMTIME::default();
    // SAFETY: both pointers are to locals that outlive the call.
    match unsafe { FileTimeToSystemTime(&raw const times[0], &raw mut at) } {
        Ok(()) => Started::At(at),
        Err(error) => Started::Unknown(error.to_string()),
    }
}

/// The processes, one to a line after `heading`.
#[must_use]
pub fn listed(heading: &str, notepads: &[Notepad]) -> String {
    let lines = notepads.iter().map(|notepad| format!("\n  {notepad}"));
    format!("{heading}{}", lines.collect::<String>())
}
