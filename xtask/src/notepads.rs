//! The Notepad processes alive now. A new `notepad.exe` hands its window to
//! a Notepad already running and opens none while that one does not answer
//! (`books/dev/src/how-to/troubleshooting.md`), so a scenario with a Notepad
//! fixture names them rather than only timing out. Every session's are
//! named: Microsoft documents no scope for Notepad's hand-off, and a
//! refusal over another session's Notepad costs a run, where a missed one
//! costs a 30 s wait that says nothing.

use std::fmt;

use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_FILES, FILETIME, SYSTEMTIME};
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
    let walked = loop {
        if let Err(error) = next {
            break if error.code() == ERROR_NO_MORE_FILES.to_hresult() {
                Ok(())
            } else {
                Err(format!("the process list: {error}"))
            };
        }
        match is_notepad(&entry.szExeFile) {
            Ok(true) => found.push(Notepad {
                pid: entry.th32ProcessID,
                started: started(entry.th32ProcessID),
            }),
            Ok(false) => {}
            Err(error) => break Err(format!("process {}: {error}", entry.th32ProcessID)),
        }
        // SAFETY: as above.
        next = unsafe { Process32NextW(snapshot, &raw mut entry) };
    };
    // SAFETY: the snapshot is this function's.
    let _ = unsafe { CloseHandle(snapshot) };
    walked.map(|()| found)
}

/// Whether a process's file name, as the process list writes it, ended by
/// a NUL, is Notepad's.
fn is_notepad(exe: &[u16]) -> Result<bool, String> {
    let length = exe.iter().position(|unit| *unit == 0);
    let length = length.ok_or("its file name has no end")?;
    let name = String::from_utf16_lossy(&exe[..length]);
    Ok(name.eq_ignore_ascii_case("notepad.exe"))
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

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::SYSTEMTIME;

    use super::{Notepad, Started, is_notepad, listed};

    /// A file name as the process list writes it: ended by a NUL, with
    /// what was there before after it.
    fn exe(name: &str) -> Vec<u16> {
        name.encode_utf16().chain([0, u16::from(b'x')]).collect()
    }

    #[test]
    fn notepad_is_told_by_its_whole_file_name_in_any_case() {
        assert_eq!(is_notepad(&exe("Notepad.exe")), Ok(true));
        assert_eq!(is_notepad(&exe("notepad.exe")), Ok(true));
        assert_eq!(is_notepad(&exe("NOTEPAD.EXE")), Ok(true));
        assert_eq!(is_notepad(&exe("notepad.exe.bak")), Ok(false));
        assert_eq!(is_notepad(&exe("anotepad.exe")), Ok(false));
        assert_eq!(is_notepad(&exe("")), Ok(false));
        let unended: Vec<u16> = "notepad.exe".encode_utf16().collect();
        let why = "its file name has no end".to_owned();
        assert_eq!(is_notepad(&unended), Err(why));
    }

    /// A process whose file is called `notepad.exe` is found, whatever it
    /// runs: here `ping`, which ends by itself within 30 s if the test
    /// fails before ending it.
    #[test]
    fn a_running_notepad_is_found() {
        let folder = std::env::temp_dir().join(format!("xtask-notepads-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let notepad = folder.join("notepad.exe");
        let system = std::env::var_os("SystemRoot").expect("Windows' folder");
        let ping = std::path::Path::new(&system).join(r"System32\PING.EXE");
        std::fs::copy(ping, &notepad).expect("a copy of ping");
        let mut child = std::process::Command::new(&notepad)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("it starts");
        let found = super::live();
        child.kill().expect("it ends");
        child.wait().expect("it ended");
        std::fs::remove_dir_all(&folder).expect("the folder goes");
        let found = found.expect("the process list");
        assert!(
            found.iter().any(|one| one.pid == child.id()),
            "{}",
            listed("found:", &found)
        );
    }

    #[test]
    fn each_notepad_is_listed_with_its_process_and_start() {
        let at = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 7,
            wHour: 4,
            wMinute: 5,
            wSecond: 6,
            ..Default::default()
        };
        let notepads = [
            Notepad {
                pid: 1234,
                started: Started::At(at),
            },
            Notepad {
                pid: 99,
                started: Started::Unknown("Access is denied.".to_owned()),
            },
        ];
        assert_eq!(
            listed("alive:", &notepads),
            "alive:\n  Notepad.exe pid 1234, started 2026-12-07 04:05:06 UTC\n  \
             Notepad.exe pid 99, start time unknown: Access is denied."
        );
        assert_eq!(listed("alive:", &[]), "alive:");
    }
}
