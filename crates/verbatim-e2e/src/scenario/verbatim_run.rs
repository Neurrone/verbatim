//! The run's own Verbatim: its processes ended and quit, and whether each shut
//! down cleanly.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{
    LaunchEnd, ProcessExit, ProcessInfo, ProcessState, WindowCondition,
};
use verbatim_control::client::Client as ControlClient;
use verbatim_control::protocol::{Frame, Request};

use super::collected::is_exception_code;
use super::images::{Images, SYNTH_HOST_IMAGE};
use super::starting::no_verbatim;
use super::{
    JOB_EMPTY_TIMEOUT, QUIT_TIMEOUT, Reader, ScenarioRun, VerbatimRun, VerbatimState,
    WINDOW_TIMEOUT,
};
use crate::agent_client::AgentClient;
use crate::run_recording::RunFolder;

impl ScenarioRun {
    /// The processes Verbatim started, such as its synthesizer host.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn verbatim_children(&mut self) -> io::Result<Vec<ProcessInfo>> {
        let pid = self.pid("list the processes of (verbatim_children)")?;
        self.agent.child_processes(pid)
    }

    /// Ends Verbatim by its process id, with everything in its job, if it may
    /// still be running ([`end_with_its_recording`]). The job's emptying, on
    /// the agent's job handle, is the evidence that none of its processes
    /// still holds a log open when the logs are collected and deleted.
    /// Returns why it could not be ended.
    pub(super) fn end_by_pid(&mut self) -> Option<String> {
        let pid = self.verbatim_pid()?;
        end_with_its_recording(&mut self.agent, pid, self.run_folder.as_ref())
            .err()
            .map(|error| format!("could not end Verbatim (pid {pid}) cleanly: {error}"))
    }

    /// Asks Verbatim to exit cleanly (`Request::Quit`), and waits on its
    /// process handle for it to exit with code 0. A fault whose restart
    /// failed before the new Core was connected to
    /// ([`ScenarioRun::inject_fault`]) leaves no connection to ask: Verbatim
    /// is then ended by its process id instead ([`ScenarioRun::end_by_pid`]),
    /// which is a failure.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, Verbatim does not exit within
    /// the timeout, it exits with any other code, or there was no
    /// connection to ask.
    pub fn quit_verbatim(&mut self) -> io::Result<()> {
        let pid = self.pid("quit")?;
        let Reader::Verbatim(run) = &mut self.reader else {
            return Err(no_verbatim("quit"));
        };
        let mut control = match std::mem::replace(&mut run.state, VerbatimState::Quit) {
            VerbatimState::Connected(control) => control,
            VerbatimState::Exited { exit_code } => {
                run.state = VerbatimState::Exited { exit_code };
                return match exit_code {
                    Some(0) => Ok(()),
                    exit_code => Err(io::Error::other(format!(
                        "Verbatim (pid {pid}) exited at a step with {exit_code:?}"
                    ))),
                };
            }
            VerbatimState::Quit => {
                return Err(io::Error::other(format!(
                    "Verbatim (pid {pid}) was asked to quit once already"
                )));
            }
            VerbatimState::Unconnected => {
                let mut problems = vec![format!(
                    "Verbatim (pid {pid}) has no control connection, since its restart after a fault did not finish, so it was ended by its process id"
                )];
                problems.extend(self.end_by_pid());
                return Err(io::Error::other(problems.join("; ")));
            }
        };
        quit(&mut control, pid)?;
        match self.agent.wait_for_exit(pid, QUIT_TIMEOUT)? {
            ProcessState::Exited { exit_code: Some(0) } => Ok(()),
            ProcessState::Exited { exit_code } => Err(io::Error::other(format!(
                "Verbatim (pid {pid}) exited with {exit_code:?} after Quit"
            ))),
            ProcessState::Running => Err(io::Error::other(format!(
                "Verbatim (pid {pid}) is still running {QUIT_TIMEOUT:?} after Quit"
            ))),
        }
    }

    /// Asks the reader to exit cleanly (`Request::Quit`), as a scenario
    /// file's `quit-reader` does, leaving its exit to the step's evidence
    /// ([`ScenarioRun::reader_exit`]).
    ///
    /// # Errors
    ///
    /// Returns an error if there is no command connection to ask, or the
    /// request fails.
    pub(crate) fn send_quit(&mut self) -> io::Result<()> {
        let pid = self.pid("quit (quit-reader)")?;
        let Reader::Verbatim(run) = &mut self.reader else {
            return Err(no_verbatim("quit (quit-reader)"));
        };
        match std::mem::replace(&mut run.state, VerbatimState::Quit) {
            VerbatimState::Connected(mut control) => quit(&mut control, pid),
            state @ (VerbatimState::Unconnected
            | VerbatimState::Quit
            | VerbatimState::Exited { .. }) => {
                run.state = state;
                Err(io::Error::other(format!(
                    "Verbatim (pid {pid}) has no command connection to quit"
                )))
            }
        }
    }

    /// Waits up to the quit timeout for the reader's process to exit, as a
    /// scenario file's `until exit` and `check exit-code` do, and returns
    /// its exit code; once it has exited, at once. Its speech is then taken
    /// to the connection's end by the step ([`ScenarioRun::take_to_the_end`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the wait fails or the reader is still running.
    pub(crate) fn reader_exit(&mut self) -> io::Result<Option<i32>> {
        let pid = self.pid("wait for the exit of (until exit)")?;
        if let Reader::Verbatim(VerbatimRun {
            state: VerbatimState::Exited { exit_code },
            ..
        }) = &self.reader
        {
            return Ok(*exit_code);
        }
        match self.agent.wait_for_exit(pid, QUIT_TIMEOUT)? {
            ProcessState::Exited { exit_code } => {
                if let Reader::Verbatim(run) = &mut self.reader {
                    run.state = VerbatimState::Exited { exit_code };
                }
                Ok(exit_code)
            }
            ProcessState::Running => Err(io::Error::other(format!(
                "Verbatim (pid {pid}) is still running {QUIT_TIMEOUT:?} into the step"
            ))),
        }
    }

    /// Every utterance not yet taken, up to the speech connection's end,
    /// once the reader has exited at a scenario file's step
    /// ([`SpeechCollector::take_to_the_end`](crate::speech::SpeechCollector::take_to_the_end)).
    ///
    /// # Errors
    ///
    /// Returns the problem when the connection does not end in time.
    pub(crate) fn take_to_the_end(&mut self) -> Result<Vec<crate::speech::Heard>, String> {
        self.speech.take_to_the_end()
    }

    /// The image of the reader's process whose windows are its own.
    pub(crate) const fn own_windows(&self) -> &'static str {
        self.images.own_windows
    }

    /// Waits up to the window bound, on window events, for a window of the
    /// reader's own process to be in front, as a scenario of the reader's
    /// own windows does before input that is not a reader gesture.
    ///
    /// # Errors
    ///
    /// Returns an error if the wait fails or no such window came.
    pub(crate) fn await_own_window(&mut self) -> io::Result<()> {
        let image = self.images.own_windows;
        let condition = WindowCondition::ForegroundImage {
            image: image.to_owned(),
        };
        let (met, desktop) = self.agent.wait_for_window(condition, WINDOW_TIMEOUT)?;
        if met {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "no window of {image} came in front within {WINDOW_TIMEOUT:?}, so no input was sent: {:?}",
                desktop.foreground
            )))
        }
    }

    /// Checks, once Verbatim has quit, that it left no outpost or focus
    /// listener behind and that every one shut down cleanly rather than
    /// being killed: each `verbatim-outpost-rewrite.exe` and `verbatim-listener-rewrite.exe`
    /// process of its job, but
    /// one the scenario ended on purpose, exited with code 0, not
    /// abnormally, and before Verbatim itself did. A child Verbatim
    /// had to kill exits with `verbatim_process::KILLED_EXIT_CODE`;
    /// one still running when Verbatim exited ends with its job afterwards.
    /// At least one must have exited, the focus listener. The synthesizer
    /// host, which ends with the job, must not have crashed: no exit Windows
    /// called abnormal and no exception code, since
    /// [`ScenarioRun::unexpected_exits`] is read before the quit. Returns every
    /// problem found.
    ///
    /// # Errors
    ///
    /// Returns an error if the job's processes cannot be read, or some are
    /// still running once [`JOB_EMPTY_TIMEOUT`] has passed.
    pub fn outposts_shut_down_cleanly(&mut self) -> io::Result<Vec<String>> {
        let pid = self.pid("check the outposts of")?;
        // A recorded run's recording process is in the launch's job and
        // outlives the guardian until it has finished the folder.
        let mut problems = Vec::new();
        if let Some(folder) = &self.run_folder
            && let Err(error) = folder.await_finished(&mut self.agent)
        {
            problems.push(error.to_string());
        }
        let exits = self.agent.wait_for_job_empty(pid, JOB_EMPTY_TIMEOUT)?;
        problems.extend(shut_down_problems(
            &exits,
            pid,
            &self.expected_exits,
            self.images,
        ));
        Ok(problems)
    }
}

