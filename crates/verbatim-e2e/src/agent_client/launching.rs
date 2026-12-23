//! Launching programs through the agent, and ending what was launched.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{
    Frame, KillOutcome, KillReach, LaunchEnd, LaunchedProcessEnd, ProcessExit, ProcessInfo,
    ProcessState, ReplyPayload, Request,
};

use super::{AgentClient, Launched, micros, unexpected};
use crate::run_recording::RunFolder;

/// Verbatim's launch arguments, which only [`AgentClient::launch_verbatim`]
/// makes, so that no launch leaves a part out: the recording's folder when
/// the run is recorded, and none otherwise.
fn verbatim_arguments(folder: Option<&RunFolder>) -> Vec<String> {
    folder.map_or_else(Vec::new, |folder| folder.arguments().to_vec())
}

impl AgentClient {
    /// Spawns `command` on the agent's machine, inheriting its interactive
    /// session. `env` is added to, not replacing, the agent's own
    /// environment. `stderr_to`, when set, asks the agent to capture the
    /// child's stdout and stderr into that path (truncated first).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_process(
        &mut self,
        command: &str,
        args: &[String],
        working_dir: Option<&str>,
        env: &[(String, String)],
        stderr_to: Option<&str>,
    ) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: working_dir.map(str::to_owned),
            env: env.to_vec(),
            stderr_to: stderr_to.map(str::to_owned),
            console_title: None,
            minimized: false,
            withhold_foreground: false,
            stdin_piped: false,
        })
    }

    /// Launches `command` with `args`, as [`AgentClient::launch_process`]
    /// does with no working directory or environment, its stdout and stderr
    /// captured into `stderr_to` and its standard input a pipe the agent
    /// holds, for [`AgentClient::write_stdin`].
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_with_stdin(
        &mut self,
        command: &str,
        args: &[String],
        stderr_to: &str,
    ) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: None,
            env: Vec::new(),
            stderr_to: Some(stderr_to.to_owned()),
            console_title: None,
            minimized: false,
            withhold_foreground: false,
            stdin_piped: true,
        })
    }

    /// Launches `command` with `args`, as [`AgentClient::launch_minimized`]
    /// does, its stdout and stderr captured into `output_to` and its
    /// standard input a pipe the agent holds, for
    /// [`AgentClient::write_stdin`]: a program the caller drives by its
    /// standard input.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_minimized_with_stdin(
        &mut self,
        command: &str,
        args: &[String],
        output_to: &str,
    ) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: None,
            env: Vec::new(),
            stderr_to: Some(output_to.to_owned()),
            console_title: None,
            minimized: true,
            withhold_foreground: false,
            stdin_piped: true,
        })
    }

    /// Writes `text` to the standard input of `pid`, launched with
    /// [`AgentClient::launch_with_stdin`] or
    /// [`AgentClient::launch_minimized_with_stdin`].
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the process
    /// has no stdin pipe or has exited.
    pub fn write_stdin(&mut self, pid: u32, text: &str) -> io::Result<()> {
        match self.request(Request::WriteStdin {
            pid,
            text: text.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::StdinWritten,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WriteStdin", &other))
            }
        }
    }

    /// Launches Verbatim, as [`AgentClient::launch_process`] launches any
    /// program, with its arguments (`verbatim_arguments`), recording into
    /// `folder` when the run is recorded, and telling it to ignore entirely every Windows Terminal the
    /// agent did not launch, with the console hosts it runs: the owner's
    /// own, which a Verbatim under test must never read
    /// (`VERBATIM_IGNORE_PIDS`). On the connection's first such launch the
    /// agent first holds the windows the scenario opened
    /// ([`Request::LaunchVerbatim`]), so the connection must have recorded
    /// the scenario's windows ([`AgentClient::record_windows`]). Answers
    /// the launch and the pids of the processes Verbatim was told to
    /// ignore.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, the agent could not hold a
    /// window of the scenario, or it could not spawn the process.
    pub fn launch_verbatim(
        &mut self,
        command: &str,
        folder: Option<&RunFolder>,
        working_dir: &str,
        env: &[(String, String)],
        stderr_to: &str,
    ) -> io::Result<(Launched, Vec<u32>)> {
        self.launch_answer(Request::LaunchVerbatim {
            command: command.to_owned(),
            args: verbatim_arguments(folder),
            working_dir: Some(working_dir.to_owned()),
            env: env.to_vec(),
            stderr_to: Some(stderr_to.to_owned()),
        })
    }

    /// Launches `command` with `args`, as [`AgentClient::launch_process`]
    /// does, its first window opening minimized and inactive, for the
    /// caller to bring forward once it is ready.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_minimized(&mut self, command: &str, args: &[String]) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: None,
            env: Vec::new(),
            stderr_to: None,
            console_title: None,
            minimized: true,
            withhold_foreground: false,
            stdin_piped: false,
        })
    }

    /// Launches `command` with `args`, as [`AgentClient::launch_process`]
    /// does, its first window opening as the program opens it, without the
    /// agent's right to take the foreground: for a program the caller
    /// brings forward itself, which takes the foreground by another's right
    /// or not at all.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_without_foreground_right(
        &mut self,
        command: &str,
        args: &[String],
    ) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: None,
            env: Vec::new(),
            stderr_to: None,
            console_title: None,
            minimized: false,
            withhold_foreground: true,
            stdin_piped: false,
        })
    }

    /// Launches the console program `command` with `args`, as
    /// [`AgentClient::launch_process`] does, its console window titled
    /// `title` from its first frame and opening minimized and inactive, for
    /// the caller to bring forward once it is ready. The console host is
    /// not allowed the foreground: given the agent's right, it took the
    /// foreground by itself before its shell had started, while its title
    /// still had the "Administrator: " prefix on an elevated runner, and the
    /// caller's bring-forward was then a repeat Verbatim did not announce.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_console(
        &mut self,
        command: &str,
        args: &[String],
        title: &str,
    ) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: None,
            env: Vec::new(),
            stderr_to: None,
            console_title: Some(title.to_owned()),
            minimized: true,
            withhold_foreground: true,
            stdin_piped: false,
        })
    }

    /// Sends a launch request and reads its reply.
    fn launch(&mut self, request: Request) -> io::Result<Launched> {
        self.launch_answer(request).map(|(launched, _)| launched)
    }

    /// Sends a launch request and reads its reply, with the pids of the
    /// processes the launched program was told to ignore.
    fn launch_answer(&mut self, request: Request) -> io::Result<(Launched, Vec<u32>)> {
        match self.request(request)? {
            Frame::Reply {
                payload:
                    ReplyPayload::Launched {
                        pid,
                        foreground_allowed,
                        ignored,
                    },
                ..
            } => Ok((
                Launched {
                    pid,
                    foreground_allowed,
                },
                ignored,
            )),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("a launch", &other))
            }
        }
    }

    /// Terminates `pid` on the agent's machine, with everything in its job when the
    /// agent launched it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn kill_process(&mut self, pid: u32) -> io::Result<KillOutcome> {
        self.kill(pid, KillReach::Job)
    }

    /// Ends process `pid` alone: a launch's job is left running, for the
    /// harness to wait on what the process's end lets finish.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn kill_process_alone(&mut self, pid: u32) -> io::Result<KillOutcome> {
        self.kill(pid, KillReach::ProcessAlone)
    }

    /// Crashes process `pid` by an access violation on a new thread of
    /// its, without waiting for its end.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn crash_process(&mut self, pid: u32) -> io::Result<KillOutcome> {
        match self.request(Request::CrashProcess { pid })? {
            Frame::Reply {
                payload: ReplyPayload::Killed(outcome),
                ..
            } => Ok(outcome),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CrashProcess", &other))
            }
        }
    }

    /// Suspends every thread process `pid` has.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn suspend_process(&mut self, pid: u32) -> io::Result<KillOutcome> {
        match self.request(Request::SuspendProcess { pid })? {
            Frame::Reply {
                payload: ReplyPayload::Killed(outcome),
                ..
            } => Ok(outcome),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("SuspendProcess", &other))
            }
        }
    }

    fn kill(&mut self, pid: u32, reach: KillReach) -> io::Result<KillOutcome> {
        match self.request(Request::KillProcess { pid, reach })? {
            Frame::Reply {
                payload: ReplyPayload::Killed(outcome),
                ..
            } => Ok(outcome),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("KillProcess", &other))
            }
        }
    }

    /// Ends launch `pid` at cleanup through the agent's own handles: waits
    /// up to `wait` for it to exit, and if it still runs, ends its job and
    /// waits up to `ended_wait` for it to go. A pid the agent no longer holds a
    /// launch for is reported exited, never opened afresh, so a reused pid
    /// is never ended.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn end_launch(
        &mut self,
        pid: u32,
        wait: Duration,
        ended_wait: Duration,
    ) -> io::Result<LaunchEnd> {
        match self.request_waiting(
            Request::EndLaunch {
                pid,
                wait_us: micros(wait),
                ended_wait_us: micros(ended_wait),
            },
            wait.saturating_add(ended_wait),
        )? {
            Frame::Reply {
                payload: ReplyPayload::LaunchEnd(end),
                ..
            } => Ok(end),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("EndLaunch", &other))
            }
        }
    }

    /// Ends process `pid` alone, and waits up to `timeout` for it to go,
    /// only when it is in the job of a program the agent launched, so the
    /// run started it; any other process is left running
    /// ([`Request::EndLaunchedProcess`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn end_launched_process(
        &mut self,
        pid: u32,
        timeout: Duration,
    ) -> io::Result<LaunchedProcessEnd> {
        match self.request_waiting(
            Request::EndLaunchedProcess {
                pid,
                timeout_us: micros(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::LaunchedProcessEnd(end),
                ..
            } => Ok(end),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("EndLaunchedProcess", &other))
            }
        }
    }

    /// Ends every process the agent launched that is still running, by its
    /// own handle, waits up to `timeout` for every process of the jobs it
    /// ended to have exited, and returns how many were running.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when processes it
    /// ended are still running once the wait runs out.
    pub fn end_launched(&mut self, timeout: Duration) -> io::Result<u32> {
        match self.request_waiting(
            Request::EndLaunched {
                timeout_us: micros(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::EndedLaunched { ended },
                ..
            } => Ok(ended),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("EndLaunched", &other))
            }
        }
    }

    /// The processes whose parent is `pid`.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn child_processes(&mut self, pid: u32) -> io::Result<Vec<ProcessInfo>> {
        match self.request(Request::ChildProcesses { pid })? {
            Frame::Reply {
                payload: ReplyPayload::Processes { processes },
                ..
            } => Ok(processes),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ChildProcesses", &other))
            }
        }
    }

    /// The processes that have exited in the job of `pid`, which the agent
    /// launched, oldest first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn job_exits(&mut self, pid: u32) -> io::Result<Vec<ProcessExit>> {
        match self.request(Request::JobExits { pid })? {
            Frame::Reply {
                payload: ReplyPayload::Exits { exits },
                ..
            } => Ok(exits),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("JobExits", &other))
            }
        }
    }

    /// Waits up to `timeout` for `pid` to exit, and reports whether it is
    /// still running.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_for_exit(&mut self, pid: u32, timeout: Duration) -> io::Result<ProcessState> {
        match self.request_waiting(
            Request::WaitForExit {
                pid,
                timeout_us: micros(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::ProcessStatus(state),
                ..
            } => Ok(state),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForExit", &other))
            }
        }
    }

    /// Waits up to `timeout` for every process in the job of `pid`, which
    /// the agent launched, to have exited, and returns every exit in the
    /// job, oldest first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, naming the processes still
    /// running when the wait ran out.
    pub fn wait_for_job_empty(
        &mut self,
        pid: u32,
        timeout: Duration,
    ) -> io::Result<Vec<ProcessExit>> {
        match self.request_waiting(
            Request::WaitForJobEmpty {
                pid,
                timeout_us: micros(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::Exits { exits },
                ..
            } => Ok(exits),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForJobEmpty", &other))
            }
        }
    }

    /// Waits up to `timeout` for a process of `image`, not one of `known`,
    /// to be running in the job of `pid`, which the agent launched, and
    /// returns its pid with every process that joined the job before it,
    /// running or exited.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when none joined.
    pub fn wait_for_job_process(
        &mut self,
        pid: u32,
        image: &str,
        known: &[u32],
        timeout: Duration,
    ) -> io::Result<(u32, Vec<u32>)> {
        match self.request_waiting(
            Request::WaitForJobProcess {
                pid,
                image: image.to_owned(),
                known: known.to_vec(),
                timeout_us: micros(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::Joined { pid, before },
                ..
            } => Ok((pid, before)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForJobProcess", &other))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_test_temp::TempFolder;

    use super::verbatim_arguments;
    use crate::run_recording::tests::agent;
    use crate::run_recording::{Level, RunFolder};

    #[test]
    fn verbatim_is_launched_recorded_or_not() {
        assert_eq!(verbatim_arguments(None), Vec::<String>::new());
        let run = TempFolder::new("e2e-launch-arguments");
        let run_dir = run.path().to_str().unwrap();
        let folder =
            RunFolder::before_launch(&mut agent(), run_dir, "recording", Level::Detailed).unwrap();
        assert_eq!(
            verbatim_arguments(folder.as_ref()),
            vec![
                "--record".to_owned(),
                "detailed".to_owned(),
                "--record-folder".to_owned(),
                format!(r"{run_dir}\recording"),
            ]
        );
    }
}
