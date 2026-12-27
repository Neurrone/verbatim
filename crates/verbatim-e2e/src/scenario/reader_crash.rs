//! A scenario file's `fault crash-listener` and `fault crash-outposts`
//! steps: every running reader of the kind, a child of Core's, crashed
//! from outside by an access violation on a new thread of its
//! ([`AgentClient::crash_process`](crate::agent_client::AgentClient::crash_process)),
//! which its own unhandled-exception filter ends with the exception's
//! code; each waited for to exit with that code, and as many readers of
//! the kind that are none of them waited for in Verbatim's job, the
//! replacements Core starts
//! (`books/dev/src/explanation/design/containment.md`, "What a child's end
//! causes"). Core's line of each crashed reader's end, bound to its pid, is
//! required in the log, and so is its line of a minidump for each, whose file
//! is there unless newer dumps have pruned it
//! (`books/dev/src/explanation/design/dumps.md`).
//!
//! Every wait ends on evidence within a bound: each crashed reader's exit
//! within [`CRASH_EXIT_BOUND`], and the replacements' joining Verbatim's
//! job within one ready bound.

use std::io;
use std::time::{Duration, Instant};

use verbatim_agent::protocol::{KillOutcome, ProcessExit, ProcessState};
use verbatim_log::{Line, VERBATIM_LOG};
use verbatim_recording::dump::KEPT;
use verbatim_scenario::scenario::ReaderCrash;

use super::ScenarioRun;
use super::images::{REWRITE_LISTENER, REWRITE_OUTPOST, launch_logs_dir};
use super::starting::ready_timeout;

/// How long a crashed reader is given to exit: its filter ends it at once.
const CRASH_EXIT_BOUND: Duration = Duration::from_secs(10);

/// `STATUS_ACCESS_VIOLATION`, the code a crashed reader exits with.
const ACCESS_VIOLATION: u32 = 0xC000_0005;

/// One crash a scenario raised in its readers.
#[derive(Clone, Debug)]
pub(super) struct ReaderCrashed {
    /// When the crash was raised, on the run's clock, in microseconds.
    requested_us: u64,
    /// The name of the Core whose readers crashed, in the logs, such as
    /// `core-1`.
    core: String,
    /// The pids of the readers crashed.
    pids: Vec<u32>,
    /// The process id of that Core, which names its dumps.
    core_pid: u32,
}

/// The executable of the readers `crash` crashes.
const fn image(crash: ReaderCrash) -> &'static str {
    match crash {
        ReaderCrash::Listener => REWRITE_LISTENER,
        ReaderCrash::Outposts => REWRITE_OUTPOST,
    }
}

impl ScenarioRun {
    /// Suspends Core's focus listener, so that it hears nothing more until
    /// it is crashed.
    ///
    /// # Errors
    ///
    /// Returns an error if Core runs no listener or it cannot be suspended.
    pub(crate) fn suspend_listener(&mut self) -> io::Result<u32> {
        let core = self.core("suspend the listener of (unheard)")?;
        let mut children = self.agent.child_processes(core)?.into_iter();
        let listener = children
            .find(|child| child.image.eq_ignore_ascii_case(REWRITE_LISTENER))
            .ok_or_else(|| io::Error::other("Core runs no listener to suspend"))?;
        self.timeline.push_action("suspend", "listener");
        match self.agent.suspend_process(listener.pid)? {
            KillOutcome::Terminated => Ok(listener.pid),
            KillOutcome::AlreadyExited => Err(io::Error::other(
                "the listener exited before it was suspended",
            )),
        }
    }

    /// Holds every thread of process `pid` still, as one that hangs, or lets it
    /// go on.
    ///
    /// # Errors
    ///
    /// Returns an error if Windows refuses, or the program has ended.
    pub(crate) fn hold_still(&mut self, pid: u32, still: bool) -> io::Result<()> {
        let word = if still { "hang" } else { "recover" };
        self.timeline.push_action(word, &format!("process {pid}"));
        let outcome = if still {
            self.agent.suspend_process(pid)?
        } else {
            self.agent.resume_process(pid)?
        };
        match outcome {
            KillOutcome::Terminated => Ok(()),
            KillOutcome::AlreadyExited => {
                Err(io::Error::other(format!("{word}: process {pid} has ended")))
            }
        }
    }

