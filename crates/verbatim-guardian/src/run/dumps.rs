//! Core's dumps: what the guardian saves at a Core's end that warrants one,
//! and where. Its minidump and a dump of its trace's section are one dump,
//! `core-<UTC time>-<pid>-<n>-<reason>` in the dumps folder; in a recorded
//! run the minidump alone goes into the recording's folder
//! ([`verbatim_process::recording::dump`]). The guardian's one dump thread
//! writes each ([`DumpWriter`](verbatim_process::crash::DumpWriter)).

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_process::crash::{CrashRecord, Minidump, Snapshot, WriterEnd};
use verbatim_process::recording::dump::{Destination, Dump, Kind, Named, ToCopy};
use verbatim_process::recording::trace::Traced;
use verbatim_protocol::peer::end::{CoreEnd, CoreExit};
use verbatim_recording::extra::{CrashDump, DumpReason, DumpedProcess};

use super::Guardian;

/// How long the guardian's exit waits for the dumps still being written,
/// each of which takes milliseconds
/// (`docs/design/crash-dumps.md`, "Measurements"): a write that never
/// returned would hold the guardian, and so the recording, which is sealed
/// once the guardian has ended.
const DUMPS_LIMIT: Duration = Duration::from_secs(30);

/// How `exit` says Core ended, as a dump's name gives it: a fast fail's
/// code apart from any other crash, so no crash reads as a normal end.
pub(super) const fn exit_reason(exit: CoreExit) -> &'static str {
    match exit {
        CoreExit::Ended(end) => match end {
            CoreEnd::Stopped => "stopped",
            CoreEnd::Defect => "defect",
            CoreEnd::Panicked => "panicked",
            CoreEnd::StartFailed => "start-failed",
            CoreEnd::NoSpeech => "no-speech",
        },
        CoreExit::EndedByGuardian => "ended-by-guardian",
        CoreExit::Crashed(FAST_FAIL) => "fast-fail",
        CoreExit::Crashed(_) => "crashed",
        CoreExit::Unknown(_) => "unknown-end",
        CoreExit::Unread => "unread",
    }
}

/// The exit code of a fast fail, `STATUS_STACK_BUFFER_OVERRUN`, which
/// `__fastfail` ends a process with.
const FAST_FAIL: u32 = 0xC000_0409;

impl Guardian<'_> {
    /// The dump of the Core `pid`, which ended for `ended`, of its minidump
    /// and its trace's section: into the run's recording's folder if it
    /// records, else into the dumps folder; none when there is nothing to
    /// write.
    pub(super) fn dump_of(
        &self,
        (minidump, trace): (Option<Minidump>, Option<Traced>),
        pid: NonZeroU32,
        ended: &'static str,
    ) -> Option<Dump> {
        let to = match self.options.recording.folder() {
            Some(folder) => Destination::Recording(folder.to_owned()),
            None => Destination::Dumps(self.options.dumps.clone()),
        };
        let named = Named {
            kind: Kind::Core,
            pid: pid.get(),
            reason: ended,
        };
        let sections = trace.into_iter().map(|traced| ToCopy {
            traced,
            ended: true,
        });
        Dump::of(&to, named, minidump, sections.collect())
    }

    /// Sends a dump to the dump thread.
    pub(super) fn write_dump(&mut self, dump: Dump) {
        // The writer's log lines are all there is to tell.
        self.dumps.write(dump, |_written| {});
    }

    /// At the guardian's exit: waits for the dumps sent, at most
    /// [`DUMPS_LIMIT`]. One still being written then ends with the process.
    /// It takes the guardian, so that none is sent after it.
    pub(super) fn finish_dumps(self) {
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "a clock reading plus thirty seconds stays in the clock's range"
        )]
        let until = Instant::now() + DUMPS_LIMIT;
        match self.dumps.finish(until) {
            WriterEnd::Done => {}
            WriterEnd::StillWriting => log::defect!(
                Category::Processes,
                limit = ?DUMPS_LIMIT,
                "a dump was still being written at the limit; it is left unfinished"
            ),
        }
    }
}

/// The minidump to write of the Core `pid` of `generation`, dumped for
/// `reason`, from what its snapshot came to, or none at a failure, logged.
pub(super) fn minidump(
    snapshot: Result<Snapshot, u32>,
    record: Option<CrashRecord>,
    (pid, generation): (NonZeroU32, NonZeroU32),
    reason: DumpReason,
) -> Option<Minidump> {
    match snapshot {
        Ok(snapshot) => Some(Minidump {
            name: CrashDump::new(DumpedProcess::core(pid, generation), reason),
            snapshot,
            record,
        }),
        Err(code) => {
            log::defect!(
                Category::Processes,
                code,
                "Core could not be snapshotted; no dump"
            );
            None
        }
    }
}
