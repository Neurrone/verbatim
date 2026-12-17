//! Processes held open by handle, so that a pid names one process and no
//! other for as long as it is held: Windows never gives a process's id to
//! another process while a handle to it is open. The supervisor holds its
//! target applications ([`Target`]), and the supervisor, the focus listener
//! and the outposts hold the processes Verbatim was told to ignore
//! ([`IgnoredProcesses`]).
//!
//! Processes Verbatim was told to ignore entirely: the end-to-end harness
//! names the owner's own Windows Terminal, which must never be read while a
//! test runs on the owner's desktop, since it once crashed inside UI
//! Automation while the suite read it (`books/dev/src/how-to/e2e.md`). Each is held
//! open from the moment it is named, so
//! its pid names that process and no other for as long as Verbatim runs,
//! and a process that later reuses the pid of one that exited is never
//! ignored by mistake.

use std::path::Path;

use crate::ExitRead;

use crate::run::{self, Exit, Opening};
use verbatim_log::{self as log, Category};
use verbatim_win32::process::QueryHandle;
use windows::Win32::Foundation::{E_ACCESSDENIED, HANDLE};
use windows::Win32::System::Threading::{PROCESS_NAME_WIN32, QueryFullProcessImageNameW};
use windows::core::PWSTR;

use verbatim_model::Pid;

/// A target application's process, held open for as long as the supervisor
/// has an outpost for it or remembers its crashes. Windows never gives a
/// process's id to another process while a handle to it is open, so the
/// pid the supervisor knows the target by, and passes to its outpost, names
/// this process and no other for as long as this is held. An outpost holds
/// the processes it names applications by the same way.
#[derive(Debug)]
pub struct Target {
    process: QueryHandle,
}

/// Why a target was not opened.
#[derive(Debug)]
pub enum NotHeld {
    /// No process has that id, or the one that has it has exited.
    Exited,
    /// The process could not be opened to be waited on, so it cannot be
    /// held, and an outpost for it could not tell its exit from another
    /// process's start.
    Denied(windows::core::Error),
}

impl std::fmt::Display for NotHeld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotHeld::Exited => f.write_str("the process has exited"),
            NotHeld::Denied(error) => write!(f, "the process cannot be opened: {error}"),
        }
    }
}

impl Target {
    /// Opens the process `pid` names now, if it is running, to be waited
    /// on, which the one rule for "ended" needs
    /// (`crate::run::Exit`).
    ///
    /// # Errors
    ///
    /// [`NotHeld`] when the process has exited or cannot be opened.
    pub fn open(pid: Pid) -> Result<Self, NotHeld> {
        let process = match run::open(pid) {
            Opening::Opened(process) => process,
            Opening::NoProcess => return Err(NotHeld::Exited),
            Opening::Refused => return Err(NotHeld::Denied(E_ACCESSDENIED.into())),
            Opening::Failed(code) => return Err(NotHeld::Denied(code_error(code))),
        };
        let target = Self { process };
        match run::exit(&target.process) {
            Exit::Exited(_) | Exit::CodeUnread(_) => Err(NotHeld::Exited),
            Exit::Runs => Ok(target),
            // Not known to have exited: held, and judged at each read.
            Exit::WaitFailed(code) => {
                log::handled!(
                    Category::Processes,
                    error = %code_error(code), "a held process's exit could not be read"
                );
                Ok(target)
            }
        }
    }

    /// Whether the process is known to have exited: one whose wait fails
    /// is not, so what serves it is kept until a later read shows it ended.
    #[must_use]
    pub fn known_exited(&self) -> bool {
        let exit = run::exit(&self.process);
        if let Exit::WaitFailed(code) = exit {
            log::handled!(
                Category::Processes,
                error = %code_error(code), "a held process's exit could not be read"
            );
        }
        exit.ended()
    }

    /// Whether the process has exited, and with what code ([`ExitRead`]).
    #[must_use]
    pub fn exit(&self) -> ExitRead {
        ExitRead::of(&self.process)
    }
}

/// The error an `HRESULT` names.
fn code_error(code: i32) -> windows::core::Error {
    windows::core::Error::from(windows::core::HRESULT(code))
}

/// The executable name without its extension, lower-cased, of the process
/// `handle`, open with at least limited query access.
#[must_use]
pub fn stem_of(handle: HANDLE) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut length = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `handle` is open with query access; the buffer outlives the
    // call, which writes at most `length` units.
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &raw mut length,
        )
    }
    .ok()?;
    let path = String::from_utf16_lossy(buffer.get(..usize::try_from(length).ok()?)?);
    Path::new(&path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::to_lowercase)
}

