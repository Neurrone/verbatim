//! The dumps of processes a failure takes: of which, within what time, and the
//! note beside each.

use std::path::Path;
use std::time::{Duration, Instant};
use std::{fs, io};

use verbatim_agent::protocol::ProcessInfo;

use super::images::{REWRITE_CORE, REWRITE_LISTENER, REWRITE_OUTPOST};
use super::launch_evidence::describe_process;
use super::{
    DOCUMENT_MARKER, MIN_DUMP_TIME, NOT_RESPONDING_DUMP_FILE_STEM, PROCESS_DUMP_TIMEOUT,
    ScenarioRun, VERBATIM_DUMP_FILE_STEM,
};
use crate::agent_client::AgentClient;

impl ScenarioRun {
    /// Verbatim's process id; `None` in NVDA's reference run. The processes to dump of
    /// the Verbatim launched as `launched`, in order: Core's, whose state holds
    /// the wait, then the listener and each outpost Core started, never the
    /// guardian, whose state says nothing of the wait
    /// (`books/dev/src/reference/crates/verbatim-e2e.md`, "Speech assertions").
    ///
    /// # Errors
    ///
    /// The agent cannot list the processes.
    fn dumped_processes(&mut self, launched: u32) -> io::Result<Vec<u32>> {
        let guardian = self.agent.child_processes(launched)?;
        let Some(core) = rewrite_core(&guardian) else {
            return Ok(Vec::new());
        };
        let core_children = self.agent.child_processes(core)?;
        Ok(rewrite_dumped(core, &core_children))
    }

    /// Dumps the processes a failed body calls for, after the machine's
    /// load is read ([`ScenarioRun::record_runner_load`]): Verbatim when
    /// `speech_waited_out`, a wait for its speech having run out
    /// ([`crate::speech::SpeechFailure::waited_out`]), or when a window
    /// whose wait chain was read after the application-not-responding
    /// sound is its own, then every other process owning a window not
    /// responding ([`ScenarioRun::record_not_responding_wait_chains`]). Each
    /// one's state, processor time and modules, and its minidump, are kept
    /// as `verbatim-<pid>.txt` and `.dmp`, or
    /// `not-responding-process-<pid>.txt` and `.dmp`, in the scenario's
    /// artifacts. All of them share one deadline,
    /// [`PROCESS_DUMP_TIMEOUT`] from the first, the minute the e2e job's
    /// step limit leaves for a failure's evidence; a process whose turn
    /// comes with less than [`MIN_DUMP_TIME`] left is not dumped, and a
    /// line names it ([`dump_time_left`]). Returns a note a process for
    /// the failure's message; none in NVDA's reference run, which has no Verbatim.
    pub fn record_dumps(&mut self, speech_waited_out: bool) -> Vec<String> {
        let to_dump = std::mem::take(&mut self.to_dump);
        let mut planned: Vec<(u32, DumpKind)> = Vec::new();
        let mut notes = Vec::new();
        if let Some(pid) = self.verbatim_pid()
            && self.verbatim_dumps.is_empty()
        {
            let why = if speech_waited_out {
                Some("a wait for speech ran out")
            } else if to_dump.verbatim_s {
                Some("a window not responding, or the foreground window, is Verbatim's own")
            } else {
                None
            };
            if let Some(why) = why {
                match self.dumped_processes(pid) {
                    Ok(pids) => {
                        planned.extend(pids.into_iter().map(|pid| (pid, DumpKind::Verbatim(why))));
                    }
                    Err(error) => {
                        notes.push(format!(
                            "{why}, but Verbatim's processes could not be listed: {error}"
                        ));
                    }
                }
            }
        }
        planned.extend(
            to_dump
                .others
                .into_iter()
                .map(|pid| (pid, DumpKind::NotResponding)),
        );
        let started = Instant::now();
        for (pid, kind) in planned {
            let (stem, what, why) = kind.names();
            let Some(left) = dump_time_left(started, Instant::now()) else {
                notes.push(skipped_dump_line(what, pid));
                continue;
            };
            let dump = process_dump(&mut self.agent, &self.run_dir, (stem, what), pid, left);
            notes.push(dump_note(why, (stem, what), pid, &dump));
            match kind {
                DumpKind::Verbatim(_) => self.verbatim_dumps.push((pid, dump)),
                DumpKind::NotResponding => self.not_responding_dumps.push((pid, dump)),
            }
        }
        notes
    }
}

