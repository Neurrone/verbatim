//! What is kept of a run: its logs, its crash dumps, its defects and its latency.

use std::fmt::Write as _;
use std::path::Path;
use std::{fs, io};

use super::dumps::write_process_dump;
use super::images::Images;
use super::launch_evidence::write_launch_evidence;
use super::{
    CRASH_DUMP_FOLDER, LATENCY_FILE_NAME, NOT_RESPONDING_DUMP_FILE_STEM,
    NOT_RESPONDING_WAIT_CHAINS_FILE_NAME, RUNNER_LOAD_FILE_STEM, STDERR_FILE_NAME, Scenario,
    TIMELINE_FILE_NAME, VERBATIM_DUMP_FILE_STEM, is_remote,
};
use crate::agent_client::AgentClient;
use crate::artifacts::OutpostCrash;
use crate::run_recording::RunFolder;

impl Scenario {
    /// The recording folder of the launch `pid`, if it was recorded on the
    /// rewrite.
    pub(super) fn run_folder(&self, pid: u32) -> Option<RunFolder> {
        self.run_folders
            .iter()
            .find(|(launched, _)| *launched == pid)
            .map(|(_, folder)| folder.clone())
    }

    /// Collects the run's artifacts into `dir`, once Verbatim has exited:
    /// the timeline, the latency report, Verbatim's stderr log and every
    /// outpost and listener log of this launch, Verbatim's audio, and the
    /// crash dumps of Verbatim's processes written during the run. Returns
    /// every artifact that could not be collected, every crash dump, every
    /// line of those logs stating a defect of Verbatim's own
    /// ([`crate::artifacts::defect_lines`]) or holding the run's own text at
    /// the default level ([`crate::artifacts::content_lines`]), and every outpost started
    /// for a process Verbatim was told to ignore, its log named for that
    /// process, each a failure of the run, and every line of an outpost's
    /// log saying it fell back from a remote operation
    /// ([`crate::artifacts::fallback_lines`]), each a failure. In compare
    /// mode, which has no Verbatim, only the timeline.
    pub fn collect_run_artifacts(&mut self, dir: &Path) -> Vec<String> {
        let mut problems = Vec::new();
        if let Err(error) = fs::create_dir_all(dir) {
            return vec![format!("could not create {}: {error}", dir.display())];
        }
        if let Err(error) = fs::write(dir.join(TIMELINE_FILE_NAME), self.timeline.render()) {
            problems.push(format!("could not write the timeline: {error}"));
        }
        if let Err(error) = write_launch_evidence(dir, &self.launch_evidence) {
            problems.push(format!(
                "could not write what was recorded of a launch whose window did not appear: {error}"
            ));
        }
        if let Some(chains) = &self.not_responding_chains
            && let Err(error) = fs::write(
                dir.join(NOT_RESPONDING_WAIT_CHAINS_FILE_NAME),
                chains.join("\n") + "\n",
            )
        {
            problems.push(format!(
                "could not write the wait chains of the windows not responding: {error}"
            ));
        }
        for (pid, dump) in &self.verbatim_dumps {
            if let Err(error) =
                write_process_dump(dir, &format!("{VERBATIM_DUMP_FILE_STEM}-{pid}"), dump)
            {
                problems.push(format!(
                    "could not write the dump of Verbatim's process {pid}: {error}"
                ));
            }
        }
        for (pid, dump) in &self.not_responding_dumps {
            if let Err(error) =
                write_process_dump(dir, &format!("{NOT_RESPONDING_DUMP_FILE_STEM}-{pid}"), dump)
            {
                problems.push(format!(
                    "could not write the dump of process {pid}, not responding: {error}"
                ));
            }
        }
        if let Some(load) = &self.runner_load
            && let Err(error) = fs::write(
                dir.join(format!("{RUNNER_LOAD_FILE_STEM}.txt")),
                load.join("\n") + "\n",
            )
        {
            problems.push(format!("could not write the machine's load: {error}"));
        }
        if self.is_comparing() {
            return problems;
        }
        if let Err(error) = fs::write(dir.join(LATENCY_FILE_NAME), self.latency_csv()) {
            problems.push(format!("could not write the latency report: {error}"));
        }
        match self.agent.read_file(&self.stderr_log_path) {
            Ok(bytes) => {
                problems.extend(log_failures(
                    &dir.join(STDERR_FILE_NAME),
                    &String::from_utf8_lossy(&bytes),
                ));
                if let Err(error) = fs::write(dir.join(STDERR_FILE_NAME), bytes) {
                    problems.push(format!("could not write Verbatim's stderr log: {error}"));
                }
            }
            Err(error) => problems.push(format!(
                "could not read Verbatim's stderr log at {}: {error}",
                self.stderr_log_path
            )),
        }
        match self.pid("collect the logs of") {
            Ok(pid) => problems.extend(self.collect_outpost_logs(pid, dir)),
            Err(error) => problems.push(error.to_string()),
        }
        for (pid, stderr_path) in self.replaced.clone() {
            let replaced_dir = dir.join(format!("replaced-{pid}"));
            if let Err(error) = fs::create_dir_all(&replaced_dir) {
                problems.push(format!(
                    "could not create {}: {error}",
                    replaced_dir.display()
                ));
                continue;
            }
            if let Err(error) = self
                .agent
                .copy_file(&stderr_path, &replaced_dir.join(STDERR_FILE_NAME))
            {
                problems.push(format!(
                    "could not collect the replaced Verbatim's stderr log {stderr_path}: {error}"
                ));
            } else {
                problems.extend(collected_failures(&replaced_dir.join(STDERR_FILE_NAME)));
            }
            problems.extend(self.collect_outpost_logs(pid, &replaced_dir));
        }
        problems.extend(self.collect_crash_dumps(dir));
        problems
    }

