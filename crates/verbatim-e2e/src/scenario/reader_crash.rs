//! A scenario file's `fault crash-listener` and `fault crash-outposts`
//! steps: every running reader of the kind, a child of Core's, crashed
//! from outside by an access violation on a new thread of its
//! ([`AgentClient::crash_process`](crate::agent_client::AgentClient::crash_process)),
//! which its own unhandled-exception filter ends with the exception's
//! code; each waited for to exit with that code, and a reader of the kind
//! that is none of them waited for in Verbatim's job, the replacement Core
//! starts (`docs/design/containment.md`, section 1.6).
//!
//! Every wait ends on evidence within a bound: each crashed reader's exit
//! within [`CRASH_EXIT_BOUND`], and the replacement's joining Verbatim's
//! job within the ready bound.

use std::io;
use std::time::Duration;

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
    /// exit with `STATUS_ACCESS_VIOLATION`, then for a reader of the kind
    /// that is none of them to join Verbatim's job. The crashed readers'
    /// exits are expected from then on, and Core's lines of their ends
    /// ([`ReaderCrashed::caused`]).
    ///
    /// # Errors
    ///
    /// Returns an error if Verbatim has no Core or no such reader, a
    /// reader cannot be crashed, does not exit within its bound or exits
    /// with another code, or no replacement joins within the ready bound.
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
        self.agent
            .wait_for_job_process(pid, image, &crashed, ready_timeout(folder.as_ref()))?;
        self.reader_crashes.push(ReaderCrashed {
            requested_us,
            core: format!("core-{}", self.restarts.len() + 1),
        });
        Ok(())
    }
}

impl ReaderCrashed {
    /// Whether the crash caused `line`: the defect Core writes of a
    /// child's end read as the crash's, after the crash was raised.
    pub(super) fn caused(&self, line: &str) -> bool {
        Line::parse(line).is_some_and(|read| {
            read.head.process == self.core
                && read.said.starts_with("a child ended at a defect ")
                && read.said.ends_with(" end=Crashed(3221225477)")
                && crate::artifacts::parse_utc_us(read.head.time)
                    .is_some_and(|at| at >= self.requested_us)
        })
    }
}
