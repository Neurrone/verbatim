//! Core's dumps: what the guardian saves at a Core's end that warrants one,
//! and where. Its minidump and a dump of its trace's section are one dump,
//! `core-<UTC time>-<pid>-<n>-<reason>` in the dumps folder; in a recorded
//! run the minidump alone goes into the recording's folder
//! ([`verbatim_guardian_live::dump`]), and after every end of a Core the
//! rest of its ring. The guardian's one dump thread
//! writes each ([`DumpWriter`](verbatim_guardian_live::dump::DumpWriter)).

use std::convert::Infallible;
use std::num::NonZeroU32;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use verbatim_guardian_live::dump::{
    CrashRecord, Destination, Dump, Kind, Minidump, Named, Snapshot, Stacks, ToCopy, Traced,
    WriterEnd,
};
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::end::{CoreEnd, CoreExit, FAST_FAIL};
use verbatim_recording::extra::{CrashDump, DumpReason, DumpedProcess};
use verbatim_recording::ids::LogId;

use super::Guardian;

/// How long the guardian's exit waits for the dumps still being written,
/// each of which takes milliseconds
/// (`books/dev/src/reference/performance/core.md`, "Dumps"): a write that never
/// returned would hold the guardian, and so the recording, which is sealed once
/// the guardian has ended.
const DUMPS_LIMIT: Duration = Duration::from_secs(30);

/// How long it waits where only rests are still to be written, and for its own log's.
const RESTS_LIMIT: Duration = Duration::from_secs(1);

/// What to write of a dead Core once the next has started.
#[derive(Debug)]
pub(super) struct Saves {
    dump: Option<Dump>,
    /// Its ring, in a recorded run, whose rest is saved.
    rest: Option<Traced>,
}

impl Saves {
    /// The log of a Core that a recording ran with to its end.
    pub(super) fn recorded(&self) -> Option<LogId> {
        self.rest.as_ref().map(Traced::log)
    }
}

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

impl Guardian<'_> {
    /// What is saved of the Core `pid`, which ended for `ended`: a dump of its
    /// minidump, and of its `ring` where its end is `traced`, into the run's
    /// recording's folder if it records, else into the dumps folder; and in a
    /// recorded run its ring's rest, however it ended.
    pub(super) fn saves_of(
        &self,
        (minidump, ring): (Option<Minidump>, Option<Traced>),
        traced: bool,
        pid: NonZeroU32,
        ended: &'static str,
    ) -> Saves {
        let to = match self.options.recording.folder() {
            Some(folder) => Destination::Recording(folder.to_owned()),
            None => Destination::Dumps(self.options.dumps.clone()),
        };
        let named = Named {
            kind: Kind::Core,
            pid: pid.get(),
            reason: ended,
        };
        let sections = ring.clone().filter(|_| traced).map(|traced| ToCopy {
            traced,
            ended: true,
        });
        Saves {
            dump: Dump::of(&to, named, minidump, sections.into_iter().collect()),
            rest: ring.filter(|_| self.options.recording.folder().is_some()),
        }
    }

    /// Sends what is saved of a dead Core to the dump thread; no rest where its
    /// stop has ended the recording, whose log ends at the stop's.
    pub(super) fn write_saves(&mut self, Saves { dump, rest }: Saves) {
        if let Some(dump) = dump {
            let (written, writing) = channel::<Infallible>();
            self.dumping = Some(writing);
            // The writer's log lines are all there is to tell.
            self.dumps.write(dump, move |_written| drop(written));
        }
        if let (Some(ring), Some(folder)) = (rest, self.options.recording.folder()) {
            let folder = folder.to_owned();
            (self.dumps).save_rest(ring.log(), move || ring.save_core(&folder));
        }
    }

    /// As the guardian leaves, waits for the dumps and rests sent ([`limit`]). One still
    /// being written then has what is left of the exit.
    pub(super) fn await_dumps(&self) {
        let limit = limit(self.dumping.as_ref());
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "a clock reading plus at most thirty seconds stays in the clock's range"
        )]
        let until = Instant::now() + limit;
        match self.dumps.written(until) {
            WriterEnd::Done => {}
            WriterEnd::StillWriting => log::defect!(
                Category::Processes,
                ?limit,
                "a dump or a log's rest was still being written at the limit"
            ),
        }
    }

    /// The guardian's last step, after [`Self::await_dumps`]: ends its own log and saves
    /// its rest, for which it waits [`RESTS_LIMIT`]. What is still being written then
    /// ends with the process.
    /// It takes the guardian, so that none is sent after it.
    pub(super) fn finish_own_log(mut self) {
        // The process's end asks again, and its log has stopped by then.
        let _quit = verbatim_recording::recorder::quit();
        if let Some(save) = self.options.recording.own_rest() {
            self.dumps.save_rest(LogId::Guardian, save);
        }
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "a clock reading plus a second stays in the clock's range"
        )]
        let until = Instant::now() + RESTS_LIMIT;
        match self.dumps.finish(until) {
            WriterEnd::Done => {}
            WriterEnd::StillWriting => log::defect!(
                Category::Processes,
                limit = ?RESTS_LIMIT,
                "a dump or a log's rest was still being written at the limit; it is left unfinished"
            ),
        }
    }
}

/// How long the guardian's exit waits for what it sent to the dump thread:
/// [`DUMPS_LIMIT`] while `dumping`, dropped once the last dump sent is written,
/// is held.
fn limit(dumping: Option<&Receiver<Infallible>>) -> Duration {
    match dumping.map(Receiver::try_recv) {
        Some(Err(TryRecvError::Empty)) => DUMPS_LIMIT,
        None | Some(Err(TryRecvError::Disconnected)) => RESTS_LIMIT,
        Some(Ok(never)) => match never {},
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
            stacks: Stacks::Taken { snapshot, record },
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

#[cfg(test)]
mod tests {
    use super::{DUMPS_LIMIT, RESTS_LIMIT, channel, limit};

    /// The guardian's exit waits long only for a dump not yet written: one
    /// written early in the run leaves it the rests' limit.
    #[test]
    fn a_dump_written_leaves_the_exit_the_rests_limit() {
        assert_eq!(limit(None), RESTS_LIMIT);
        let (written, writing) = channel();
        assert_eq!(limit(Some(&writing)), DUMPS_LIMIT);
        drop(written);
        assert_eq!(limit(Some(&writing)), RESTS_LIMIT);
    }
}