    /// The latency report: one line per utterance that carries the time of
    /// the event behind it, with the step it answered.
    fn latency_csv(&self) -> String {
        let mut csv = String::from("step,utterance,event_to_queue_ms,event_to_audio_ms\n");
        for row in self.speech.latency_rows() {
            let quote = |text: &str| format!("\"{}\"", text.replace('"', "\"\""));
            let _ = writeln!(
                csv,
                "{},{},{},{}",
                quote(row.step.as_deref().unwrap_or("")),
                quote(&row.text),
                row.event_to_queue_ms,
                row.event_to_audio_ms
                    .map_or_else(String::new, |ms| ms.to_string())
            );
        }
        csv
    }

    /// Fetches every outpost and listener log the Verbatim launch `pid`
    /// wrote, from `logs\<pid>` next to its executable, into `dir`.
    fn collect_outpost_logs(&mut self, pid: u32, dir: &Path) -> Vec<String> {
        let logs_dir = format!(r"{}\logs\{pid}", self.run_dir);
        let names = match self.agent.list_files(&logs_dir) {
            Ok(names) => names,
            Err(error) => return vec![format!("could not list {logs_dir}: {error}")],
        };
        let mut problems = Vec::new();
        if !names.iter().any(|name| name == "listener.log") {
            problems.push(format!(
                "{logs_dir} holds no listener.log; the focus listener never started"
            ));
        }
        for name in &names {
            let remote_path = format!(r"{logs_dir}\{name}");
            // In chunks: an outpost's debug log over a long flood is larger
            // than one read may be.
            if let Err(error) = self.agent.copy_file(&remote_path, &dir.join(name)) {
                problems.push(format!("could not collect {remote_path}: {error}"));
            } else {
                problems.extend(collected_failures(&dir.join(name)));
                problems.extend(collected_fallbacks(&dir.join(name)));
            }
        }
        for pid in &self.ignored {
            let watching = names.iter().find(|name| {
                outpost_log_names(name, *pid)
                    || (name.starts_with(SPARE_LOG_PREFIX)
                        && fs::read_to_string(dir.join(name))
                            .is_ok_and(|log| log_assigns(&log, *pid)))
            });
            if let Some(name) = watching {
                problems.push(format!(
                    "an outpost was started for process {pid}, which Verbatim was told to ignore (the owner's Windows Terminal): {name}"
                ));
            }
        }
        // Deleted once collected, so a later launch that Windows gives the
        // same process id starts with a folder of its own.
        if let Err(error) = self.agent.delete_folder(&logs_dir) {
            problems.push(format!("could not delete {logs_dir}: {error}"));
        }
        problems
    }

    /// Copies the crash dumps of Verbatim's processes written during the
    /// run into `dir`, each reported as a failure; nothing when crash dumps
    /// are not configured on the agent's machine.
    fn collect_crash_dumps(&mut self, dir: &Path) -> Vec<String> {
        let Some(before) = self.dumps_before.clone() else {
            return Vec::new();
        };
        let Some(after) = crash_dumps(&mut self.agent, self.images) else {
            return vec![format!(
                "could not list {CRASH_DUMP_FOLDER} at the end of the run"
            )];
        };
        let mut problems = Vec::new();
        for name in after.into_iter().filter(|name| !before.contains(name)) {
            let remote = format!(r"{CRASH_DUMP_FOLDER}\{name}");
            // In chunks: a full dump of an outpost is a few hundred
            // megabytes.
            match self.agent.copy_file(&remote, &dir.join(&name)) {
                Ok(()) => {
                    problems.push(format!("a Verbatim process crashed: its dump is {name}"));
                    self.dumps_collected.push(name);
                }
                Err(error) => problems.push(format!(
                    "a Verbatim process crashed, and its dump {remote} could not be copied: {error}"
                )),
            }
        }
        problems
    }

