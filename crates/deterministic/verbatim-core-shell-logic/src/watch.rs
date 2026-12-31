//! What Core's shell does to learn of a program's exit: the one body that opens
//! the program and says whether its exit is waited for, live and in the replay.

use verbatim_protocol::peer::ProcessRun;
use verbatim_windows_calls::api::{Hands, ProcessApi, Stamped, Witnessed};
use verbatim_windows_calls::ended::{RunState, run_state};

use crate::inbox::{Item, Parts};

/// What the opening of a program to watch came to.
#[derive(Debug)]
pub enum Watch<A, P: Parts> {
    /// It runs: the process, opened, whose exit is to be waited for.
    Runs(A),
    /// It was gone: the item that tells Core so, its line written, for Core's
    /// inbox.
    Gone(Stamped<Item<P>>),
    /// Windows lets this process not open it, so its exit is never told.
    Refused,
    /// A call failed with this code, so its exit is never told.
    Failed(i32),
}

/// Opens `run` through `api`, by the one rule for "ended".
///
/// # Errors
///
/// A call's miss.
pub fn watch<P: Parts, A: ProcessApi + Witnessed>(
    api: &mut A,
    run: ProcessRun,
    by: &impl Hands,
) -> Result<Watch<A::Process, P>, A::Miss> {
    Ok(match run_state(api, run.pid, run.created)? {
        RunState::Runs(process) => Watch::Runs(process),
        RunState::Ended => Watch::Gone(by.send(Item::ProgramGone(run))),
        RunState::Refused => Watch::Refused,
        RunState::Failed(code) => Watch::Failed(code),
    })
}
