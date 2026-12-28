//! Ending what the agent launched: a process, a launch's job, or every launch.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_INVALID_PARAMETER, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::JobObjects::TerminateJobObject;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    TerminateProcess, WaitForSingleObject,
};

use super::{LAUNCHED, already_exited, close, exe_file_name, job_has_processes, open_process};
use crate::protocol::{
    KillOutcome, KillReach, LaunchEnd, LaunchedProcessEnd, ProcessExit, ProcessInfo,
};

/// Terminates `pid`. For a child [`launch`](super::launching::launch) started, everything in its job
/// ends with it, including what it started, whatever their names; it is
/// reported [`KillOutcome::AlreadyExited`] when the child itself had already
/// exited, even if something it started was still running. Two distinct "already gone" cases are both reported
/// as [`KillOutcome::AlreadyExited`] rather than an error — the tolerance
/// the harness needs when a test's own cleanup races the target's
/// normal exit: a pid that cannot be opened at all, and a pid that opens
/// fine but has already exited (Windows keeps a process object, and its
/// pid, alive as a zombie for a short window after exit as long as a
/// handle references it, and `TerminateProcess` on one of those fails
/// with access denied rather than succeeding or reporting "not found").
///
/// # Errors
///
/// Returns an error if the process can be opened, is still running, but
/// `TerminateProcess` itself fails for a reason other than the exit race
/// above.
pub fn kill(pid: u32, reach: KillReach) -> io::Result<KillOutcome> {
    {
        let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
        // The entry's held handle keeps the pid from being reused, so the
        // entry is certainly this process's, and the pid is never opened
        // afresh while it exists.
        if let Some(entry) = launched.get(&pid) {
            let child = HANDLE(entry.child.as_raw_handle());
            let running = !already_exited(child);
            match reach {
                KillReach::Job => {}
                // The child alone, through the entry's own handle.
                KillReach::ProcessAlone => {
                    if running
                        // SAFETY: the entry's handle stays open while the
                        // lock is held.
                        && let Err(error) = unsafe { TerminateProcess(child, 1) }
                        && !already_exited(child)
                    {
                        return Err(io::Error::other(error));
                    }
                    return Ok(if running {
                        KillOutcome::Terminated
                    } else {
                        KillOutcome::AlreadyExited
                    });
                }
            }
            // A child this agent launched: end it and everything it started.
            if job_has_processes(&entry.job) {
                // SAFETY: the job handle stays open while the lock is held.
                unsafe { TerminateJobObject(HANDLE(entry.job.as_raw_handle()), 1) }
                    .map_err(io::Error::other)?;
            }
            return Ok(if running {
                KillOutcome::Terminated
            } else {
                KillOutcome::AlreadyExited
            });
        }
    }
    kill_opened(pid)
}

/// Ends launch `pid` at cleanup ([`crate::protocol::Request::EndLaunch`]):
/// waits up to `wait` for every process in its job to exit, and if any
/// still runs, terminates the job and waits up to `ended_wait` for it to
/// empty, on a copy of the entry's own job handle, so the lock is not held
/// while waiting and `pid` is never opened afresh. The job, not the child
/// alone, is waited on, since a launch can exit leaving what it started,
/// as the System32 Notepad leaves the packaged Notepad. With no entry, it
/// is [`LaunchEnd::Exited`]: an entry is dropped only five minutes after
/// its child exited and its job emptied ([`FINISHED_KEPT`](super::FINISHED_KEPT)), so a pid
/// without one may name another process.
///
/// # Errors
///
/// Returns an error if the handle cannot be copied, or the termination
/// fails.
pub fn end_launch(pid: u32, wait: Duration, ended_wait: Duration) -> io::Result<LaunchEnd> {
    let job = {
        let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(entry) = launched.get(&pid) else {
            return Ok(LaunchEnd::Exited);
        };
        entry.job.try_clone()?
    };
    let emptied = |timeout| wait_until_job_empty(pid, timeout).is_ok();
    if emptied(wait) {
        return Ok(LaunchEnd::Exited);
    }
    // SAFETY: `job` is an open job handle, owned until the end of this
    // function.
    unsafe { TerminateJobObject(HANDLE(job.as_raw_handle()), 1) }.map_err(io::Error::other)?;
    Ok(if emptied(ended_wait) {
        LaunchEnd::Ended
    } else {
        LaunchEnd::StillRunning
    })
}

