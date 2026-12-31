//! What Windows says of a process by its id, and whether a run has ended,
//! by the one rule for "ended" (`verbatim_windows_calls::ended`) over
//! `verbatim_win32::process::Live`'s local calls, unrecorded:
//! for a held child, whose exit its owner's own line holds, a process's own start and
//! what a launch asks before its recorder starts.

use verbatim_model::Pid;
use verbatim_protocol::peer::ProcessRun;
use verbatim_win32::process::{Live, QueryHandle};
use verbatim_windows_calls::ended as rule;
pub use verbatim_windows_calls::ended::Exit;

/// What Windows says of a process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessRead {
    /// It runs.
    Running {
        /// When Windows says it was created, in its own count of 100
        /// nanoseconds.
        created: u64,
        /// Its executable's path as it started, by its device.
        image: String,
    },
    /// Windows lets this process not open it.
    Refused,
    /// No process has the id, or it has exited.
    Ended,
    /// A call failed that says nothing of whether it runs: the process may
    /// still run, so this is no end.
    Failed(windows::core::Error),
}

/// What `process`, held open, says of its exit, by the one rule for
/// "ended" over `Live`'s calls, unrecorded. Local.
#[must_use]
pub(crate) fn exit(process: &QueryHandle) -> Exit {
    match rule::exit(&mut Live, process) {
        Ok(exit) => exit,
        Err(never) => match never {},
    }
}

/// This process, whose id Windows gives.
///
/// # Panics
///
/// Never: no running program's id is 0.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "0 is the idle process's id, never a running program's own"
)]
pub fn this_process() -> Pid {
    Pid::known(std::process::id()).expect("this process has an id")
}

/// This process's own run; none where Windows does not say when it began. Local calls.
#[must_use]
pub fn own_run() -> Option<ProcessRun> {
    let pid = this_process();
    match read_process(pid) {
        ProcessRead::Running { created, .. } => Some(ProcessRun { pid, created }),
        ProcessRead::Refused | ProcessRead::Ended | ProcessRead::Failed(_) => None,
    }
}

/// What Windows says of process `pid`. Local calls.
#[must_use]
pub fn read_process(pid: Pid) -> ProcessRead {
    use rule::{ProcessState, process_state};
    let state = match process_state(&mut Live, pid) {
        Ok(state) => state,
        Err(never) => match never {},
    };
    match state {
        ProcessState::Running { created, image } => ProcessRead::Running { created, image },
        ProcessState::Refused => ProcessRead::Refused,
        ProcessState::Ended => ProcessRead::Ended,
        ProcessState::Failed(code) => {
            ProcessRead::Failed(windows::core::Error::from(windows::core::HRESULT(code)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Live, ProcessRead, QueryHandle, read_process, rule, this_process};
    use verbatim_model::Pid;
    use verbatim_windows_calls::ended::RunState;

    /// What the process `pid`, created at `created`, is by the one rule.
    fn run_state(pid: Pid, created: u64) -> RunState<QueryHandle> {
        let Ok(state) = rule::run_state(&mut Live, pid, created);
        state
    }

    /// This process runs, and its executable is the test binary's.
    #[test]
    fn this_process_runs() {
        let ProcessRead::Running { image, .. } = read_process(this_process()) else {
            panic!("this process does not run");
        };
        let path = std::env::current_exe().expect("this executable");
        let file = path.file_name().expect("its file's name");
        let read = image.rsplit('\\').next().expect("a last part");
        assert_eq!(read, file.to_string_lossy());
    }

    /// An id no process has is ended: process ids are multiples of four.
    #[test]
    fn an_unused_id_is_ended() {
        assert_eq!(read_process(Pid::of::<3>()), ProcessRead::Ended);
    }

    /// Windows' `sort`, which runs until its input is closed, and its
    /// creation time.
    fn sort() -> (std::process::Child, u64) {
        let child = std::process::Command::new("sort.exe")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("a child");
        let ProcessRead::Running { created, .. } =
            read_process(Pid::known(child.id()).expect("a child"))
        else {
            panic!("the child does not run");
        };
        (child, created)
    }

    /// This process's own run reads as running, with the level its token
    /// gives; an id no process has, and a creation time not its own, read as
    /// ended.
    #[test]
    fn a_run_is_read_on_its_own_handle() {
        let ProcessRead::Running { created, .. } = read_process(this_process()) else {
            panic!("this process does not run");
        };
        let RunState::Runs(process) = run_state(this_process(), created) else {
            panic!("this process's run does not read as running");
        };
        assert_eq!(
            verbatim_windows_calls::api::ProcessApi::integrity(&mut Live, &process),
            Ok(verbatim_win32::integrity::own_integrity())
        );
        assert!(matches!(
            run_state(Pid::of::<3>(), created),
            RunState::Ended
        ));
        assert!(matches!(
            run_state(this_process(), created + 1),
            RunState::Ended
        ));
    }

    /// A run that has exited reads as ended while a handle to it is still
    /// open, as the test's `Child` holds one until it is dropped, though its
    /// creation time still reads.
    #[test]
    fn an_exited_run_whose_handle_is_held_is_gone() {
        let (mut child, created) = sort();
        drop(child.stdin.take());
        child.wait().expect("the child ends");
        assert!(matches!(
            run_state(Pid::known(child.id()).expect("a child"), created),
            RunState::Ended
        ));
        drop(child);
    }
}
