//! The exit codes a recording holds, read from the guardian's `exit` lines
//! and Core's recorded process calls (`docs/design/recording.md`, section
//! 7.3), here since Core's are typed calls, which only this crate reads.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};

use verbatim_recording::ids::{LogId, ObjectId};
use verbatim_recording::line::{ExitLine, Got, Kind, Release, Returned};
use verbatim_recording::load::Log;

#[cfg(doc)]
use super::Lines;
use super::{Call, ProcessCall};

/// The exit codes `logs` hold, by process id and creation time, so that a
/// reused id is never taken for another process: the guardian's `exit`
/// lines for Core and the processes left at a generation's end, and Core's
/// own reads of its readers' exits, each the `open` of a process by its id
/// followed by the `created` and `exit_code` calls on the process it
/// opened (`docs/design/recording.md`, section 7.3). A code or creation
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
    let mut calls: BTreeMap<NonZeroU64, ProcessCall> = BTreeMap::new();
    // Each opened process: its id, and its creation time once read.
    let mut opened: BTreeMap<ObjectId, (NonZeroU32, Option<u64>)> = BTreeMap::new();
    for numbered in &log.lines {
        match &numbered.line.kind {
            Kind::Typed(typed) => {
                // The loader read every typed line as a call ([`Lines`]).
                if let Ok(Call::Process(call)) = Call::of_line(typed) {
                    calls.insert(numbered.n, call);
                }
            }
            Kind::Returned(Returned { call, answer }) => {
                let Some(call) = calls.remove(call) else {
                    continue;
                };
                let text = answer.text();
                match &call {
                    ProcessCall::Open { pid } => {
                        if let (Some(pid), Ok(Ok(process))) = (
                            NonZeroU32::new(*pid),
                            serde_json::from_str::<Result<ObjectId, i32>>(text),
                        ) {
                            opened.insert(process, (pid, None));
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
                    | ProcessCall::Wait { .. }
                    | ProcessCall::Integrity { .. } => {}
                }
            }
            Kind::Release(Release { object }) => {
                opened.remove(object);
            }
            Kind::Process(_)
            | Kind::Thread(_)
            | Kind::Call(_)
            | Kind::Answer(_)
            | Kind::Send(_)
            | Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Clock(_)
            | Kind::Due(_)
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
            | Kind::Delivered(_)
            | Kind::Refused(_) => {}
        }
    }
}
