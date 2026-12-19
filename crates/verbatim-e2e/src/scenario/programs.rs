//! What a scenario launches, and its files and events on the agent's machine.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{EventOutcome, ProcessExit, ProcessInfo, ProcessState, WindowInfo};

use verbatim_log::VERBATIM_LOG;

use super::cleanup::{Closing, close_launch};
use super::documents::launch_action;
use super::images::launch_logs_dir;
use super::starting::{Launch, Start};
use super::{Launched, Scenario, WINDOW_TIMEOUT, harness_marker};

impl Scenario {
    /// Closes the application the scenario launched with its window titled
    /// `title`, before the scenario ends, as cleanup closes it
    /// ([`Scenario::clean_up`]), and fails unless it closed and exited.
    ///
    /// # Errors
    ///
    /// Returns an error if the scenario launched no window so titled, or
    /// anything did not close or exit.
    pub fn close_launched(&mut self, title: &str) -> io::Result<()> {
        self.begin_action("close an application", &format!("titled {title:?}"));
        let index = self
            .launched
            .iter()
            .position(|launched| launched.title.as_deref() == Some(title))
            .ok_or_else(|| {
                io::Error::other(format!("the scenario launched no window titled {title:?}"))
            })?;
        let launched = self.launched.remove(index);
        self.started.push(launched.pid);
        self.started.extend(launched.owners.iter().copied());
        let problems = close_launch(&mut self.agent, &launched);
        if problems.is_empty() {
            Ok(())
        } else {
            Err(io::Error::other(problems.join("\n")))
        }
    }

    /// The directory, on the agent's machine, that this run's harness
    /// files go in: the one holding Verbatim's executable.
    #[must_use]
    pub fn run_directory(&self) -> &str {
        &self.run_dir
    }

    /// The path, on the agent's machine, of the harness folder `name` of
    /// this run, deleted with everything in it at cleanup, after the
    /// applications the scenario launched have ended.
    pub fn harness_folder(&mut self, name: &str) -> String {
        let folder = format!(r"{}\{}", self.run_dir, harness_marker(name));
        if !self.folders.contains(&folder) {
            self.folders.push(folder.clone());
        }
        folder
    }

    /// The path, on the agent's machine, of the harness file `name` of this
    /// run with `extension`, deleted at cleanup.
    pub fn harness_file(&mut self, name: &str, extension: &str) -> String {
        let file = format!(r"{}\{}.{extension}", self.run_dir, harness_marker(name));
        if !self.files.contains(&file) {
            self.files.push(file.clone());
        }
        file
    }