    /// The outposts that crashed during the run, read from the exits the
    /// agent recorded for Verbatim's job once Verbatim has exited and
    /// [`Scenario::collect_run_artifacts`] has copied the crash dumps into
    /// `dir`: every `verbatim-outpost.exe` or `verbatim-listener.exe` the
    /// scenario did not end on
    /// purpose whose exit Windows called abnormal or whose exit code is an
    /// exception code, each with the copy of its dump in `dir` when Windows
    /// Error Reporting wrote one (`<image>.<pid>.dmp`, such as
    /// `verbatim-outpost.exe.4242.dmp`). Each is
    /// also one of [`Scenario::unexpected_exits`], so a crash fails the
    /// scenario as well as being counted here.
    ///
    /// # Errors
    ///
    /// Returns an error if the job's exits cannot be read.
    pub fn outpost_crashes(&mut self, dir: &Path) -> io::Result<Vec<OutpostCrash>> {
        let pid = self.pid("read the outpost crashes of")?;
        let exits = self.agent.job_exits(pid)?;
        Ok(exits
            .into_iter()
            .filter(|exit| {
                self.images.is_child(&exit.image)
                    && !self.expected_exits.contains(&exit.pid)
                    && (exit.abnormal || exit.exit_code.is_some_and(is_exception_code))
            })
            .map(|exit| {
                let name = format!("{}.{}.dmp", exit.image, exit.pid);
                OutpostCrash {
                    pid: exit.pid,
                    exit_code: exit.exit_code,
                    dump: self
                        .dumps_collected
                        .iter()
                        .find(|collected| collected.eq_ignore_ascii_case(&name))
                        .map(|collected| dir.join(collected).display().to_string()),
                }
            })
            .collect())
    }

    /// Copies each recorded launch's folder into `artifacts` and checks it,
    /// the current launch's video reaching `body_end_counter`, the
    /// performance counter when the scenario's body ended. Does nothing
    /// when the run is not recorded.
    ///
    /// # Errors
    ///
    /// Returns an error naming each folder that could not be collected, or
    /// that fails its check.
    pub fn finish_recording(&mut self, artifacts: &Path, body_end_counter: i64) -> io::Result<()> {
        let folders = std::mem::take(&mut self.run_folders);
        let current = self.verbatim_pid();
        let mut problems = Vec::new();
        for (pid, folder) in &folders {
            let name = folder.path.rsplit('\\').next().unwrap_or("recording");
            // The performance counter is the agent's machine's; a remote
            // run's harness reads another's, so it checks no body end.
            let body_end = (Some(*pid) == current && !is_remote()).then_some(body_end_counter);
            problems.extend(folder.collect(&mut self.agent, &artifacts.join(name), body_end));
        }
        if !problems.is_empty() {
            return Err(io::Error::other(problems.join("; ")));
        }
        Ok(())
    }
}

/// The crash dumps in [`CRASH_DUMP_FOLDER`] of Verbatim's processes, or
/// `None` when the folder does not exist, which is when crash dumps are
/// not configured.
/// Whether `exit_code` is an exception code, an `NTSTATUS` of error
/// severity (`0xC0000000` and above), as a process ended by an unhandled
/// exception or a fail-fast exits with.
pub(super) fn is_exception_code(exit_code: i32) -> bool {
    u32::from_ne_bytes(exit_code.to_ne_bytes()) >= 0xC000_0000
}

pub(super) fn crash_dumps(agent: &mut AgentClient, images: &Images) -> Option<Vec<String>> {
    agent.list_files(CRASH_DUMP_FOLDER).ok().map(|names| {
        names
            .into_iter()
            .filter(|name| images.dumped(name))
            .collect()
    })
}

/// The failures of a run whose log is `text`, collected as `path`: one for
/// each defect of Verbatim's own it states
/// ([`crate::artifacts::defect_lines`]), and one for each line of the
/// default level that holds the run's own text
/// ([`crate::artifacts::content_lines`]).
fn log_failures(path: &Path, text: &str) -> Vec<String> {
    let file = path.display().to_string();
    let defects = crate::artifacts::defect_lines(&file, text)
        .into_iter()
        .map(|line| format!("Verbatim logged a defect of its own: {line}"));
    let content = crate::artifacts::content_lines(&file, text, super::run_token())
        .into_iter()
        .map(|line| format!("Verbatim logged a user's text at its default level: {line}"));
    defects.chain(content).collect()
}

/// [`log_failures`] for the log collected as `path`, or the failure to
/// read it.
fn collected_failures(path: &Path) -> Vec<String> {
    match fs::read(path) {
        Ok(bytes) => log_failures(path, &String::from_utf8_lossy(&bytes)),
        Err(error) => vec![format!(
            "could not read {} to check it: {error}",
            path.display()
        )],
    }
}

