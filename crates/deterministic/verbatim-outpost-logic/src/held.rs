//! The program an outpost holds for its life, so that its run's id names no other
//! process.

use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_reader_process::shell::Stop;
use verbatim_window_facts::answers::{ExeName, exe_name};
use verbatim_windows_calls::api::{ProcessApi, Witnessed};
use verbatim_windows_calls::ended::{RunState, run_state};

/// Why an outpost could not hold the program's run it was assigned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unheld {
    /// Its run has ended, or its process is another run.
    Gone,
    /// Windows refused the opening.
    Refused,
    /// A call failed, with its `HRESULT`.
    Failed(i32),
    /// A read the recording does not hold, which only the replay gives.
    Missed(verbatim_windows_calls::api::Missed),
}

impl Unheld {
    /// How the outpost's root stops: it ends as `ProgramGone` for a run that
    /// has ended, as when the program exits and its id is given to another
    /// process while the outpost starts, and as `StartFailed` for one not
    /// opened, since Core opened the same run just before and it may still
    /// run. A read the recording does not hold is no end of the outpost's
    /// ([`Stop::Unread`]).
    #[must_use]
    pub(crate) const fn stop(self) -> Stop {
        match self {
            Self::Gone => Stop::Ends(ReaderEnd::ProgramGone),
            Self::Refused | Self::Failed(_) => Stop::Ends(ReaderEnd::StartFailed),
            Self::Missed(missed) => Stop::Unread(missed),
        }
    }
}

/// The file name of the program an outpost holds as `held`, read once for
/// its log and as the program's name; one Windows does not give is [`ExeName::Unread`].
///
/// # Errors
///
/// A read the recording does not hold, a replay's alone.
pub(crate) fn held_exe<A: ProcessApi + Witnessed>(
    api: &mut A,
    held: &A::Process,
) -> Result<ExeName, verbatim_windows_calls::api::Missed> {
    exe_name(api, held).map_err(Into::into)
}

/// Holds the program's run an outpost was assigned, `run`, by the one rule
/// for "ended": the process, opened, which the outpost holds for its life,
/// so that the run's id names no other process.
///
/// # Errors
///
/// Why it is not held.
pub(crate) fn hold_run<A: ProcessApi + Witnessed>(
    api: &mut A,
    run: verbatim_protocol::peer::ProcessRun,
) -> Result<A::Process, Unheld> {
    match run_state(api, run.pid, run.created) {
        Ok(RunState::Runs(process)) => Ok(process),
        Ok(RunState::Ended) => Err(Unheld::Gone),
        Ok(RunState::Refused) => Err(Unheld::Refused),
        Ok(RunState::Failed(code)) => Err(Unheld::Failed(code)),
        Err(miss) => Err(Unheld::Missed(miss.into())),
    }
}