/// A process's state, processor time and modules, one fact a line
/// ([`describe_process`]), one line summing it up, and its minidump
/// ([`process_dump`]).
#[derive(Clone, Debug)]
pub(crate) struct ProcessDump {
    /// The facts, one a line, each part that could not be read saying why.
    pub(super) process: Vec<String>,
    /// One line summing the process up.
    pub(super) summary: String,
    /// The minidump's bytes, when it was written and read, or why not.
    pub(super) dump: Result<Vec<u8>, String>,
}

/// The facts and minidump of process `pid`, `what` in a message, for the
/// artifacts `<stem>-<pid>.txt` and `.dmp`, read within `timeout`: the
/// minidump is written by the agent into `run_dir`, its folder for the
/// harness's files, read back, and deleted there.
pub(super) fn process_dump(
    agent: &mut AgentClient,
    run_dir: &str,
    (stem, what): (&str, &str),
    pid: u32,
    timeout: Duration,
) -> ProcessDump {
    let dump_path = format!(r"{run_dir}\{DOCUMENT_MARKER}{stem}-{pid}.dmp");
    let (mut process, summary, written) = match agent.process_diagnostics(pid, &dump_path, timeout)
    {
        Ok(read) => {
            let (process, summary) = describe_process(pid, (stem, what), &read);
            let written = match read.dump_error {
                None => Ok(()),
                Some(error) => Err(error),
            };
            (process, summary, written)
        }
        Err(error) => {
            let why = format!("the {what} {pid} could not be read: {error}");
            (vec![why.clone()], why.clone(), Err(why))
        }
    };
    let dump = written.and_then(|()| {
        agent.read_whole_file(&dump_path).map_err(|error| {
            let why = format!("the minidump could not be read back: {error}");
            process.push(why.clone());
            why
        })
    });
    if let Err(error) = agent.delete_file(&dump_path) {
        process.push(format!(
            "the minidump {dump_path} could not be deleted on the agent's machine: {error}"
        ));
    }
    ProcessDump {
        process,
        summary,
        dump,
    }
}

/// Writes `dump` into `dir` as `<stem>.txt`, its facts one a line, and
/// `<stem>.dmp`, its minidump, when it has one.
pub(super) fn write_process_dump(dir: &Path, stem: &str, dump: &ProcessDump) -> io::Result<()> {
    fs::write(
        dir.join(format!("{stem}.txt")),
        dump.process.join("\n") + "\n",
    )?;
    if let Ok(bytes) = &dump.dump {
        fs::write(dir.join(format!("{stem}.dmp")), bytes)?;
    }
    Ok(())
}

/// The processes the application-not-responding sound calls to be dumped
/// ([`ScenarioRun::record_not_responding_wait_chains`]); none by default.
#[derive(Debug, Default)]
pub(super) struct ToDump {
    /// Whether a window whose wait chain was read is Verbatim's own.
    pub(super) verbatim_s: bool,
    /// Every other process owning a window not responding
    /// ([`not_responding_processes`](super::wait_chains::not_responding_processes)).
    pub(super) others: Vec<u32>,
}

/// Which process [`ScenarioRun::record_dumps`] dumps, and so its files' stem
/// and how its note names it.
#[derive(Clone, Copy, Debug)]
enum DumpKind {
    /// Verbatim, for the reason given.
    Verbatim(&'static str),
    /// Another application, which owns a window not responding.
    NotResponding,
}

impl DumpKind {
    /// The stem of its files, the process as a message names it, and why
    /// it is dumped.
    fn names(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Verbatim(why) => (VERBATIM_DUMP_FILE_STEM, "Verbatim process", why),
            Self::NotResponding => (
                NOT_RESPONDING_DUMP_FILE_STEM,
                "process",
                "another application's window was not responding",
            ),
        }
    }
}

/// The rewrite's Core among the guardian's `children`, none once it has
/// exited.
fn rewrite_core(children: &[ProcessInfo]) -> Option<u32> {
    children
        .iter()
        .find(|child| child.image.eq_ignore_ascii_case(REWRITE_CORE))
        .map(|child| child.pid)
}

/// The rewrite's processes to dump: `core`, then the listener among its
/// `children`, then each outpost, in the order Core started them.
fn rewrite_dumped(core: u32, children: &[ProcessInfo]) -> Vec<u32> {
    let of = |image: &'static str| {
        children
            .iter()
            .filter(move |child| child.image.eq_ignore_ascii_case(image))
            .map(|child| child.pid)
    };
    std::iter::once(core)
        .chain(of(REWRITE_LISTENER))
        .chain(of(REWRITE_OUTPOST))
        .collect()
}