/// Processes to ignore entirely: no fact from them is routed, no outpost is
/// started for them, and Core never takes them as its focus or attention.
#[derive(Debug, Default)]
pub struct IgnoredProcesses {
    held: Vec<(Pid, Target)>,
}

impl IgnoredProcesses {
    /// Holds each process `pids` names that is running now; one that has
    /// exited, or cannot be opened, is left out and logged, as it can
    /// raise no event.
    #[must_use]
    pub fn hold(pids: impl IntoIterator<Item = Pid>) -> Self {
        let mut held: Vec<(Pid, Target)> = Vec::new();
        for pid in pids {
            if held.iter().any(|(known, _)| *known == pid) {
                continue;
            }
            match Target::open(pid) {
                Ok(target) => held.push((pid, target)),
                Err(not_held) => {
                    log::info!(
                        Category::Processes,
                        %pid, %not_held, "a process to ignore is not held"
                    );
                }
            }
        }
        if !held.is_empty() {
            let pids: Vec<u32> = held.iter().map(|(pid, _)| pid.get()).collect();
            log::info!(
                Category::Processes,
                ?pids,
                "these processes are ignored entirely"
            );
        }
        Self { held }
    }

    /// The processes [`IGNORE_PIDS_ENV`] names in this process's
    /// environment, held; none when it is unset.
    ///
    /// # Errors
    ///
    /// A value that is not a list of pids, a harness's mistake.
    pub fn from_env() -> Result<Self, BadPids> {
        Self::parse(std::env::var_os(IGNORE_PIDS_ENV))
    }

    /// The processes `value`, the environment variable's value as read,
    /// names, held open, as [`from_env`](Self::from_env) gives them.
    ///
    /// # Errors
    ///
    /// As [`from_env`](Self::from_env).
    pub fn parse(value: Option<std::ffi::OsString>) -> Result<Self, BadPids> {
        match value.map(std::ffi::OsString::into_string) {
            Some(Ok(list)) => Ok(Self::hold(parse_pids(&list)?)),
            None => Ok(Self::default()),
            Some(Err(value)) => Err(BadPids(value.to_string_lossy().into_owned())),
        }
    }

    /// Whether `pid` names an ignored process.
    #[must_use]
    pub fn contains(&self, pid: Pid) -> bool {
        self.held.iter().any(|(held, _)| *held == pid)
    }

    /// Whether nothing is ignored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The ignored pids, in the order they were held, as the listener's
    /// arguments take them ([`crate::arguments::ListenerArguments`]).
    #[must_use]
    pub fn pids(&self) -> Vec<Pid> {
        self.held.iter().map(|(pid, _)| *pid).collect()
    }
}

pub use verbatim_model::pids::{BadPids, IGNORE_PIDS_ENV, parse_pids};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_pids_parses_and_refuses_one_that_names_no_process() {
        assert_eq!(
            parse_pids(" 12, 345 "),
            Ok(vec![Pid::of::<12>(), Pid::of::<345>()])
        );
        assert_eq!(parse_pids(""), Ok(Vec::new()));
        assert_eq!(parse_pids("12,x"), Err(BadPids("x".to_owned())));
        assert_eq!(parse_pids("12,,345"), Err(BadPids(String::new())));
        assert_eq!(parse_pids("0"), Err(BadPids("0".to_owned())));
    }

    /// A held process that ends with `STILL_ACTIVE`'s code, 259, is told
    /// as exited by its wait, by the one rule for "ended".
    #[test]
    fn a_held_process_ending_with_still_actives_code_has_exited() {
        use std::os::windows::io::AsRawHandle as _;
        use windows::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
        let mut child = std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("started");
        let target =
            Target::open(Pid::known(child.id()).expect("a child")).expect("held while it runs");
        assert!(!target.known_exited());
        assert!(matches!(target.exit(), ExitRead::Running));
        let handle = HANDLE(child.as_raw_handle());
        // SAFETY: the child's own handle, which `child` keeps open.
        unsafe { TerminateProcess(handle, 259) }.expect("ended");
        // SAFETY: the same handle; a bounded wait for its end.
        unsafe { WaitForSingleObject(handle, 5000) };
        assert!(target.known_exited());
        assert!(matches!(target.exit(), ExitRead::Exited(259)));
        let _ = child.wait();
    }

    #[test]
    fn this_process_is_held_and_ignored_and_others_are_not() {
        let own = Pid::known(std::process::id()).expect("this process");
        let ignored = IgnoredProcesses::hold([own, own]);
        assert!(ignored.contains(own));
        assert_eq!(ignored.pids(), [own]);
        assert!(!ignored.contains(Pid::known(own.get() + 4).expect("a process")));
    }
}