/// Waits up to `timeout` on process handle `handle`, open with
/// synchronize access; true when the process has exited.
fn wait_on(handle: HANDLE, timeout: Duration) -> io::Result<bool> {
    let milliseconds = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: the caller keeps `handle` open for the wait.
    match unsafe { WaitForSingleObject(handle, milliseconds) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Terminates `pid`, which this agent did not launch, opening it afresh.
fn kill_opened(pid: u32) -> io::Result<KillOutcome> {
    let Some(handle) = open_process(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION)
    else {
        return Ok(KillOutcome::AlreadyExited);
    };
    if already_exited(handle) {
        close(handle);
        return Ok(KillOutcome::AlreadyExited);
    }
    // SAFETY: `handle` was just opened above with PROCESS_TERMINATE access
    // and is closed unconditionally below.
    let result = unsafe { TerminateProcess(handle, 1) };
    let outcome = match result {
        Ok(()) => Ok(KillOutcome::Terminated),
        Err(_) if already_exited(handle) => Ok(KillOutcome::AlreadyExited),
        Err(error) => Err(io::Error::other(error)),
    };
    close(handle);
    outcome
}

/// The processes whose parent is `pid`, with their image names.
///
/// # Errors
///
/// Returns an error if the system's process list cannot be read.
pub fn child_processes(pid: u32) -> io::Result<Vec<ProcessInfo>> {
    // SAFETY: snapshots every process; the handle is closed below.
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(io::Error::other)?;
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(u32::MAX),
        ..Default::default()
    };
    let mut children = Vec::new();
    // SAFETY: `snapshot` is open and `entry` has its size set.
    let mut has_entry = unsafe { Process32FirstW(snapshot, &raw mut entry) }.is_ok();
    while has_entry {
        if entry.th32ParentProcessID == pid {
            children.push(ProcessInfo {
                pid: entry.th32ProcessID,
                image: exe_file_name(&entry.szExeFile),
            });
        }
        // SAFETY: as above.
        has_entry = unsafe { Process32NextW(snapshot, &raw mut entry) }.is_ok();
    }
    close(snapshot);
    Ok(children)
}

/// Whether process `pid` is in the job of a child [`launch`](super::launching::launch) started: one
/// of the agent's own launches, or something one of them started.
pub(crate) fn in_launched_job(pid: u32) -> bool {
    let Some(process) = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return false;
    };
    let found = held_in_launched_job(process);
    close(process);
    found
}

/// Whether the process `process`, open with at least limited query access,
/// is in the job of a child [`launch`](super::launching::launch) started.
fn held_in_launched_job(process: HANDLE) -> bool {
    let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
    launched.values().any(|entry| {
        let mut result = windows::core::BOOL(0);
        // SAFETY: both handles are open for the call; `result` is a local.
        unsafe {
            windows::Win32::System::JobObjects::IsProcessInJob(
                process,
                Some(HANDLE(entry.job.as_raw_handle())),
                &raw mut result,
            )
        }
        .is_ok_and(|()| result.as_bool())
    })
}