/// The time left for the next of a failed body's dumps, the first begun
/// at `started`, at `now`: what remains of [`PROCESS_DUMP_TIMEOUT`], or
/// `None` when less than [`MIN_DUMP_TIME`] does, so the dump is not
/// started.
fn dump_time_left(started: Instant, now: Instant) -> Option<Duration> {
    PROCESS_DUMP_TIMEOUT
        .checked_sub(now.saturating_duration_since(started))
        .filter(|left| *left >= MIN_DUMP_TIME)
}

/// The line naming a process `pid`, `what` in a message, whose dump was
/// not started because the failure's dumps had used their time.
fn skipped_dump_line(what: &str, pid: u32) -> String {
    format!(
        "the {what} {pid} was not dumped: the failure's dumps had used the {} s they may take together",
        PROCESS_DUMP_TIMEOUT.as_secs()
    )
}

/// The note on `dump`, of process `pid`, dumped because `why`, with its
/// files `<stem>-<pid>.txt` and, when written, `.dmp`; or, when its
/// minidump was not written or read back, saying so and why.
fn dump_note(why: &str, (stem, what): (&str, &str), pid: u32, dump: &ProcessDump) -> String {
    match &dump.dump {
        Ok(_) => format!(
            "{why}, so the {what} {pid} was dumped: {}; see {stem}-{pid}.txt and {stem}-{pid}.dmp",
            dump.summary
        ),
        Err(error) => format!(
            "{why}, but the {what} {pid} could not be dumped: {error}; {}; see {stem}-{pid}.txt",
            dump.summary
        ),
    }
}

#[cfg(test)]
mod tests {
    use verbatim_agent::protocol::{ForegroundInfo, WindowInfo};

    use super::*;
    use crate::scenario::wait_chains::{
        chain_windows, not_responding_processes, owns_a_chain_window,
    };

    /// A rewrite run's wait out dumps Core, then the listener, then each
    /// outpost, never the guardian, whose children are Core and the recorder
    /// (`books/dev/src/reference/crates/verbatim-e2e.md`, "Speech assertions").
    #[test]
    fn a_rewrite_run_dumps_core_then_the_listener_then_the_outposts_and_not_the_guardian() {
        let process = |pid, image: &str| ProcessInfo {
            pid,
            image: image.to_owned(),
        };
        let guardian = [
            process(7, "verbatim-recorder.exe"),
            process(1, "Verbatim-Core-Rewrite.exe"),
        ];
        let core = rewrite_core(&guardian).expect("Core is the guardian's child");
        assert_eq!(core, 1);
        let children = [
            process(4, "verbatim-outpost-rewrite.exe"),
            process(2, "verbatim-listener-rewrite.exe"),
            process(5, "verbatim-outpost-rewrite.exe"),
            process(6, "verbatim-synth-host.exe"),
        ];
        assert_eq!(rewrite_dumped(core, &children), [1, 2, 4, 5]);
        assert_eq!(rewrite_core(&[process(7, "verbatim-recorder.exe")]), None);
    }

