//! What Windows says of a process by its id, and whether a run has ended,
//! by the readers' one rule for "ended" over `verbatim_win32::process::Live`'s local calls, unrecorded:
//! for the guardian's held processes, Core's shell and the readers' exit
//! waits.

use verbatim_model::Pid;
use verbatim_protocol::peer::ProcessRun;
use verbatim_reader_rules_rewrite::answers::windows as rules;
pub use verbatim_reader_rules_rewrite::answers::windows::{Exit, Opening, RunState};
use verbatim_win32::process::{Live, QueryHandle};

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

/// What the run `run` is, by the one rule for "ended" over `Live`'s
/// calls, unrecorded: the process, opened, while it runs.
#[must_use]
pub fn run_state(run: ProcessRun) -> RunState<QueryHandle> {
    match rules::run_state(&mut Live, run) {
        Ok(state) => state,
        Err(never) => match never {},
    }
}

/// Opens process `pid` for limited query and to be waited on, its failure
/// read by its code, unrecorded. Local.
#[must_use]
pub fn open(pid: Pid) -> Opening<QueryHandle> {
    match rules::opening(&mut Live, pid) {
        Ok(opening) => opening,
        Err(never) => match never {},
    }
}

/// What `process`, held open, says of its exit, by the one rule for
/// "ended" over `Live`'s calls, unrecorded. Local.
#[must_use]
pub fn exit(process: &QueryHandle) -> Exit {
    match rules::exit(&mut Live, process) {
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

/// What Windows says of process `pid`. Local calls.
#[must_use]
pub fn read_process(pid: Pid) -> ProcessRead {
    use rules::{ProcessState, process_state};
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
    use super::{ProcessRead, RunState, read_process, run_state, this_process};
    use verbatim_model::Pid;
    use verbatim_protocol::peer::ProcessRun;

    /// The run of process `pid` created at `created`.
    fn run(pid: Pid, created: u64) -> ProcessRun {
        ProcessRun { pid, created }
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

    /// A process opened with another creation time than its own has exited.
    #[test]
    fn a_process_of_another_creation_time_has_exited() {
        let (mut child, created) = sort();
        assert!(matches!(
            run_state(run(Pid::known(child.id()).expect("a child"), created + 1)),
            RunState::Ended
        ));
        drop(child.stdin.take());
        child.wait().expect("the child ends");
    }

    /// This process's own run reads as running, with the level its token
    /// gives; an id no process has, and a creation time not its own, read as
    /// ended.
    #[test]
    fn a_run_is_read_on_its_own_handle() {
        let ProcessRead::Running { created, .. } = read_process(this_process()) else {
            panic!("this process does not run");
        };
        let RunState::Runs(process) = run_state(run(this_process(), created)) else {
            panic!("this process's run does not read as running");
        };
        assert_eq!(
            process.integrity(),
            verbatim_win32::integrity::own_integrity()
        );
        assert!(matches!(
            run_state(run(Pid::of::<3>(), created)),
            RunState::Ended
        ));
        assert!(matches!(
            run_state(run(this_process(), created + 1)),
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
            run_state(run(Pid::known(child.id()).expect("a child"), created)),
            RunState::Ended
        ));
        drop(child);
    }
}
