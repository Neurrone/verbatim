//! This process's own run, as the protocol names it.

use verbatim_protocol::peer::ProcessRun;
use verbatim_win32::run::{ProcessRead, read_process, this_process};

/// This process's own run; none where Windows does not say when it began. Local calls.
#[must_use]
pub fn own_run() -> Option<ProcessRun> {
    let pid = this_process();
    match read_process(pid) {
        ProcessRead::Running { created, .. } => Some(ProcessRun { pid, created }),
        ProcessRead::Refused | ProcessRead::Ended | ProcessRead::Failed(_) => None,
    }
}