/// Every remote-operation fallback the log collected as `path` holds
/// ([`crate::artifacts::fallback_lines`]), each a failure, or the failure
/// to read it.
fn collected_fallbacks(path: &Path) -> Vec<String> {
    match fs::read(path) {
        Ok(bytes) => crate::artifacts::fallback_lines(
            &path.display().to_string(),
            &String::from_utf8_lossy(&bytes),
        )
        .into_iter()
        .map(|line| format!("an outpost fell back from a remote operation: {line}"))
        .collect(),
        Err(error) => vec![format!(
            "could not read {} to check it for remote-operation fallbacks: {error}",
            path.display()
        )],
    }
}

/// How the log of a spare outpost is named, `outpost-spare-<launch>.log`:
/// its application is not known when the log is opened, so its assignment
/// line names it ([`log_assigns`]).
const SPARE_LOG_PREFIX: &str = "outpost-spare-";

/// Whether `log`, an outpost's log, has the line an outpost writes when it
/// starts watching process `pid`: "watching its application", with
/// `target_pid=<pid>`, read with its colours' escape sequences removed.
fn log_assigns(log: &str, pid: u32) -> bool {
    let wanted = format!("target_pid={pid}");
    log.lines().any(|line| {
        let plain = strip_ansi(line);
        plain.contains("watching its application")
            && plain.split_whitespace().any(|field| field == wanted)
    })
}

/// `line` without its terminal colour escape sequences (`ESC [ ... m`).
fn strip_ansi(line: &str) -> String {
    let mut plain = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    plain
}

/// Whether `name` is the log of an outpost started for process `pid`, as
/// the supervisor names it: `outpost-<image>-<pid>.log`, or
/// `outpost-<pid>.log` when the image could not be read.
fn outpost_log_names(name: &str, pid: u32) -> bool {
    if name.starts_with(SPARE_LOG_PREFIX) {
        return false;
    }
    let Some(stem) = name
        .strip_prefix("outpost-")
        .and_then(|rest| rest.strip_suffix(".log"))
    else {
        return false;
    };
    let pid_part = stem.rsplit('-').next().unwrap_or(stem);
    pid_part == pid.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A collected log fails its run for a defect, a panic and the run's own
    /// document named at the default level, and for nothing else.
    #[test]
    fn a_log_fails_its_run_for_a_defect_a_panic_and_the_run_s_own_text() {
        let title = super::super::run_token();
        let log = format!(
            "2026-12-17T09:52:33.590112Z core-1 info processes [-] Core is ready\n\
             2026-12-17T09:52:33.590113Z core-1 defect events [-] Core found a defect\n\
             thread 'main' panicked at src/main.rs:1:1:\n\
             2026-12-17T09:52:33.590114Z core-1 input-output speech [3] speaking \"{title}\"\n\
             2026-12-17T09:52:33.590115Z core-1 warning gui [-] no window titled \"{title}\"\n"
        );
        let failures = log_failures(Path::new("stderr.log"), &log);
        let said: Vec<&str> = failures
            .iter()
            .filter_map(|failure| failure.split(": stderr.log: ").next())
            .collect();
        assert_eq!(
            said,
            [
                "Verbatim logged a defect of its own",
                "Verbatim logged a defect of its own",
                "Verbatim logged a user's text at its default level",
            ],
            "{failures:?}"
        );
    }

    #[test]
    fn an_outpost_log_is_told_by_the_pid_it_ends_with() {
        assert!(outpost_log_names(
            "outpost-windowsterminal-29864.log",
            29864
        ));
        assert!(outpost_log_names("outpost-29864.log", 29864));
        assert!(!outpost_log_names(
            "outpost-windowsterminal-129864.log",
            29864
        ));
        assert!(!outpost_log_names("listener.log", 29864));
        assert!(!outpost_log_names("synth-espeak.log", 29864));
        assert!(!outpost_log_names("outpost-spare-7.log", 7));
    }

    #[test]
    fn a_spare_outposts_log_is_told_by_its_assignment_line() {
        let log = "\u{1b}[2m2026-10-16T07:01:28.355579Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m \u{1b}[2mverbatim_outpost::outpost\u{1b}[0m\u{1b}[2m:\u{1b}[0m watching its application \u{1b}[3mtarget_pid\u{1b}[0m\u{1b}[2m=\u{1b}[0m29864 \u{1b}[3mimage\u{1b}[0m\u{1b}[2m=\u{1b}[0m\"windowsterminal\"\n";
        assert!(log_assigns(log, 29864));
        assert!(!log_assigns(log, 2986));
        assert!(!log_assigns(log, 129_864));
        assert!(!log_assigns(
            "a spare, waiting for its application\n",
            29864
        ));
    }
}
