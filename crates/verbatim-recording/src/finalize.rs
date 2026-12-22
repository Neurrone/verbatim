//! Finalizing a recording's logs once their processes ended: the last lines of
//! each, a `cut` where it is short and an `end` with its process's exit code
//! ([`finalize`]). They are added to the loaded log alone, and no file is
//! changed, so a finalizing that ended half way runs again.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};

use crate::ids::{LogId, ObjectId};
use crate::line::{
    Cut, End, Exit, ExitLine, Got, Kind, Line, Origin, Returned, StopWhy, Stopped, Typed,
};
use crate::load::{Ending, Log, Numbered};
use verbatim_windows_calls::api::{Call, ProcessCall};

/// A log of a recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Recorded {
    /// Its lines, from its process's start.
    pub log: Log,
    /// Why it ends before its process did, in words; none for a whole one.
    pub short: Option<String>,
}

/// Whether `log` ends with the `stopped` line of a quit.
pub(crate) fn quit(log: &Log) -> bool {
    let quit = |line: &Numbered| {
        matches!(
            line.line.kind,
            Kind::Stopped(Stopped { why: StopWhy::Quit })
        )
    };
    // Finalizing's own lines come after it.
    log.lines.iter().rev().take(3).any(quit)
}

/// Adds the last lines of `recorded`, whose process ended with `exit`, at `now`
/// on the run's clock.
#[must_use]
pub fn finalize(recorded: Recorded, exit: Exit, now: u64) -> Log {
    let Recorded { mut log, short } = recorded;
    let cut = short.map(|why| Kind::Cut(Cut { why }));
    for kind in cut.into_iter().chain([Kind::End(End { exit })]) {
        let last = log.lines.last().map_or(NonZeroU64::MIN, |line| line.n);
        log.lines.push(Numbered {
            n: last.saturating_add(1),
            line: Line {
                p: log.id,
                th: Origin::Finalizer,
                t: now,
                kind,
            },
        });
    }
    log.ending = Ending::Finalized { exit };
    log
}

/// The exit codes `logs` hold, by process id and creation time, so that a
/// reused id is never taken for another process: the guardian's `exit`
/// lines for Core and the processes left at a generation's end, and Core's
/// own reads of its readers' exits, each the `open` of a process by its id
/// followed by the `created` and `exit_code` calls on the process it
/// opened. A code or creation
/// time whose read failed is no code: that process's end stays unknown.
#[must_use]
pub fn exit_codes<'a>(logs: impl Iterator<Item = &'a Log>) -> BTreeMap<(NonZeroU32, u64), u32> {
    let mut codes = BTreeMap::new();
    for log in logs {
        match log.id {
            LogId::Guardian => guardian_exits(log, &mut codes),
            LogId::Core { .. } => core_exits(log, &mut codes),
            LogId::Reader { .. } => {}
        }
    }
    codes
}

/// The guardian's `exit` lines whose id, creation time and code were read.
fn guardian_exits(log: &Log, codes: &mut BTreeMap<(NonZeroU32, u64), u32>) {
    for numbered in &log.lines {
        if let Kind::Exit(ExitLine {
            pid,
            created: Got::Read(created),
            code: Got::Read(code),
        }) = numbered.line.kind
        {
            codes.insert((pid, created), code);
        }
    }
}

/// Core's process calls, followed by the process each `open` answered:
/// its id from the `open`, its creation time and its exit code from the
/// calls made on it, each answer found by its call's line number.
fn core_exits(log: &Log, codes: &mut BTreeMap<(NonZeroU32, u64), u32>) {
    let mut calls: BTreeMap<NonZeroU64, &ProcessCall> = BTreeMap::new();
    // Each opened process: its id, and its creation time once read.
    let mut opened: BTreeMap<ObjectId, (NonZeroU32, Option<u64>)> = BTreeMap::new();
    for numbered in &log.lines {
        match &numbered.line.kind {
            Kind::Typed(Typed(Call::Process(call))) => {
                calls.insert(numbered.n, call);
            }
            Kind::Returned(Returned { call, answer }) => {
                let Some(call) = calls.remove(call) else {
                    continue;
                };
                let text = answer.text();
                match call {
                    ProcessCall::Open { pid } => {
                        if let Ok(Ok(process)) = serde_json::from_str::<Result<ObjectId, i32>>(text)
                        {
                            opened.insert(process, (NonZeroU32::from(*pid), None));
                        }
                    }
                    ProcessCall::Created { process } => {
                        if let (Some((_, created)), Ok(Ok(at))) = (
                            opened.get_mut(process),
                            serde_json::from_str::<Result<u64, i32>>(text),
                        ) {
                            *created = Some(at);
                        }
                    }
                    ProcessCall::ExitCode { process } => {
                        if let (Some(&(pid, Some(created))), Ok(Ok(code))) = (
                            opened.get(process),
                            serde_json::from_str::<Result<u32, i32>>(text),
                        ) {
                            codes.insert((pid, created), code);
                        }
                    }
                    ProcessCall::Image { .. }
                    | ProcessCall::HasExited { .. }
                    | ProcessCall::Integrity { .. } => {}
                }
            }
            Kind::Typed(_)
            | Kind::Process(_)
            | Kind::Thread(_)
            | Kind::Call(_)
            | Kind::Answer(_)
            | Kind::Send(_)
            | Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Clock(_)
            | Kind::Panic(_)
            | Kind::Gap(_)
            | Kind::Stopped(_)
            | Kind::Cut(_)
            | Kind::End(_)
            | Kind::Key(_)
            | Kind::Speech(_)
            | Kind::Synth(_)
            | Kind::Device(_)
            | Kind::Pass(_)
            | Kind::Generation(_)
            | Kind::Exit(_)
            | Kind::Copy(_)
            | Kind::Release(_)
            | Kind::Delivered(_)
            | Kind::Refused(_)
            | Kind::Unwritten(_)
            | Kind::Halt(_)
            | Kind::Due(_)
            | Kind::Ended(_)
            | Kind::Over(_)
            | Kind::Checkpoint(_) => {}
        }
    }
}