    /// Writes a file on the agent's machine, creating or replacing it and
    /// any missing parent directories.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn write_agent_file(&mut self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.agent.write_file(path, contents)
    }

    /// The names of the folders directly inside `path` on the agent's
    /// machine.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn list_agent_folders(&mut self, path: &str) -> io::Result<Vec<String>> {
        self.agent.list_folders(path)
    }

    /// The log of the guardian, Core and the recording process as it stands,
    /// read from the agent's machine: complete once Verbatim has quit, as it
    /// has by a scenario's teardown.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, or in compare mode, which
    /// has no Verbatim.
    pub fn verbatim_log(&mut self) -> io::Result<String> {
        let pid = self.pid("read its log")?;
        let folder = launch_logs_dir(&self.run_dir, pid);
        let bytes = self
            .agent
            .read_whole_file(&format!(r"{folder}\{VERBATIM_LOG}"))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Deletes the folder `path` on the agent's machine, with everything in
    /// it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn delete_agent_folder(&mut self, path: &str) -> io::Result<()> {
        self.agent.delete_folder(path)
    }

    /// Waits up to `timeout`, on changes in its folder, for a file to exist
    /// on the agent's machine, and returns its contents: the evidence a
    /// script the scenario started has reached the point that writes it.
    ///
    /// # Errors
    ///
    /// Returns an error if the file does not appear within `timeout` or
    /// cannot be read.
    pub fn wait_for_agent_file(&mut self, path: &str, timeout: Duration) -> io::Result<Vec<u8>> {
        if !self.agent.wait_for_file(path, timeout)? {
            return Err(io::Error::other(format!(
                "{path} was not written within {timeout:?}"
            )));
        }
        self.agent.read_file(path)
    }

    /// Launches `command` with `args` as `launch` says, its first window,
    /// titled with `launch.title`, a title of this run's own
    /// ([`harness_marker`]) or one no window had before
    /// ([`Scenario::require_absent`]), opened minimized and inactive, then
    /// brings that window forward as clicking its taskbar button does, and
    /// waits for it to take the foreground ([`Launch`] says what each of its
    /// fields adds). The launched process must have exited at cleanup.
    ///
    /// A window opened in front is refused the foreground unless the agent
    /// may allow it, which it may only while it injected the last input
    /// (`books/dev/src/how-to/troubleshooting.md`, "Windows' foreground lock keeps launched
    /// applications behind"); a minimized window restored and set as the
    /// foreground, as Notepad's documents are brought forward, takes it
    /// whatever input came last. A program that ignores the minimized show
    /// state, as msinfo32 does, is minimized by the agent before it is
    /// restored.
    ///
    /// # Errors
    ///
    /// Returns an error if the agent cannot start `command`, no window
    /// titled with the title opens, a file it waits for is not written in
    /// time, the window does not answer UI Automation when it must, it does
    /// not take the foreground, or, when it must be the launched process's
    /// own, another process owns it.
    pub fn launch(
        &mut self,
        command: &str,
        args: &[String],
        launch: Launch<'_>,
    ) -> io::Result<WindowInfo> {
        let title = launch.title;
        self.begin_opening_action("launch a window", &launch_action(command, title));
        let started = match launch.start {
            Start::Minimized => self.agent.launch_minimized(command, args)?,
            Start::WithStdin { output_to } => self
                .agent
                .launch_minimized_with_stdin(command, args, output_to)?,
            Start::Console => self.agent.launch_console(command, args, title)?,
        };
        let launched = started.pid;
        let window = self.bring_forward_once(
            started,
            title,
            Closing::launched(launch.owner_exits),
            launch.ready,
            launch.settled,
            launch.answers_uia,
        )?;
        if launch.owns_window && window.pid != launched {
            return Err(io::Error::other(format!(
                "the window titled {title:?} belongs to {} (pid {}), not to the process the harness launched, pid {launched}: {}",
                window.image,
                window.pid,
                self.foreground_report()
            )));
        }
        Ok(window)
    }

    /// Writes `line` and a line feed to the standard input of `pid`,
    /// launched with [`Start::WithStdin`].
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the process
    /// has no stdin pipe or has exited.
    pub fn write_stdin(&mut self, pid: u32, line: &str) -> io::Result<()> {
        self.begin_action(
            "write to a standard input",
            &format!("{line:?} to process {pid}"),
        );
        self.agent.write_stdin(pid, &format!("{line}\n"))
    }

    /// Launches `command` with `args`, a program with no window of the
    /// scenario's own, such as a launcher that starts the program the run
    /// needs as its child and exits, and records it, so the run's cleanup
    /// ends it with everything in its job, through the agent's handle,
    /// whatever became of it ([`Scenario::clean_up`]). Returns its process
    /// id.
    ///
    /// # Errors
    ///
    /// Returns an error if the agent cannot start `command`.
    pub(crate) fn launch_unwindowed(&mut self, command: &str, args: &[String]) -> io::Result<u32> {
        let launch = self.agent.launch_process(command, args, None, &[], None)?;
        self.launched.push(Launched {
            pid: launch.pid,
            title: None,
            window: None,
            owners: Vec::new(),
            closing: Closing::ByOwner,
            document: None,
            also_exit: Vec::new(),
        });
        Ok(launch.pid)
    }

    /// Waits up to `timeout` for a process of `image` to be running in the
    /// job of `pid`, a launch of the run's, and returns its process id.
    ///
    /// # Errors
    ///
    /// Returns an error when none has joined by then, naming those running.
    pub(crate) fn wait_for_job_process(
        &mut self,
        pid: u32,
        image: &str,
        timeout: Duration,
    ) -> io::Result<u32> {
        self.agent.wait_for_job_process(pid, image, &[], timeout)
    }

    /// Creates the named event `name` on the agent's machine, not yet set,
    /// for a process the scenario launched to set and
    /// [`Scenario::wait_for_event`] to wait on.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn create_event(&mut self, name: &str) -> io::Result<()> {
        self.agent.create_event(name)
    }

    /// Waits up to `timeout` for `pid` to set the event `name`
    /// [`Scenario::create_event`] created: the evidence that the process
    /// reached the point that sets it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, `pid` exits first, or the
    /// event is not set within `timeout`.
    pub fn wait_for_event(&mut self, name: &str, pid: u32, timeout: Duration) -> io::Result<()> {
        match self.agent.wait_for_event(name, pid, timeout)? {
            EventOutcome::Signalled => Ok(()),
            EventOutcome::Exited { exit_code } => Err(io::Error::other(format!(
                "process {pid} exited ({exit_code:?}) before it set {name:?}"
            ))),
            EventOutcome::JobProcessFailed(exit) => Err(io::Error::other(format!(
                "process {pid}'s job had {exit:?} fail before it set {name:?}"
            ))),
            EventOutcome::TimedOut => Err(io::Error::other(format!(
                "process {pid} did not set {name:?} within {timeout:?}"
            ))),
        }
    }

    /// Runs `command` with `args`, a program that hands what it is asked to
    /// a running instance of itself and exits, such as Windows Terminal's
    /// executable opening a tab in a window of the harness's running
    /// Windows Terminal, and waits for it to exit.
    ///
    /// # Errors
    ///
    /// Returns an error if the agent cannot start it or it does not exit
    /// within the window timeout.
    pub fn run_handing_off(&mut self, command: &str, args: &[String]) -> io::Result<()> {
        self.begin_action("run a program", &format!("{command} {}", args.join(" ")));
        let launch = self.agent.launch_process(command, args, None, &[], None)?;
        match self.agent.wait_for_exit(launch.pid, WINDOW_TIMEOUT)? {
            ProcessState::Exited { .. } => Ok(()),
            ProcessState::Running => Err(io::Error::other(format!(
                "{command} (pid {}) did not exit within {WINDOW_TIMEOUT:?}",
                launch.pid
            ))),
        }
    }

    /// Runs `command` with `args` and waits for it to exit with code 0.
    ///
    /// # Errors
    ///
    /// Returns an error if the agent cannot start it, it does not exit
    /// within the window timeout, or it exits with any other code.
    pub fn run_to_success(&mut self, command: &str, args: &[String]) -> io::Result<()> {
        self.begin_action("run a program", &format!("{command} {}", args.join(" ")));
        let launch = self.agent.launch_process(command, args, None, &[], None)?;
        match self.agent.wait_for_exit(launch.pid, WINDOW_TIMEOUT)? {
            ProcessState::Exited { exit_code: Some(0) } => Ok(()),
            state @ (ProcessState::Running | ProcessState::Exited { .. }) => Err(io::Error::other(
                format!("{command} (pid {}) did not succeed: {state:?}", launch.pid),
            )),
        }
    }

    /// The process id of the program the scenario launched last, and the
    /// processes it started that are still running.
    ///
    /// # Errors
    ///
    /// Returns an error if the scenario has launched nothing, or the agent
    /// cannot list them.
    pub fn launched_children(&mut self) -> io::Result<(u32, Vec<ProcessInfo>)> {
        let pid = self
            .launched
            .last()
            .map(|launched| launched.pid)
            .ok_or_else(|| io::Error::other("the scenario has launched no program"))?;
        Ok((pid, self.agent.child_processes(pid)?))
    }

    /// The processes in Verbatim's job that exited and that the scenario
    /// did not end on purpose, other than those that exited cleanly with
    /// code 0: a crash, a kill by Verbatim's own supervisor, or any other
    /// unexpected end of one of Verbatim's processes.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn unexpected_exits(&mut self) -> io::Result<Vec<ProcessExit>> {
        let expected = self.expected_exits.clone();
        let verbatim = self.pid("read the process exits of")?;
        Ok(self
            .agent
            .job_exits(verbatim)?
            .into_iter()
            .filter(|exit| {
                exit.pid != verbatim
                    && !expected.contains(&exit.pid)
                    && (exit.abnormal || exit.exit_code != Some(0))
            })
            .collect())
    }
}