    /// Crashes every running reader of `crash`'s kind, waits for each to
    /// exit with `STATUS_ACCESS_VIOLATION`, then for one reader of the kind
    /// that is none of them to join Verbatim's job per reader crashed. The
    /// crashed readers' exits are expected from then on, and Core's lines
    /// of their ends ([`ReaderCrashed::caused`]), which the run requires
    /// ([`ReaderCrashed::missing_lines`]).
    ///
    /// # Errors
    ///
    /// Returns an error if Verbatim has no Core or no such reader, a
    /// reader cannot be crashed, does not exit within its bound or exits
    /// with another code, or fewer replacements than readers crashed join
    /// within the ready bound.
    pub(crate) fn crash_readers(&mut self, crash: ReaderCrash) -> io::Result<()> {
        let pid = self.pid("crash a reader of (fault)")?;
        let core = self.core("crash a reader of (fault)")?;
        let image = image(crash);
        let crashed: Vec<u32> = self
            .agent
            .child_processes(core)?
            .into_iter()
            .filter(|child| child.image.eq_ignore_ascii_case(image))
            .map(|child| child.pid)
            .collect();
        if crashed.is_empty() {
            return Err(io::Error::other(format!(
                "Core (pid {core}) runs no {image} to crash"
            )));
        }
        self.timeline.push_action("fault", crash.word());
        let requested_us = verbatim_process::clock::now_us();
        self.expected_exits.extend(&crashed);
        for &reader in &crashed {
            match self.agent.crash_process(reader)? {
                KillOutcome::Terminated => {}
                KillOutcome::AlreadyExited => {
                    return Err(io::Error::other(format!(
                        "{image} (pid {reader}) exited before its crash was raised"
                    )));
                }
            }
        }
        for &reader in &crashed {
            match self.agent.wait_for_exit(reader, CRASH_EXIT_BOUND)? {
                ProcessState::Exited { exit_code }
                    if exit_code.map(i32::cast_unsigned) == Some(ACCESS_VIOLATION) => {}
                ProcessState::Exited { exit_code } => {
                    return Err(io::Error::other(format!(
                        "{image} (pid {reader}) exited with {exit_code:?} after its crash, not STATUS_ACCESS_VIOLATION"
                    )));
                }
                ProcessState::Running => {
                    return Err(io::Error::other(format!(
                        "{image} (pid {reader}) still ran {CRASH_EXIT_BOUND:?} after its crash"
                    )));
                }
            }
        }
        let folder = self.run_folders.last().map(|(_, folder)| folder.clone());
        let deadline = Instant::now() + ready_timeout(folder.as_ref());
        let mut known = crashed.clone();
        for _ in &crashed {
            let left = deadline.saturating_duration_since(Instant::now());
            let (joined, _) = self.agent.wait_for_job_process(pid, image, &known, left)?;
            known.push(joined);
        }
        self.reader_crashes.push(ReaderCrashed {
            requested_us,
            core: format!("core-{}", self.restarts.len() + 1),
            pids: crashed,
            core_pid: core,
        });
        Ok(())
    }

    /// A problem for each reader a crash ended whose end Core did not log
    /// in `log`, the text of Verbatim's log.
    pub(super) fn missing_crash_lines(&self, log: &str) -> Vec<String> {
        self.reader_crashes
            .iter()
            .flat_map(|crash| crash.missing_lines(log))
            .collect()
    }

    /// `exits`, unexpected ones of Verbatim's job, but the clones of the
    /// snapshots Core took of the readers a step crashed: each is a process
    /// in the job the harness launched Verbatim in, which Core ends with its
    /// snapshot, and which Core's log names by its pid ([`is_clones_exit`]).
    ///
    /// # Errors
    ///
    /// Returns an error if Verbatim's log cannot be read.
    pub fn but_crashed_readers_clones(
        &mut self,
        mut exits: Vec<ProcessExit>,
    ) -> io::Result<Vec<ProcessExit>> {
        if self.reader_crashes.is_empty() || exits.is_empty() {
            return Ok(exits);
        }
        let pid = self.pid("read the log of")?;
        let logs = launch_logs_dir(&self.run_dir, pid);
        let log = self
            .agent
            .read_whole_file(&format!(r"{logs}\{VERBATIM_LOG}"))?;
        let clones = clones_of(&self.reader_crashes, &String::from_utf8_lossy(&log));
        exits.retain(|exit| !is_clones_exit(&clones, exit));
        Ok(exits)
    }