/// Ends process `pid` alone, and waits up to `timeout` for it to go, when
/// it is in the job of a child [`launch`](super::launching::launch) started
/// ([`crate::protocol::Request::EndLaunchedProcess`]): a process the run
/// started, which a window left open at cleanup can name. One in no such
/// job, such as the owner's own Notepad or the desktop's `explorer.exe`,
/// is [`LaunchedProcessEnd::NotLaunched`] and left running. The process is
/// opened once, and that handle is both checked against the jobs and
/// ended, so a pid Windows has given another process since is judged as
/// that process.
///
/// # Errors
///
/// Returns an error if the process exists but cannot be opened, or the
/// termination or the wait fails.
pub fn end_launched_process(pid: u32, timeout: Duration) -> io::Result<LaunchedProcessEnd> {
    // SAFETY: OpenProcess fails safely on an invalid pid; a handle it
    // returns is owned below.
    let opened = unsafe {
        OpenProcess(
            PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    };
    let process = match opened {
        // SAFETY: the handle was just returned open, and nothing else owns
        // it.
        Ok(handle) => unsafe { OwnedHandle::from_raw_handle(handle.0) },
        // A pid that names no process.
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => {
            return Ok(LaunchedProcessEnd::Exited);
        }
        Err(error) => {
            return Err(io::Error::other(format!(
                "process {pid} could not be opened to end it: {error}"
            )));
        }
    };
    let handle = HANDLE(process.as_raw_handle());
    if !held_in_launched_job(handle) {
        return Ok(LaunchedProcessEnd::NotLaunched);
    }
    if already_exited(handle) {
        return Ok(LaunchedProcessEnd::Exited);
    }
    // SAFETY: `handle` is open with terminate access until `process` drops.
    if let Err(error) = unsafe { TerminateProcess(handle, 1) }
        && !already_exited(handle)
    {
        return Err(io::Error::other(error));
    }
    Ok(if wait_on(handle, timeout)? {
        LaunchedProcessEnd::Ended
    } else {
        LaunchedProcessEnd::StillRunning
    })
}

/// Ends every child the agent launched that is still running, with
/// everything in its job, waits up to `timeout`, on the job watcher's
/// notifications ([`crate::jobs::wait_until_empty`]), for every process of
/// each job it ended to have exited, so the files they held, such as a
/// staged executable, are free once it returns, and returns how many
/// children were running.
///
/// # Errors
///
/// Returns an error if a job cannot be terminated, or processes of a job
/// it ended are still running once the wait runs out, naming them.
pub fn end_launched(timeout: Duration) -> io::Result<u32> {
    let deadline = Instant::now() + timeout;
    let mut ended = 0u32;
    let mut terminated = Vec::new();
    {
        let launched = LAUNCHED.lock().unwrap_or_else(PoisonError::into_inner);
        for (&pid, entry) in launched.iter() {
            if job_has_processes(&entry.job) {
                if !already_exited(HANDLE(entry.child.as_raw_handle())) {
                    ended += 1;
                }
                // SAFETY: the job handle stays open while the lock is held.
                unsafe { TerminateJobObject(HANDLE(entry.job.as_raw_handle()), 1) }
                    .map_err(io::Error::other)?;
                terminated.push(pid);
            }
        }
    }
    let running: Vec<String> = terminated
        .into_iter()
        .filter_map(|pid| {
            wait_until_job_empty(pid, deadline.saturating_duration_since(Instant::now()))
                .err()
                .map(|error| error.to_string())
        })
        .collect();
    if running.is_empty() {
        Ok(ended)
    } else {
        Err(io::Error::other(format!(
            "ended every launched process, but not all had exited within {timeout:?}: {}",
            running.join("; ")
        )))
    }
}

/// Waits up to `timeout` for every process in the job of the launched child
/// `pid` to have exited, on the job watcher's notifications
/// ([`crate::jobs::wait_until_empty`]), and returns every exit in the job.
/// Windows does not guarantee the job's notifications, so a wait that runs
/// out reads the job once more before its processes are reported as still
/// running.
///
/// # Errors
///
/// Returns an error when the agent did not launch `pid`, or when processes
/// are still running in its job once the wait runs out, naming them.
pub fn wait_until_job_empty(pid: u32, timeout: Duration) -> io::Result<Vec<ProcessExit>> {
    let error = match crate::jobs::wait_until_empty(pid, timeout) {
        Ok(exits) => return Ok(exits),
        Err(error) => error,
    };
    let emptied = LAUNCHED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&pid)
        .is_some_and(|entry| !job_has_processes(&entry.job));
    if emptied {
        crate::jobs::exits(pid)
    } else {
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::launching::launch;
    use crate::process::test_child::{self, Role, write_stdin};
    use crate::process::tests::{KILLED, WAIT, long_running, wait_for_job};
    use crate::process::{status, wait_for_exit};
    use crate::protocol::ProcessState;

    /// Killed alone, a launch's process ends and what it started runs on
    /// in its job, which a kill of the job then ends.
    #[test]
    fn a_kill_of_the_process_alone_leaves_its_job_running() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        // ping has a hidden console of its own, so that its parent's end
        // closes no console it shares.
        let pid = test_child::started(Role::StartsPing);
        let ping = crate::jobs::wait_for_joined(pid, "PING.EXE", &[], WAIT)
            .expect("ping starts")
            .0;
        assert_eq!(
            kill(pid, KillReach::ProcessAlone).expect("kills the child"),
            KillOutcome::Terminated
        );
        assert_eq!(wait_for_exit(pid, WAIT).expect("waits"), KILLED);
        assert_eq!(
            wait_for_exit(ping, Duration::ZERO).expect("reads ping"),
            ProcessState::Running,
            "ping runs on in the job"
        );
        assert_eq!(
            kill(pid, KillReach::Job).expect("ends the job"),
            KillOutcome::AlreadyExited
        );
        let exits = wait_until_job_empty(pid, WAIT).expect("the job empties");
        assert!(exits.iter().any(|exit| exit.pid == ping), "{exits:?}");
    }

    /// A process of a launched job that Windows has forgotten, so that it cannot be
    /// opened, still has its exit code told.
    #[test]
    fn a_process_windows_has_forgotten_has_the_exit_code_its_job_recorded() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let image = test_child::image();
        let exe = test_child::exe();
        let folder = exe.parent().expect("a file's folder");
        let line = format!("start /b {image} {}", test_child::arguments().join(" "));
        let (pid, _) = launch(
            "cmd",
            &["/C".to_owned(), line],
            Some(folder.to_str().expect("a UTF-8 path")),
            &test_child::environment(Role::ReadsLine),
            None,
            None,
            (false, false, true),
        )
        .expect("spawns cmd");
        // It reads its line only once the job's record holds it open.
        wait_for_job(pid, |job| {
            job.running.values().any(|(_, running)| *running == image)
        });
        write_stdin(pid, "done\r\n").expect("writes to the child's stdin");
        let exits = wait_until_job_empty(pid, WAIT).expect("the job empties");
        let started = exits.iter().find(|exit| exit.image == image);
        let started = started.expect("cmd started it").pid;
        assert_eq!(
            crate::process::state_of(started, None).expect("its state"),
            ProcessState::Exited { exit_code: Some(0) }
        );
    }

    #[test]
    fn killing_a_launched_child_ends_what_it_started_and_the_job_records_both_exits() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let (pid, _) = launch(
            "cmd",
            &[
                "/C".to_owned(),
                "powershell -NoProfile -Command Wait-Event".to_owned(),
            ],
            None,
            &[],
            None,
            None,
            (false, false, false),
        )
        .expect("spawns cmd");
        // cmd, the console host of the window-less console it was started
        // with, and PowerShell.
        wait_for_job(pid, |job| job.running.len() == 3);
        let grandchild = child_processes(pid)
            .expect("lists children")
            .into_iter()
            .find(|child| child.image.eq_ignore_ascii_case("powershell.exe"))
            .map(|child| child.pid)
            .expect("cmd started powershell");
        assert_eq!(
            kill(pid, KillReach::Job).expect("kills"),
            KillOutcome::Terminated
        );
        assert_eq!(wait_for_exit(grandchild, WAIT).expect("waits"), KILLED);
        wait_for_job(pid, |job| job.exits.len() == 3);
        let exits = crate::jobs::exits(pid).expect("the job is known");
        let mut images: Vec<&str> = exits.iter().map(|exit| exit.image.as_str()).collect();
        images.sort_unstable();
        assert_eq!(images, ["cmd.exe", "conhost.exe", "powershell.exe"]);
        assert!(
            exits
                .iter()
                .all(|exit| exit.exit_code == Some(1) && !exit.abnormal)
        );
    }

    #[test]
    fn ending_the_launched_children_ends_one_still_running() {
        let _launching = crate::process::LAUNCHING
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let pid = long_running();
        assert!(end_launched(WAIT).expect("ends") >= 1);
        // Read at once: the call returns only once the child has exited.
        assert_eq!(status(pid).expect("reads"), KILLED);
    }

    #[test]
    fn ending_a_launch_still_running_ends_it_through_its_own_handles() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let pid = long_running();
        assert_eq!(
            end_launch(pid, Duration::ZERO, WAIT).expect("ends"),
            LaunchEnd::Ended
        );
        assert_eq!(status(pid).expect("reads"), KILLED);
    }

    #[test]
    fn ending_a_launch_that_exited_ends_what_it_left_in_its_job() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        // cmd starts PowerShell in the background and exits, as the
        // System32 Notepad starts the packaged one and exits.
        let (pid, _) = launch(
            "cmd",
            &[
                "/C".to_owned(),
                "start /b powershell -NoProfile -Command Wait-Event".to_owned(),
            ],
            None,
            &[],
            None,
            None,
            (false, false, false),
        )
        .expect("spawns cmd");
        wait_for_job(pid, |job| {
            job.exits.iter().any(|exit| exit.process.image == "cmd.exe")
                && job
                    .running
                    .values()
                    .any(|(_, image)| image == "powershell.exe")
        });
        assert_eq!(
            end_launch(pid, Duration::ZERO, WAIT).expect("ends"),
            LaunchEnd::Ended
        );
        wait_for_job(pid, |job| job.running.is_empty());
    }

    /// A launch whose program has exited, but whose job still holds what it
    /// started for a moment, as a console program's console host outlives
    /// it, is waited for at its cleanup and has exited, not been ended. cmd
    /// starts a child in the background and exits; the child exits once it
    /// reads a line of the standard input it shares with cmd, which the
    /// test writes just before the cleanup.
    #[test]
    fn ending_a_launch_waits_for_what_it_left_in_its_job_to_exit() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        // Named alone, in its own folder: `start` takes a quoted path for a
        // window's title.
        let image = test_child::image();
        let exe = test_child::exe();
        let folder = exe.parent().expect("a file's folder");
        let (pid, _) = launch(
            "cmd",
            &[
                "/C".to_owned(),
                format!("start /b {image} {}", test_child::arguments().join(" ")),
            ],
            Some(folder.to_str().expect("a UTF-8 path")),
            &test_child::environment(Role::ReadsLine),
            None,
            None,
            (false, false, true),
        )
        .expect("spawns cmd");
        wait_for_job(pid, |job| {
            job.exits.iter().any(|exit| exit.process.image == "cmd.exe")
                && job.running.values().any(|(_, running)| *running == image)
        });
        write_stdin(pid, "done\r\n").expect("writes to the child's stdin");
        assert_eq!(
            end_launch(pid, WAIT, WAIT).expect("ends"),
            LaunchEnd::Exited
        );
    }

    #[test]
    fn ending_a_pid_the_agent_did_not_launch_leaves_it_running() {
        // This test's own process: running, and never launched by the agent.
        let pid = std::process::id();
        assert_eq!(
            end_launch(pid, Duration::ZERO, WAIT).expect("answers"),
            LaunchEnd::Exited
        );
        assert_eq!(status(pid).expect("reads"), ProcessState::Running);
    }

    #[test]
    fn a_process_in_a_launched_job_is_ended_alone() {
        let _launching = crate::process::LAUNCHING
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        // One that starts another and then waits for good itself, so it
        // outlives its child whenever that ends; `cmd /C` would exit
        // with its child, and the check below would race that exit.
        let pid = test_child::started(Role::StartsAnother);
        // The child launched, its console host, and its own child.
        wait_for_job(pid, |job| job.running.len() == 3);
        let grandchild = child_processes(pid)
            .expect("lists children")
            .into_iter()
            .find(|child| child.image.eq_ignore_ascii_case(&test_child::image()))
            .map(|child| child.pid)
            .expect("the launch started another");
        assert_eq!(
            end_launched_process(grandchild, WAIT).expect("ends"),
            LaunchedProcessEnd::Ended
        );
        assert!(matches!(
            status(grandchild).expect("reads"),
            ProcessState::Exited { .. }
        ));
        // The launch itself is not ended with it.
        assert_eq!(status(pid).expect("reads"), ProcessState::Running);
        assert_eq!(
            kill(pid, KillReach::Job).expect("kills"),
            KillOutcome::Terminated
        );
    }

    #[test]
    fn a_process_the_agent_did_not_launch_is_not_ended() {
        // Alone, since the standard library's spawn passes on every
        // inheritable handle, such as the socket of the test that checks a
        // capture file's child inherits none, which then fails.
        let _launching = crate::process::LAUNCHING
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        // Started by the test, outside every job the agent made.
        let mut own = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Wait-Event"])
            .spawn()
            .expect("spawns powershell");
        assert_eq!(
            end_launched_process(own.id(), WAIT).expect("answers"),
            LaunchedProcessEnd::NotLaunched
        );
        assert_eq!(own.try_wait().expect("reads"), None);
        own.kill().expect("the test ends its own process");
        own.wait().expect("waits");
    }

    #[test]
    fn kill_of_a_pid_that_never_existed_is_already_exited() {
        let outcome =
            kill(0xFFFF_FFF0, KillReach::Job).expect("killing an invalid pid is not an error");
        assert_eq!(outcome, KillOutcome::AlreadyExited);
    }
}
