//! A scenario file's `fault crash-listener` and `fault crash-outposts`
//! steps: every running reader of the kind, a child of Core's, crashed
//! from outside by an access violation on a new thread of its
//! ([`AgentClient::crash_process`](crate::agent_client::AgentClient::crash_process)),
//! which its own unhandled-exception filter ends with the exception's
//! code; each waited for to exit with that code, and as many readers of
//! the kind that are none of them waited for in Verbatim's job, the
//! replacements Core starts (`docs/design/containment.md`, section 1.6).
//! Core's line of each crashed reader's end, bound to its pid, is required
//! in the log.
//!
//! Every wait ends on evidence within a bound: each crashed reader's exit
//! within [`CRASH_EXIT_BOUND`], and the replacements' joining Verbatim's
//! job within one ready bound.

use std::io;
use std::time::{Duration, Instant};

use verbatim_agent::protocol::{KillOutcome, ProcessState};
use verbatim_log::Line;
use verbatim_scenario::scenario::ReaderCrash;

use super::ScenarioRun;
use super::images::{REWRITE_LISTENER, REWRITE_OUTPOST};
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
}

/// The executable of the readers `crash` crashes.
const fn image(crash: ReaderCrash) -> &'static str {
    match crash {
        ReaderCrash::Listener => REWRITE_LISTENER,
        ReaderCrash::Outposts => REWRITE_OUTPOST,
    }
}

impl ScenarioRun {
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
}

impl ReaderCrashed {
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
    use super::ReaderCrashed;

    /// Readers 7 and 8 of `core-1` crashed at 10:00.
    fn crash() -> ReaderCrashed {
        ReaderCrashed {
            requested_us: crate::artifacts::parse_utc_us("2026-12-20T10:00:00.000000Z")
                .expect("parses"),
            core: "core-1".to_owned(),
            pids: vec![7, 8],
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
}