    /// A problem for each Core that wrote fewer crashed readers' minidumps
    /// in `log`, the text of Verbatim's log, than readers of its crashed, and
    /// for each minidump among the newest dumps, which are kept, whose file
    /// is not there.
    pub(super) fn missing_minidumps(&mut self, log: &str) -> Vec<String> {
        if self.reader_crashes.is_empty() {
            return Vec::new();
        }
        let dumps = Dumped::of_log(log);
        let mut problems = too_few_minidumps(&self.reader_crashes, &dumps);
        for path in kept_minidumps(&dumps) {
            let Some((folder, name)) = path.rsplit_once('\\') else {
                problems.push(format!("the minidump's path {path} has no folder"));
                continue;
            };
            match self.agent.list_files(folder) {
                Ok(names) if names.iter().any(|found| found == name) => {}
                Ok(names) => problems.push(format!(
                    "Core wrote the minidump {path}, which is not there; {folder} holds {names:?}"
                )),
                Err(error) => problems.push(format!("could not list {folder}: {error}")),
            }
        }
        problems
    }
}

/// The pids of the clones of the snapshots `log` says were taken of the
/// readers of `crashes`, each by its own Core, since it crashed.
fn clones_of(crashes: &[ReaderCrashed], log: &str) -> Vec<u32> {
    log.lines()
        .filter_map(|line| {
            let read = Line::parse(line)?;
            let fields = read.said.strip_prefix("a child is snapshotted ")?;
            let pid = crate::artifacts::field(fields, "pid")?.parse().ok()?;
            let at = crate::artifacts::parse_utc_us(read.head.time)?;
            crashes
                .iter()
                .any(|crash| {
                    read.head.process == crash.core
                        && crash.pids.contains(&pid)
                        && at >= crash.requested_us
                })
                .then_some(())?;
            let clone = crate::artifacts::field(fields, "clone")?;
            clone.strip_prefix("Some(")?.strip_suffix(')')?.parse().ok()
        })
        .collect()
}

/// Whether `exit`, an unexpected one, is that of one of `clones`, by their
/// pids. Core ends a clone with code 0, which is no unexpected exit, so one is
/// unexpected only where it was gone before the agent could open it, and has
/// no code; a later process given its pid is not taken for it.
fn is_clones_exit(clones: &[u32], exit: &ProcessExit) -> bool {
    clones.contains(&exit.pid) && !exit.abnormal && exit.exit_code.is_none()
}

/// A file of a dump Core said it wrote.
#[derive(Debug, PartialEq, Eq)]
struct Dumped<'a> {
    /// The Core, in the logs, such as `core-1`.
    core: &'a str,
    /// When, on the run's clock, in microseconds.
    at_us: u64,
    /// The minidump, or the trace's folder.
    path: &'a str,
}

impl<'a> Dumped<'a> {
    /// Each in `log`, in order.
    fn of_log(log: &'a str) -> Vec<Self> {
        log.lines()
            .filter_map(|line| {
                let read = Line::parse(line)?;
                let path = ["a minidump was written path=", "a dump was written path="]
                    .into_iter()
                    .find_map(|said| read.said.strip_prefix(said))?;
                read.head.process.starts_with("core-").then_some(())?;
                Some(Self {
                    core: read.head.process,
                    at_us: crate::artifacts::parse_utc_us(read.head.time)?,
                    path,
                })
            })
            .collect()
    }

    /// The name of its dump, one for a minidump and its trace.
    fn name(&self) -> &'a str {
        self.path.strip_suffix(MINIDUMP).unwrap_or(self.path)
    }
}

/// The ending of a minidump's name.
const MINIDUMP: &str = ".dmp";

/// The ending of a crashed reader's.
const CRASHED: &str = "-crashed.dmp";