/// Ends the Verbatim launched as `pid` with everything in its job, by the
/// agent's own handles. One recorded in `folder` has its guardian ended alone
/// first, so its generation ends with its own job, and the recording process,
/// in the launch's job, finishes the folder and exits by itself. The wait is
/// for the job to empty, not for the folder's last file, so a Verbatim that
/// never began its recording is not waited for.
///
/// # Errors
///
/// A request failed, a process still ran once ended, or the recording process
/// did not finish in time and was ended: its folder is unfinished.
pub(super) fn end_with_its_recording(
    agent: &mut AgentClient,
    pid: u32,
    folder: Option<&RunFolder>,
) -> io::Result<()> {
    let (alone, finishes_within) = match folder {
        None => (Ok(()), Duration::ZERO),
        Some(folder) => match agent.kill_process_alone(pid) {
            Ok(_) => (Ok(()), folder.finishes_within()),
            // Under a living guardian the recording process does not finish.
            Err(error) => (Err(error), Duration::ZERO),
        },
    };
    let end = agent.end_launch(pid, finishes_within, JOB_EMPTY_TIMEOUT)?;
    alone.map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("its guardian could not be ended alone, so its recording was cut off: {error}"),
        )
    })?;
    match end {
        LaunchEnd::Exited => Ok(()),
        LaunchEnd::Ended if folder.is_none() => Ok(()),
        LaunchEnd::Ended => Err(io::Error::other(format!(
            "the recording process had not finished within {finishes_within:?} and was ended"
        ))),
        LaunchEnd::StillRunning => Err(io::Error::other(format!(
            "a process of it still ran {JOB_EMPTY_TIMEOUT:?} after it was ended"
        ))),
    }
}