    /// After the not-responding sound the chains are read for each window
    /// not responding, once, then the foreground window; Verbatim is
    /// dumped only when its process owns one of them, never for another
    /// application's window or a window of its own that is neither; and
    /// every other process owning a window not responding is dumped once,
    /// never one whose window only holds the foreground.
    #[test]
    fn verbatim_is_dumped_for_a_chain_window_of_its_own_and_others_for_a_hung_one() {
        let window = |window: u64, pid: u32, hung: bool| WindowInfo {
            window,
            pid,
            title: String::new(),
            class: String::new(),
            image: String::new(),
            cloaked: false,
            minimized: false,
            hung,
            no_activate: false,
            hidden: false,
            root_owner: window,
        };
        let handles = |desktop: &ForegroundInfo| {
            let (windows, any_hung) = chain_windows(desktop);
            let windows: Vec<u64> = windows.iter().map(|window| window.window).collect();
            (windows, any_hung)
        };
        // Verbatim, pid 5380, owns the not-responding foreground dialog,
        // listed twice, and a responding window behind it.
        let own_dialog = ForegroundInfo {
            foreground: Some(window(0x10292, 5380, true)),
            windows: vec![
                window(0x10292, 5380, true),
                window(0x200, 940, false),
                window(0x300, 5380, false),
            ],
        };
        assert_eq!(handles(&own_dialog), (vec![0x10292], true));
        assert!(owns_a_chain_window(&own_dialog, 5380));
        assert!(!owns_a_chain_window(&own_dialog, 940));
        assert_eq!(
            not_responding_processes(&own_dialog, Some(5380)),
            Vec::<u32>::new()
        );
        // Another application's window is not responding behind Verbatim's
        // responding foreground window: both are read, and both own one.
        let other_hung = ForegroundInfo {
            foreground: Some(window(0x300, 5380, false)),
            windows: vec![window(0x300, 5380, false), window(0x200, 940, true)],
        };
        assert_eq!(handles(&other_hung), (vec![0x200, 0x300], true));
        assert!(owns_a_chain_window(&other_hung, 5380));
        assert!(owns_a_chain_window(&other_hung, 940));
        assert_eq!(not_responding_processes(&other_hung, Some(5380)), vec![940]);
        // Explorer, pid 7012, has two windows not responding, the
        // foreground one among them, and another application, pid 1180,
        // one more: each process is dumped once, in order.
        let explorer_hung = ForegroundInfo {
            foreground: Some(window(0x400, 7012, true)),
            windows: vec![
                window(0x400, 7012, true),
                window(0x500, 1180, true),
                window(0x600, 7012, true),
                window(0x300, 5380, false),
            ],
        };
        assert_eq!(handles(&explorer_hung), (vec![0x400, 0x500, 0x600], true));
        assert!(!owns_a_chain_window(&explorer_hung, 5380));
        assert_eq!(
            not_responding_processes(&explorer_hung, Some(5380)),
            vec![7012, 1180]
        );
        assert_eq!(
            not_responding_processes(&explorer_hung, None),
            vec![7012, 1180]
        );
        // Nothing is reported as not responding and another application
        // holds the foreground: Verbatim's window behind it is not read.
        let none_hung = ForegroundInfo {
            foreground: Some(window(0x200, 940, false)),
            windows: vec![window(0x200, 940, false), window(0x300, 5380, false)],
        };
        assert_eq!(handles(&none_hung), (vec![0x200], false));
        assert!(!owns_a_chain_window(&none_hung, 5380));
        assert_eq!(
            not_responding_processes(&none_hung, Some(5380)),
            Vec::<u32>::new()
        );
        // The foreground window is reported as not responding but missing
        // from the list of windows: it is read, and its process dumped.
        let hung_foreground_only = ForegroundInfo {
            foreground: Some(window(0x700, 3312, true)),
            windows: vec![window(0x300, 5380, false)],
        };
        assert_eq!(handles(&hung_foreground_only), (vec![0x700], true));
        assert_eq!(
            not_responding_processes(&hung_foreground_only, Some(5380)),
            vec![3312]
        );
        let empty = ForegroundInfo {
            foreground: None,
            windows: Vec::new(),
        };
        assert_eq!(handles(&empty), (Vec::new(), false));
        assert!(!owns_a_chain_window(&empty, 5380));
    }

    /// A failure's dumps share one deadline: each starts with what is left
    /// of it, and one whose turn comes with less than a second left is
    /// skipped with a line naming the process and why.
    #[test]
    fn a_failure_s_dumps_share_one_deadline() {
        let started = Instant::now();
        let at = |seconds: u64| started + Duration::from_secs(seconds);
        assert_eq!(
            dump_time_left(started, started),
            Some(Duration::from_secs(60))
        );
        assert_eq!(
            dump_time_left(started, at(45)),
            Some(Duration::from_secs(15))
        );
        assert_eq!(
            dump_time_left(started, at(59)),
            Some(Duration::from_secs(1))
        );
        assert_eq!(
            dump_time_left(started, at(59) + Duration::from_millis(1)),
            None
        );
        assert_eq!(dump_time_left(started, at(120)), None);
        assert_eq!(
            skipped_dump_line("process", 7012),
            "the process 7012 was not dumped: the failure's dumps had used the 60 s they may take together"
        );
    }

    /// A dump's note says it was dumped and names both files, or, when
    /// its minidump was refused, that it could not be dumped and why,
    /// naming only the facts' file.
    #[test]
    fn a_dump_s_note_says_whether_it_was_dumped() {
        let dumped = ProcessDump {
            process: Vec::new(),
            summary: "process 7012: running".to_owned(),
            dump: Ok(b"MDMP".to_vec()),
        };
        let refused = ProcessDump {
            dump: Err("the process could not be opened: Access is denied.".to_owned()),
            ..dumped.clone()
        };
        let names = (NOT_RESPONDING_DUMP_FILE_STEM, "process");
        assert_eq!(
            dump_note("a window hung", names, 7012, &dumped),
            "a window hung, so the process 7012 was dumped: process 7012: running; see not-responding-process-7012.txt and not-responding-process-7012.dmp"
        );
        assert_eq!(
            dump_note("a window hung", names, 7012, &refused),
            "a window hung, but the process 7012 could not be dumped: the process could not be opened: Access is denied.; process 7012: running; see not-responding-process-7012.txt"
        );
    }
}
