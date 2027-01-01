//! The one rule for whether a process or a run of a program has ended, over
//! [`ProcessApi`]'s answers. Unlike the bodies that take their API as
//! [`Witnessed`](crate::api::Witnessed), it is also asked with no recording:
//! of a process by its id by `verbatim_win32::run`, and of a held child by
//! `verbatim_process::ExitRead`.

use verbatim_model::Pid;

use crate::api::ProcessApi;

/// `E_ACCESSDENIED`: Windows will not let this process open another.
const E_ACCESSDENIED: i32 = 0x8007_0005_u32.cast_signed();
/// `ERROR_INVALID_PARAMETER` as an `HRESULT`: `OpenProcess`'s answer for
/// an id no process holds.
const INVALID_PARAMETER: i32 = 0x8007_0057_u32.cast_signed();

/// A process as read: the one rule of what its reads say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessState {
    /// It runs.
    Running {
        /// When Windows says it was created, in its own count of 100 ns.
        created: u64,
        /// Its executable's path as it started, by its device.
        image: String,
    },
    /// Windows lets this process not open it.
    Refused,
    /// No process has the id, or it has exited.
    Ended,
    /// A call failed with this code, which says nothing of whether it runs.
    Failed(i32),
}

/// What a run of a program is, by the one rule for "ended":
/// it has ended when its id opens
/// no process, or opens one created at another time, or a wait of zero on
/// it is signalled; otherwise it runs. A wait, not the exit code, since a
/// process may exit with `STILL_ACTIVE`'s code, 259.
#[derive(Debug)]
pub enum RunState<P> {
    /// It runs: the process, opened, which the caller holds, reads or drops.
    Runs(P),
    /// It has ended, or its id names another run.
    Ended,
    /// Windows lets this process not open it.
    Refused,
    /// A call failed with this code, which says nothing of whether it runs.
    Failed(i32),
}

/// What a process held open says of its exit, by the one rule for "ended"
/// ([`RunState`]): a wait of zero on it, and only once that is signalled,
/// its exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The wait was not signalled: it runs.
    Runs,
    /// The wait was signalled, and it exited with this code.
    Exited(u32),
    /// The wait was signalled, so it has exited, but the read of its code
    /// failed with this code.
    CodeUnread(i32),
    /// The wait failed with this code, which says nothing of whether it
    /// runs.
    WaitFailed(i32),
}

impl Exit {
    /// Whether the process is known to have exited.
    #[must_use]
    pub const fn ended(self) -> bool {
        matches!(self, Self::Exited(_) | Self::CodeUnread(_))
    }
}

/// What `process`, held open, says of its exit ([`Exit`]).
///
/// # Errors
///
/// A read's miss.
pub fn exit<A: ProcessApi>(api: &mut A, process: &A::Process) -> Result<Exit, A::Miss> {
    Ok(match api.has_exited(process)? {
        Ok(false) => Exit::Runs,
        Ok(true) => match api.exit_code(process)? {
            Ok(code) => Exit::Exited(code),
            Err(code) => Exit::CodeUnread(code),
        },
        Err(code) => Exit::WaitFailed(code),
    })
}

/// An opening of a process: the process, or what its failure says.
#[derive(Debug)]
pub enum Opening<P> {
    /// It opened.
    Opened(P),
    /// Windows lets this process not open it.
    Refused,
    /// No process has the id.
    NoProcess,
    /// The open failed with this code.
    Failed(i32),
}

/// Opens process `pid`, its failure read by its code.
///
/// # Errors
///
/// A read's miss.
pub fn opening<A: ProcessApi>(api: &mut A, pid: Pid) -> Result<Opening<A::Process>, A::Miss> {
    Ok(match api.open(&pid)? {
        Ok(process) => Opening::Opened(process),
        Err(E_ACCESSDENIED) => Opening::Refused,
        Err(INVALID_PARAMETER) => Opening::NoProcess,
        Err(code) => Opening::Failed(code),
    })
}