/// The problems in how the job of the reader `pid`, of `images`, emptied,
/// its processes' `exits` in the order they exited, those `expected` to
/// have been ended by the scenario aside ([`ScenarioRun::outposts_shut_down_cleanly`]).
fn shut_down_problems(
    exits: &[ProcessExit],
    pid: u32,
    expected: &[u32],
    images: &Images,
) -> Vec<String> {
    let verbatim_exited_at = exits.iter().position(|exit| exit.pid == pid);
    let mut problems = Vec::new();
    let mut outposts = 0;
    for (index, exit) in exits.iter().enumerate() {
        if expected.contains(&exit.pid) {
            continue;
        }
        if exit.image.eq_ignore_ascii_case(SYNTH_HOST_IMAGE) {
            if exit.abnormal || exit.exit_code.is_some_and(is_exception_code) {
                problems.push(format!(
                    "the synthesizer host process {} crashed: exit code {:?}{}",
                    exit.pid,
                    exit.exit_code,
                    if exit.abnormal { ", abnormally" } else { "" }
                ));
            }
            continue;
        }
        if !images.is_child(&exit.image) {
            continue;
        }
        outposts += 1;
        let killed = exit.exit_code
            == Some(i32::from_ne_bytes(
                verbatim_process::KILLED_EXIT_CODE.to_ne_bytes(),
            ));
        if killed {
            problems.push(format!(
                "{} process {} was killed: it did not exit within its time limit after the shutdown message",
                exit.image, exit.pid
            ));
        } else if exit.exit_code != Some(0) || exit.abnormal {
            problems.push(format!(
                "{} process {} did not shut down cleanly: exit code {:?}{}",
                exit.image,
                exit.pid,
                exit.exit_code,
                if exit.abnormal {
                    ", abnormally (a crash)"
                } else {
                    ""
                }
            ));
        } else if verbatim_exited_at.is_none_or(|at| index > at) {
            problems.push(format!(
                "{} process {} was still running when Verbatim exited, and ended with its job",
                exit.image, exit.pid
            ));
        }
    }
    if outposts == 0 {
        problems.push(format!(
            "none of Verbatim's own child processes exited: {exits:?}"
        ));
    }
    problems
}

/// Asks the Verbatim `pid` on `control` to quit and reads the connection to
/// its end. A quit has no reply: its one answer is the connection's end, as
/// Verbatim exits, after every frame sent before it. The exit code, read
/// after, is the report of how it went.
fn quit(control: &mut ControlClient, pid: u32) -> io::Result<()> {
    let id = control.send(Request::Quit)?;
    loop {
        match control.next_frame() {
            Ok(frame @ (Frame::Reply { to, .. } | Frame::Error { to, .. })) if to == id => {
                return Err(io::Error::other(format!(
                    "Verbatim (pid {pid}) answered Quit, which only its end answers: {frame:?}"
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::images::REWRITE;

    pub(in crate::scenario) fn exit(pid: u32, image: &str, exit_code: i32) -> ProcessExit {
        ProcessExit {
            pid,
            image: image.to_owned(),
            exit_code: Some(exit_code),
            abnormal: false,
        }
    }

    /// The rewrite's clean exit passes: Core and its readers exit with code
    /// 0 before the guardian. A Core that exits otherwise, as one ended by
    /// its process does, is a problem, as one still running when the
    /// guardian exited is.
    #[test]
    fn the_rewrites_core_and_readers_must_each_exit_cleanly_before_the_guardian() {
        let clean = [
            exit(2, "verbatim-outpost-rewrite.exe", 0),
            exit(3, "verbatim-listener-rewrite.exe", 0),
            exit(1, "verbatim-core-rewrite.exe", 0),
            exit(9, "verbatim-guardian.exe", 0),
            exit(4, "verbatim-synth-host.exe", 1),
        ];
        assert_eq!(
            shut_down_problems(&clean, 9, &[], &REWRITE),
            Vec::<String>::new()
        );
        let mut ended = clean.clone();
        ended[2].exit_code = Some(1);
        assert_eq!(
            shut_down_problems(&ended, 9, &[], &REWRITE),
            ["verbatim-core-rewrite.exe process 1 did not shut down cleanly: exit code Some(1)"]
        );
        let mut late = clean.clone();
        late.swap(2, 3);
        assert_eq!(
            shut_down_problems(&late, 9, &[], &REWRITE),
            [
                "verbatim-core-rewrite.exe process 1 was still running when Verbatim exited, and ended with its job"
            ]
        );
    }
}