/// A problem for each Core of `crashes` with fewer minidumps of crashed
/// readers in `dumps`, written since its first crash, than readers crashed.
fn too_few_minidumps(crashes: &[ReaderCrashed], dumps: &[Dumped<'_>]) -> Vec<String> {
    let cores: std::collections::BTreeSet<&str> =
        crashes.iter().map(|crash| crash.core.as_str()).collect();
    cores
        .into_iter()
        .filter_map(|core| {
            let of_core = || crashes.iter().filter(|crash| crash.core == core);
            let expected: usize = of_core().map(|crash| crash.pids.len()).sum();
            let since = of_core().map(|crash| crash.requested_us).min()?;
            let written = dumps
                .iter()
                .filter(|dump| {
                    dump.core == core && dump.at_us >= since && dump.path.ends_with(CRASHED)
                })
                .count();
            (written < expected).then(|| {
                format!(
                    "{core} wrote {written} minidumps of the {expected} readers of its that crashed"
                )
            })
        })
        .collect()
}

/// The minidumps among the newest [`KEPT`] of `dumps`, which no later one
/// pruned.
fn kept_minidumps<'a>(dumps: &[Dumped<'a>]) -> Vec<&'a str> {
    let mut names: Vec<&str> = Vec::new();
    for dump in dumps {
        if !names.contains(&dump.name()) {
            names.push(dump.name());
        }
    }
    let newest: Vec<&str> = names.into_iter().rev().take(KEPT).collect();
    dumps
        .iter()
        .filter(|dump| dump.path.ends_with(MINIDUMP) && newest.contains(&dump.name()))
        .map(|dump| dump.path)
        .collect()
}

impl ReaderCrashed {
    /// The process id of the Core whose readers crashed.
    pub(super) const fn core_pid(&self) -> u32 {
        self.core_pid
    }

    /// Whether the crash caused `line`: the defect Core writes of a
    /// crashed reader's end read as the crash's, after the crash was
    /// raised.
    pub(super) fn caused(&self, line: &str) -> bool {
        self.ended(line).is_some()
    }

    /// The pid of the crashed reader whose end `line` is Core's defect
    /// of, written after the crash was raised.
    fn ended(&self, line: &str) -> Option<u32> {
        let read = Line::parse(line)?;
        let fields = read.said.strip_prefix("a child ended at a defect ")?;
        let pid = crate::artifacts::field(fields, "pid")?.parse().ok()?;
        (read.head.process == self.core
            && crate::artifacts::field(fields, "end") == Some("Crashed(3221225477)")
            && (self.pids.contains(&pid))
            && crate::artifacts::parse_utc_us(read.head.time)
                .is_some_and(|at| at >= self.requested_us))
        .then_some(pid)
    }