/// What the run of process `pid` created at `created`, in Windows' own count
/// of 100 ns, is, read through `api` by the one rule for "ended"
/// ([`RunState`]).
///
/// # Errors
///
/// A read's miss.
pub fn run_state<A: ProcessApi>(
    api: &mut A,
    pid: Pid,
    created: u64,
) -> Result<RunState<A::Process>, A::Miss> {
    let process = match opening(api, pid)? {
        Opening::Opened(process) => process,
        Opening::Refused => return Ok(RunState::Refused),
        Opening::NoProcess => return Ok(RunState::Ended),
        Opening::Failed(code) => return Ok(RunState::Failed(code)),
    };
    match api.created(&process)? {
        Ok(read) if read == created => {}
        Ok(_) => return Ok(RunState::Ended),
        Err(code) => return Ok(RunState::Failed(code)),
    }
    Ok(match api.has_exited(&process)? {
        Ok(true) => RunState::Ended,
        Ok(false) => RunState::Runs(process),
        Err(code) => RunState::Failed(code),
    })
}

/// What process `pid` is, read through `api` by the same rule as
/// [`run_state`], its run not yet known: opened, waited on with a wait of
/// zero, its creation time and image read, and closed as its object drops.
///
/// # Errors
///
/// A read's miss.
pub fn process_state<A: ProcessApi>(api: &mut A, pid: Pid) -> Result<ProcessState, A::Miss> {
    let process = match opening(api, pid)? {
        Opening::Opened(process) => process,
        Opening::Refused => return Ok(ProcessState::Refused),
        Opening::NoProcess => return Ok(ProcessState::Ended),
        Opening::Failed(code) => return Ok(ProcessState::Failed(code)),
    };
    match api.has_exited(&process)? {
        Ok(true) => return Ok(ProcessState::Ended),
        Ok(false) => {}
        Err(code) => return Ok(ProcessState::Failed(code)),
    }
    let created = match api.created(&process)? {
        Ok(created) => created,
        Err(code) => return Ok(ProcessState::Failed(code)),
    };
    Ok(match api.image(&process)? {
        Ok(image) => ProcessState::Running {
            created,
            image: image.lossy(),
        },
        Err(code) => ProcessState::Failed(code),
    })
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use crate::api::{Misses, ProcessObjects};
    use crate::utf16::Utf16;

    use super::*;

    /// A process API scripted with one process's answers.
    #[derive(Debug)]
    struct OneProcess {
        open: Result<(), i32>,
        /// A wait of zero's answer: whether it is signalled.
        exited: Result<bool, i32>,
        created: Result<u64, i32>,
        image: Result<&'static str, i32>,
        /// The exit code's answer.
        code: Result<u32, i32>,
    }

    impl Misses for OneProcess {
        type Miss = Infallible;
    }

    impl ProcessObjects for OneProcess {
        type Process = ();
    }

    impl ProcessApi for OneProcess {
        fn open(&mut self, _: &Pid) -> Result<Result<(), i32>, Infallible> {
            Ok(self.open)
        }

        fn exit_code(&mut self, (): &()) -> Result<Result<u32, i32>, Infallible> {
            assert!(
                matches!(self.exited, Ok(true)),
                "an exit code is read only once a wait is signalled"
            );
            Ok(self.code)
        }

        fn created(&mut self, (): &()) -> Result<Result<u64, i32>, Infallible> {
            Ok(self.created)
        }

        fn image(&mut self, (): &()) -> Result<Result<Utf16, i32>, Infallible> {
            Ok(self.image.map(Utf16::from))
        }

        fn has_exited(&mut self, (): &()) -> Result<Result<bool, i32>, Infallible> {
            Ok(self.exited)
        }

        fn integrity(&mut self, (): &()) -> Result<Option<u32>, Infallible> {
            unreachable!("no rule here reads a level")
        }
    }

    fn state(api: OneProcess) -> ProcessState {
        match process_state(&mut { api }, Pid::of::<4>()) {
            Ok(state) => state,
            Err(never) => match never {},
        }
    }

    /// What `run_state` says of the run created at 7, with its process
    /// dropped.
    fn run(api: OneProcess) -> RunState<()> {
        match run_state(&mut { api }, Pid::of::<4>(), 7) {
            Ok(state) => state,
            Err(never) => match never {},
        }
    }

    fn opened(exited: Result<bool, i32>, created: Result<u64, i32>) -> OneProcess {
        OneProcess {
            open: Ok(()),
            exited,
            created,
            image: Ok("C:\\x.exe"),
            code: Ok(259),
        }
    }

    fn held(exited: Result<bool, i32>, code: Result<u32, i32>) -> Exit {
        let mut api = OneProcess {
            code,
            ..opened(exited, Ok(7))
        };
        match exit(&mut api, &()) {
            Ok(exit) => exit,
            Err(never) => match never {},
        }
    }

    /// A held process's exit by the same rule: the wait says whether it
    /// ended, and a code of 259, `STILL_ACTIVE`'s, after a signalled wait is
    /// an exit with that code.
    #[test]
    fn a_held_process_has_exited_only_when_its_wait_is_signalled() {
        assert_eq!(held(Ok(false), Ok(259)), Exit::Runs);
        assert_eq!(held(Ok(true), Ok(259)), Exit::Exited(259));
        assert_eq!(held(Ok(true), Ok(0)), Exit::Exited(0));
        assert_eq!(held(Ok(true), Err(-3)), Exit::CodeUnread(-3));
        assert_eq!(held(Err(-4), Ok(0)), Exit::WaitFailed(-4));
        assert!(Exit::Exited(259).ended() && Exit::CodeUnread(-3).ended());
        assert!(!Exit::Runs.ended() && !Exit::WaitFailed(-4).ended());
    }

    fn unopened(code: i32) -> OneProcess {
        OneProcess {
            open: Err(code),
            ..opened(Ok(false), Ok(7))
        }
    }

    #[test]
    fn a_process_read_says_what_its_calls_answered() {
        assert_eq!(
            state(opened(Ok(false), Ok(7))),
            ProcessState::Running {
                created: 7,
                image: "C:\\x.exe".to_owned()
            }
        );
        assert_eq!(state(unopened(E_ACCESSDENIED)), ProcessState::Refused);
        assert_eq!(state(unopened(INVALID_PARAMETER)), ProcessState::Ended);
        assert_eq!(state(unopened(-9)), ProcessState::Failed(-9));
        assert_eq!(state(opened(Ok(true), Ok(7))), ProcessState::Ended);
        assert_eq!(state(opened(Err(-4), Ok(7))), ProcessState::Failed(-4));
        assert_eq!(state(opened(Ok(false), Err(-5))), ProcessState::Failed(-5));
        assert_eq!(
            state(OneProcess {
                image: Err(-6),
                ..opened(Ok(false), Ok(7))
            }),
            ProcessState::Failed(-6)
        );
    }

    /// The one rule for "ended": no process, another run, or a signalled
    /// wait; a process still running whose exit code would be 259 is told
    /// by its wait alone.
    #[test]
    fn a_run_has_ended_when_it_opens_no_process_another_run_or_a_signalled_one() {
        assert!(matches!(run(opened(Ok(false), Ok(7))), RunState::Runs(())));
        assert!(matches!(run(opened(Ok(true), Ok(7))), RunState::Ended));
        assert!(matches!(run(opened(Ok(false), Ok(8))), RunState::Ended));
        assert!(matches!(run(unopened(INVALID_PARAMETER)), RunState::Ended));
        assert!(matches!(run(unopened(E_ACCESSDENIED)), RunState::Refused));
        assert!(matches!(run(unopened(-9)), RunState::Failed(-9)));
        assert!(matches!(
            run(opened(Ok(false), Err(-5))),
            RunState::Failed(-5)
        ));
        assert!(matches!(run(opened(Err(-4), Ok(7))), RunState::Failed(-4)));
    }
}
