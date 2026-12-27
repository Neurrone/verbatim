//! The run's own Verbatim: its processes ended, replaced and quit, and whether
//! each shut down cleanly.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{
    EventOutcome, LaunchEnd, ProcessExit, ProcessInfo, ProcessState, WindowCondition,
};
use verbatim_control::client::Client as ControlClient;
use verbatim_control::protocol::{Frame, Request};

use verbatim_log::VERBATIM_LOG;

use super::collected::is_exception_code;
use super::images::{Images, SYNTH_HOST_IMAGE};
use super::starting::{
    READY_EVENT_ENV, connect_with, no_verbatim, ready_event_name, ready_timeout, require_ready,
};
use super::{
    JOB_EMPTY_TIMEOUT, QUIT_TIMEOUT, Reader, STDERR_FILE_NAME, ScenarioRun, VerbatimRun,
    VerbatimState, WINDOW_TIMEOUT,
};
use crate::agent_client::AgentClient;
use crate::run_recording::RunFolder;
use crate::{ENDPOINT_ENV, endpoint};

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

    /// Ends one of Verbatim's own processes, which the scenario then
    /// expects to have exited, and waits for it to go.
    ///
    /// # Errors
    ///
    /// Returns an error if the process cannot be ended or does not exit
    /// within `timeout`.
    pub fn end_verbatim_process(&mut self, pid: u32, timeout: Duration) -> io::Result<()> {
        self.pid("end a process of (end_verbatim_process)")?;
        self.expected_exits.push(pid);
        self.agent.kill_process(pid)?;
        match self.agent.wait_for_exit(pid, timeout)? {
            ProcessState::Exited { .. } => Ok(()),
            ProcessState::Running => Err(io::Error::other(format!(
                "process {pid} did not exit within {timeout:?}"
            ))),
        }
    }

    /// Waits up to `timeout` for a process of `image`, such as
    /// `verbatim-listener-rewrite.exe`, other than those in `known`, to be running
    /// in Verbatim's job, on the job's own messages: the evidence that
    /// Verbatim replaced one the scenario ended. Returns its process id.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or none joined in time.
    pub fn wait_for_verbatim_process(
        &mut self,
        image: &str,
        known: &[u32],
        timeout: Duration,
    ) -> io::Result<u32> {
        let pid = self.pid("wait for a process of (wait_for_verbatim_process)")?;
        self.agent
            .wait_for_job_process(pid, image, known, timeout)
            .map(|(joined, _)| joined)
    }

    /// Starts a second Verbatim, as a user starting it again does, which
    /// replaces the running one, and goes on with the second. First, as
    /// before any input, Verbatim is idle and every utterance it queued
    /// has been asserted. The running Verbatim must then exit with code 0,
    /// every outpost and listener of its job shut down cleanly
    /// ([`ScenarioRun::outposts_shut_down_cleanly`]), and its speech
    /// connection end with nothing more said; the second must say it is
    /// ready. Its speech is pushed to the same timeline, and its startup
    /// speech is the next the scenario asserts. The replaced Verbatim's
    /// standard error and every log of its folder are collected with the
    /// run's artifacts.
    /// Until the second is connected to, the scenario has no control
    /// connection, so a failure on the way leaves both to
    /// [`ScenarioRun::quit_verbatim`], which ends each still running by its
    /// process id.
    ///
    /// # Errors
    ///
    /// Returns an error if the second cannot be launched or connected to,
    /// the first does not exit with code 0 or leaves its processes
    /// unclean, its speech connection does not end, or the second does not
    /// become ready.
    ///
    /// # Panics
    ///
    /// Panics if Verbatim does not become idle or anything said was not
    /// asserted, before the second start or as the first exits.
    pub fn replace_verbatim(&mut self) -> io::Result<()> {
        let replaced = self.pid("replace (replace_verbatim)")?;
        self.speech.expect_nothing_more(self.last_input);
        self.timeline.push_action("start a second Verbatim", "");
        let agent_addr =
            endpoint().ok_or_else(|| io::Error::other(format!("{ENDPOINT_ENV} is not set")))?;
        let ready_event = ready_event_name();
        self.agent.create_event(&ready_event)?;
        let Reader::Verbatim(run) = &mut self.reader else {
            return Err(no_verbatim("replace (replace_verbatim)"));
        };
        let mut env = vec![(READY_EVENT_ENV.to_owned(), ready_event.clone())];
        env.extend(run.env.iter().cloned());
        let stderr_path = replacement_stderr_path(&self.stderr_log_path);
        // Its own empty folder, which its guardian checks before it asks
        // the first to replace itself.
        let folder = if self.run_folders.is_empty() {
            None
        } else {
            RunFolder::before_launch(
                &mut self.agent,
                &self.run_dir,
                &format!("recording-{}", self.run_folders.len() + 1),
                run.level,
            )?
        };
        let waited = ready_timeout(folder.as_ref());
        let (launched, ignored) = self.agent.launch_verbatim(
            &run.exe,
            folder.as_ref(),
            &self.run_dir,
            &env,
            &stderr_path,
        )?;
        if let Some(folder) = folder {
            self.run_folders.push((launched.pid, folder));
        }
        // From here the second is the scenario's Verbatim, for cleanup to
        // end whatever happens next; the first's artifacts are kept.
        let replaced_stderr = std::mem::replace(&mut self.stderr_log_path, stderr_path);
        self.replaced.push((replaced, replaced_stderr));
        run.pid = launched.pid;
        run.state = VerbatimState::Unconnected;
        run.ready_event.clone_from(&ready_event);
        self.ignored = ignored;
        self.last_input = None;
        match self.agent.wait_for_exit(replaced, QUIT_TIMEOUT)? {
            ProcessState::Exited { exit_code: Some(0) } => {}
            ProcessState::Exited { exit_code } => {
                return Err(io::Error::other(format!(
                    "the replaced Verbatim (pid {replaced}) exited with {exit_code:?}"
                )));
            }
            ProcessState::Running => {
                return Err(io::Error::other(format!(
                    "the replaced Verbatim (pid {replaced}) is still running {QUIT_TIMEOUT:?} after the second start"
                )));
            }
        }
        let problems = self.children_shut_down_cleanly(replaced)?;
        if !problems.is_empty() {
            return Err(io::Error::other(format!(
                "the replaced Verbatim (pid {replaced}) did not shut down cleanly: {}",
                problems.join("; ")
            )));
        }
        self.speech.take_until_the_end().map_err(io::Error::other)?;
        self.speech
            .require_all_asserted("after the replaced Verbatim exited");
        match self
            .agent
            .wait_for_event(&ready_event, launched.pid, waited)?
        {
            EventOutcome::Signalled => {}
            EventOutcome::Exited { exit_code } => {
                return Err(io::Error::other(format!(
                    "the second Verbatim exited ({exit_code:?}) before it was ready; see {VERBATIM_LOG} and {STDERR_FILE_NAME} in the scenario's artifacts"
                )));
            }
            EventOutcome::JobProcessFailed(exit) => {
                return Err(io::Error::other(format!(
                    "the second Verbatim's {} (pid {}) exited before it was ready, with exit code {:?}{}; see {VERBATIM_LOG} and {STDERR_FILE_NAME} in the scenario's artifacts",
                    exit.image,
                    exit.pid,
                    exit.exit_code,
                    if exit.abnormal { ", abnormally" } else { "" }
                )));
            }
            EventOutcome::TimedOut => {
                return Err(io::Error::other(format!(
                    "the second Verbatim did not say it was ready within {waited:?}"
                )));
            }
        }
        let (mut control, speech) =
            connect_with(&agent_addr, self.timeline.clone(), self.images.bound)?;
        require_ready(&mut control)?;
        if let Reader::Verbatim(run) = &mut self.reader {
            run.state = VerbatimState::Connected(control);
        }
        self.speech = speech;
        Ok(())
    }

    /// Ends, by process id and with everything in its job, each Verbatim
    /// the scenario started that may still be running: the one it runs
    /// with and each a second start replaced, one of which a failed
    /// replacement can leave running ([`end_with_its_recording`]). Each job's
    /// emptying, on the agent's job handle, is the evidence that none of its
    /// processes still holds a log open when the logs are collected and
    /// deleted. Returns each one that could not be ended.
    pub(super) fn end_by_pid(&mut self) -> Vec<String> {
        let pids: Vec<u32> = self
            .replaced
            .iter()
            .map(|(pid, _)| *pid)
            .chain(self.verbatim_pid())
            .collect();
        let mut problems = Vec::new();
        for pid in pids {
            let folder = self.run_folder(pid);
            if let Err(error) = end_with_its_recording(&mut self.agent, pid, folder.as_ref()) {
                problems.push(format!(
                    "could not end Verbatim (pid {pid}) cleanly: {error}"
                ));
            }
        }
        problems
    }

    /// Asks Verbatim to exit cleanly (`Request::Quit`), and waits on its
    /// process handle for it to exit with code 0. A second start
    /// ([`ScenarioRun::replace_verbatim`]) that failed before it was connected
    /// to leaves no connection to ask: every Verbatim the scenario started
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
                    "Verbatim (pid {pid}) has no control connection, since its start as a replacement did not finish, so every Verbatim the scenario started was ended by its process id"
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
        self.children_shut_down_cleanly(pid)
    }

    /// [`ScenarioRun::outposts_shut_down_cleanly`] for the Verbatim `pid`,
    /// once it has exited.
    fn children_shut_down_cleanly(&mut self, pid: u32) -> io::Result<Vec<String>> {
        // A recorded run's recording process is in the launch's job and
        // outlives the guardian until it has finished the folder.
        let mut problems = Vec::new();
        if let Some(folder) = self.run_folder(pid)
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

/// The path of the stderr log of the Verbatim that replaces the one
/// writing to `stderr_path`: the same name with `-replacement` before its
/// extension, so the two do not share one file.
fn replacement_stderr_path(stderr_path: &str) -> String {
    match stderr_path.rsplit_once('.') {
        Some((stem, extension)) => format!("{stem}-replacement.{extension}"),
        None => format!("{stderr_path}-replacement"),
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