    /// A problem for each reader the crash ended whose end Core did not
    /// log in `log`.
    fn missing_lines(&self, log: &str) -> Vec<String> {
        let logged: Vec<u32> = log.lines().filter_map(|line| self.ended(line)).collect();
        self.pids
            .iter()
            .filter(|pid| !logged.contains(pid))
            .map(|pid| {
                format!(
                    "{} wrote no \"a child ended at a defect\" with end=Crashed(3221225477) for the crashed reader pid {pid}: the crash took another path",
                    self.core
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use verbatim_agent::protocol::ProcessExit;

    use super::{
        Dumped, ReaderCrashed, clones_of, is_clones_exit, kept_minidumps, too_few_minidumps,
    };

    /// Readers 7 and 8 of `core-1` crashed at 10:00.
    fn crash() -> ReaderCrashed {
        ReaderCrashed {
            requested_us: crate::artifacts::parse_utc_us("2026-12-20T10:00:00.000000Z")
                .expect("parses"),
            core: "core-1".to_owned(),
            pids: vec![7, 8],
            core_pid: 6,
        }
    }

    /// Core's line of each crashed reader's end is taken out; another
    /// reader's, another Core's, another end's and an earlier one are
    /// kept, and a crashed reader with no line is a problem.
    #[test]
    fn only_the_crashed_readers_ends_are_taken_out_and_each_is_required() {
        let crash = crash();
        let line = |time: &str, core: &str, pid: u32, end: &str| {
            format!(
                "2026-12-20T{time}Z {core} defect processes [-] a child ended at a defect generation=PeerGeneration(RequestNumber(3)) pid={pid} end={end}"
            )
        };
        let seven = line("10:00:00.100000", "core-1", 7, "Crashed(3221225477)");
        let eight = line("10:00:00.100000", "core-1", 8, "Crashed(3221225477)");
        let kept = [
            line("10:00:00.100000", "core-1", 9, "Crashed(3221225477)"),
            line("10:00:00.100000", "core-2", 7, "Crashed(3221225477)"),
            line("10:00:00.100000", "core-1", 7, "Crashed(3221226505)"),
            line("09:59:59.999999", "core-1", 8, "Crashed(3221225477)"),
        ];
        assert!(crash.caused(&seven) && crash.caused(&eight));
        assert!(!kept.iter().any(|line| crash.caused(line)));
        assert_eq!(
            crash.missing_lines(&[seven.clone(), eight].join("\n")),
            Vec::<String>::new()
        );
        let mut log = kept.to_vec();
        log.push(seven);
        assert_eq!(
            crash.missing_lines(&log.join("\n")),
            [
                "core-1 wrote no \"a child ended at a defect\" with end=Crashed(3221225477) for the crashed reader pid 8: the crash took another path"
            ]
        );
    }

    /// Only the clone of a reader the step crashed is one: not another
    /// reader's, another Core's or an earlier one's, nor a snapshot that
    /// failed.
    #[test]
    fn only_a_crashed_readers_clone_is_excused() {
        let line = |time: &str, core: &str, pid: u32, clone: &str| {
            format!(
                "2026-12-20T{time}Z {core} info processes [-] a child is snapshotted pid={pid} record=Ok(CrashRecord {{ thread: ThreadId(9), reason: Panicked }}) taken=true clone={clone}"
            )
        };
        let log = [
            line("10:00:00.100000", "core-1", 7, "Some(70)"),
            line("10:00:00.100000", "core-1", 9, "Some(90)"),
            line("10:00:00.100000", "core-2", 7, "Some(71)"),
            line("09:59:59.999999", "core-1", 8, "Some(80)"),
            line("10:00:00.100000", "core-1", 8, "None"),
        ];
        assert_eq!(clones_of(&[crash()], &log.join("\n")), [70]);
    }

    /// An exit with a clone's pid is the clone's only with no code and not
    /// abnormal: another process given that pid is still reported.
    #[test]
    fn a_later_process_with_a_clones_pid_is_not_excused() {
        let excused = |pid: u32, exit_code: Option<i32>, abnormal: bool| {
            let image = "(exited before it could be opened)".to_owned();
            let exit = ProcessExit {
                pid,
                image,
                exit_code,
                abnormal,
            };
            is_clones_exit(&[70], &exit)
        };
        assert!(excused(70, None, false));
        assert!(!excused(70, Some(1), false));
        assert!(!excused(70, None, true));
        assert!(!excused(71, None, false));
    }

    /// Fewer minidumps of crashed readers than readers crashed, those of
    /// another reason, another Core or an earlier time not counted, is a
    /// problem; and the minidumps of the newest dumps alone are looked for.
    #[test]
    fn each_crashed_reader_needs_a_minidump_and_the_newest_are_kept() {
        let line = |time: &str, core: &str, said: &str| {
            format!("2026-12-20T{time}Z {core} info processes [-] {said}")
        };
        let minidump = |time: &str, core: &str, name: &str| {
            let said = format!("a minidump was written path=C:\\my dumps\\{name}.dmp");
            line(time, core, &said)
        };
        let mut log = vec![
            minidump("09:59:59.999999", "core-1", "trace-0-crashed"),
            minidump("10:00:01.000000", "core-1", "trace-1-crashed"),
            line(
                "10:00:01.000001",
                "core-1",
                "a dump was written path=C:\\my dumps\\trace-1-crashed",
            ),
            minidump("10:00:02.000000", "core-2", "trace-2-crashed"),
            minidump("10:00:03.000000", "core-1", "trace-3-ended-by-core"),
        ];
        let text = log.join("\n");
        let dumps = Dumped::of_log(&text);
        assert_eq!(dumps.len(), 5);
        assert_eq!(
            too_few_minidumps(&[crash()], &dumps),
            ["core-1 wrote 1 minidumps of the 2 readers of its that crashed"]
        );
        assert_eq!(
            kept_minidumps(&dumps),
            [
                "C:\\my dumps\\trace-2-crashed.dmp",
                "C:\\my dumps\\trace-3-ended-by-core.dmp"
            ]
        );
        log.push(minidump("10:00:04.000000", "core-1", "trace-4-crashed"));
        log.push(line(
            "10:00:04.000001",
            "core-1",
            "a dump was written path=C:\\my dumps\\trace-4-crashed",
        ));
        let text = log.join("\n");
        let dumps = Dumped::of_log(&text);
        assert_eq!(too_few_minidumps(&[crash()], &dumps), Vec::<String>::new());
        assert_eq!(
            kept_minidumps(&dumps),
            [
                "C:\\my dumps\\trace-3-ended-by-core.dmp",
                "C:\\my dumps\\trace-4-crashed.dmp"
            ]
        );
    }
}
