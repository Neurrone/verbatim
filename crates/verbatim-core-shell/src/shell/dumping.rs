//! Core's shell's dumps (`books/dev/src/explanation/design/dumps.md`, "Dumps"):
//! at `DumpRecorder`, recording or not, and at a child's end that shows a defect
//! or that Core made of one it wanted, the shell drains the keyboard hook's key
//! records, so that Core's ring holds every key decided so far, takes a shared
//! handle on each section it holds, and sends them to the one dump thread
//! ([`DumpWriter`], `books/dev/src/explanation/design/dumps.md`, "The dump
//! thread"), which copies and writes one dump at a time, so a dump holds up
//! later dumps and nothing else. In a recorded run a child's dump is its
//! minidump alone, beside the recording, and whatever a child's end shows, what
//! the recording lacks of its ring is saved on the same thread. `DumpRecorder`'s
//! responder travels with its dump. At Core's exit the thread is waited for
//! within Core's bound ([`Dumping::finish`]); a dump still being written then
//! ends with Core's process, and the next Core's first dump deletes its parts.
//!
//! The thread's panic is never met here: in Core a panic on any thread ends
//! Core (`books/dev/src/explanation/design/containment.md`, "What a panic
//! ends"), and a `DumpRecorder` client sees its connection close.

use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvError, Sender, channel};
use std::time::Instant;

use verbatim_control::plane::{Answer, Responder};
use verbatim_control::protocol::ReplyPayload;
use verbatim_core_shell_logic::ExitRead;
use verbatim_core_shell_logic::recording::Recording;
use verbatim_live::core_shell::door::dump::{
    Asked, Coming, CrashWatch, Destination, Dump, DumpWriter, Kind, Minidump, Named, Stacks,
    ToCopy, Traced, WriterEnd,
};
use verbatim_live::core_shell::door::launch::{Kept, Own};
use verbatim_live::core_shell::door::run::own_priority;
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::end::{ChildEnd, FAST_FAIL, ReaderEnd, UNWANTED_BY_CORE};
use verbatim_recording::extra::{CrashDump, DumpReason, DumpedProcess};
use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::utf16::Utf16;

use super::recording::{OwnCopying, Records};
use crate::harness::Fault;

/// Where Core's dumps go, as its line says, and whether it records from its
/// start.
#[derive(Debug)]
pub struct Dumps {
    pub(super) to: DumpsTo,
    pub(super) recording: Records,
}

/// Where Core's dumps go.
#[derive(Debug)]
pub(super) enum DumpsTo {
    /// To `dumps`, the dumps folder.
    To {
        dumps: PathBuf,
        /// Core's own trace, where it began.
        own: Option<Traced>,
    },
    /// A shell tested alone: no dump is written, and `DumpRecorder` is
    /// answered that nothing is traced.
    Untraced,
}

impl Dumps {
    /// A run's: into `dumps`, the dumps folder its guardian derived, and
    /// `recording`, the recording's folder in a recorded run, with `own`, what
    /// Core keeps of its own ring where it began.
    #[must_use]
    pub fn of(dumps: PathBuf, recording: Option<&Path>, own: Option<Own>) -> Self {
        let (own, copier) = own.map(|Own { traced, copier }| (traced, copier)).unzip();
        Self {
            to: DumpsTo::To { dumps, own },
            recording: Recording::launched(
                recording.and_then(Utf16::of_path),
                copier.flatten().map(OwnCopying::from_start),
            ),
        }
    }

    /// The folder Core records into from its start, if it records.
    #[must_use]
    pub const fn recording_folder(&self) -> Option<&Utf16> {
        self.recording.folder()
    }

    /// A shell's tested alone, which writes no dump.
    #[must_use]
    pub fn untraced() -> Self {
        Self {
            to: DumpsTo::Untraced,
            recording: Recording::Off,
        }
    }
}

/// What a child leaves at its exit for its dump, taken from its entry.
#[derive(Debug)]
pub(super) struct Ended {
    /// The process, as its dump names it.
    pub(super) process: DumpedProcess,
    /// Its trace's section.
    pub(super) ring: Option<ToCopy>,
    /// Its crash watch, none for an unlinked child.
    pub(super) watch: Option<CrashWatch>,
}

impl Ended {
    /// What `child`, whose process has ended, leaves, its watch taken out of
    /// it.
    pub(super) fn exited(child: &mut Kept) -> Self {
        Self::of(child, true)
    }

    /// What `child`, which was told to end and whose end nothing waits for,
    /// leaves: its process may still write.
    pub(super) fn unwaited(child: &mut Kept) -> Self {
        Self::of(child, false)
    }

    fn of(child: &mut Kept, ended: bool) -> Self {
        Self {
            process: child.dumped,
            ring: child.ring.clone().map(|traced| ToCopy { traced, ended }),
            watch: child.watch.take(),
        }
    }
}

/// Whether a test's start fault holds each dump asked for back from its
/// asker, once it is written, on the dump thread.
#[derive(Debug)]
enum Hold {
    /// None is held.
    None,
    /// Until Core exits, which drops what each one waits on
    /// ([`Fault::HoldDumpsToExit`]).
    ToExit(Vec<Sender<Infallible>>),
    /// For good ([`Fault::HoldDumps`]).
    ForGood,
}

/// One dump's hold, waited on by the dump thread.
enum Held {
    Not,
    ToExit(Receiver<Infallible>),
    ForGood,
}

impl Hold {
    /// The hold of a dump asked for now.
    fn one(&mut self) -> Held {
        match self {
            Self::None => Held::Not,
            Self::ToExit(exits) => {
                let (exit, exited) = channel();
                exits.push(exit);
                Held::ToExit(exited)
            }
            Self::ForGood => Held::ForGood,
        }
    }
}

impl Held {
    /// Holds the calling thread as long as it says.
    fn wait(self) {
        match self {
            Self::Not => {}
            Self::ToExit(exited) => {
                let Err(RecvError) = exited.recv();
                log::info!(
                    Category::Recording,
                    priority = own_priority(),
                    "a dump held for a test is answered as Core exits"
                );
            }
            Self::ForGood => loop {
                std::thread::park();
            },
        }
    }
}

/// The shell's dumps: where they go, and the thread that writes them.
#[derive(Debug)]
pub(super) struct Dumping {
    dumps: DumpsTo,
    writer: DumpWriter,
    hold: Hold,
}

impl Dumping {
    /// `dumps`, none written yet, whose writing `recorder` writes.
    pub(super) fn new(dumps: DumpsTo, recorder: &'static Recorder) -> Self {
        Self {
            dumps,
            writer: DumpWriter::new(recorder),
            hold: Hold::None,
        }
    }

    /// These dumps, each one asked for held as a test's start `fault` says.
    pub(super) fn holding(mut self, fault: Fault) -> Self {
        self.hold = match fault {
            Fault::HoldDumpsToExit => Hold::ToExit(Vec::new()),
            Fault::HoldDumps => Hold::ForGood,
            Fault::None | Fault::HangStart | Fault::CrashAtExit | Fault::FastFailAtExit => {
                Hold::None
            }
        };
        self
    }

    /// Core's exit has begun, and its bound with it: the dumps are hurried
    /// for all of it, and one a test held until now is let go.
    pub(super) fn exiting(&mut self) {
        self.writer.hurry();
        if let Hold::ToExit(exits) = &mut self.hold {
            exits.clear();
        }
    }

    /// Answers `DumpRecorder` with a dump of Core's section and `live`,
    /// every live child's, the hook's key records drained by `drain` first.
    pub(super) fn asked(&mut self, reply: Responder, live: Vec<Traced>, drain: impl FnOnce()) {
        let Some(dump) = self.dump("asked", None, copies(live)) else {
            reply.answer(Answer::Error(NOTHING_TRACED.to_owned()));
            return;
        };
        drain();
        let held = self.hold.one();
        self.writer.write(dump, move |written| {
            held.wait();
            reply.answer(match written.trace {
                Some(Ok(path)) => Answer::Reply(ReplyPayload::DumpRecorder {
                    path: path.display().to_string(),
                }),
                Some(Err(error)) => {
                    Answer::Error(format!("the dump could not be written: {error}"))
                }
                None => Answer::Error(NOTHING_TRACED.to_owned()),
            });
        });
    }

    /// Dumps what a child left at its exit, its code read as `read`, when the
    /// exit is dumped ([`reason`]): its minidump, where its snapshot was asked
    /// for, and in a traced run its section, Core's and `live`, every live
    /// child's, the hook's key records drained by `drain` first. While Core records into
    /// `recording`, the logs are the trace, so its dump is the minidump alone, and what the
    /// recording lacks of the child's ring is saved first, however it ended: not
    /// for one that may still write, whose log would pass for whole.
    pub(super) fn child_ended(
        &mut self,
        read: ExitRead,
        ended: Ended,
        recording: Option<PathBuf>,
        live: impl FnOnce() -> Vec<Traced>,
        drain: impl FnOnce(),
    ) {
        let Ended {
            process,
            ring,
            watch,
        } = ended;
        if let (Some(folder), Some(ring)) = (&recording, ring.as_ref().filter(|ring| ring.ended)) {
            let folder = folder.clone();
            self.save(ring.traced.clone(), move |traced| traced.save_rest(&folder));
        }
        let coming = watch.and_then(CrashWatch::close);
        let Some(reason) = reason(read, coming.as_ref().map(Coming::asked)) else {
            return;
        };
        let minidump = coming.map(|coming| Minidump {
            name: CrashDump::new(process, reason),
            stacks: Stacks::Coming(coming),
        });
        let dump = if let Some(folder) = recording {
            let beside = Destination::Recording(folder);
            Dump::of(&beside, named(reason.word()), minidump, Vec::new())
        } else {
            let sections = ring.into_iter().chain(copies(live()));
            let dump = self.dump(reason.word(), minidump, sections);
            if dump.is_some() {
                drain();
            }
            dump
        };
        let Some(dump) = dump else {
            return;
        };
        // The writer's log line is all there is to tell.
        self.writer.write(dump, |_written| {});
    }

    /// The dump of `minidump`, Core's section and `sections`, for `reason`:
    /// none when there is nothing to write. The hook's key records are drained before it is sent, so
    /// that Core's ring holds every key decided so far.
    fn dump(
        &self,
        reason: &'static str,
        minidump: Option<Minidump>,
        sections: impl Iterator<Item = ToCopy>,
    ) -> Option<Dump> {
        let DumpsTo::To { dumps, own } = &self.dumps else {
            return None;
        };
        let sections = copies(own.clone()).chain(sections).collect();
        let dump = Dump::of(
            &Destination::Dumps(dumps.clone()),
            named(reason),
            minidump,
            sections,
        );
        if dump.is_none() {
            // A section that could not be made was warned of at its making.
            log::debug!(Category::Recording, reason, "no section is traced; no dump");
        }
        dump
    }

    /// Core's own trace, where it began.
    pub(super) const fn own(&self) -> Option<&Traced> {
        match &self.dumps {
            DumpsTo::To { own, .. } => own.as_ref(),
            DumpsTo::Untraced => None,
        }
    }

    /// Has the dump thread save a rest of `traced` with `save`.
    pub(super) fn save(
        &mut self,
        traced: Traced,
        save: impl FnOnce(&Traced) -> std::io::Result<()> + Send + 'static,
    ) {
        (self.writer).save_rest(traced.log(), move || save(&traced));
    }

    /// At Core's exit: waits until `deadline` for the dumps sent, so that
    /// each is whole and any `DumpRecorder` is answered before the control
    /// plane's last writes. What is still being written at the deadline is
    /// logged and left, and ends with Core's process. It takes the dumps, so
    /// that none is sent after it, and gives what Core's end takes.
    pub(super) fn finish(self, deadline: Instant) -> DumpsFinished {
        match self.writer.finish(deadline) {
            WriterEnd::Done => {}
            WriterEnd::StillWriting => log::warning!(
                Category::Recording,
                "a dump was still being written at Core's exit bound; it ends with Core"
            ),
        }
        DumpsFinished(())
    }
}

/// That the dumps sent were waited for: only [`Dumping::finish`] makes one,
/// and Core's end at a quit takes it.
#[derive(Debug)]
#[must_use]
pub(super) struct DumpsFinished(());

/// What names a dump of Core's made for `reason`.
fn named(reason: &'static str) -> Named {
    Named {
        kind: Kind::Trace,
        pid: std::process::id(),
        reason,
    }
}

/// `sections` of running processes, to copy.
fn copies(sections: impl IntoIterator<Item = Traced>) -> impl Iterator<Item = ToCopy> {
    sections.into_iter().map(|traced| ToCopy {
        traced,
        ended: false,
    })
}

/// What `DumpRecorder` is answered when no section is traced.
pub const NOTHING_TRACED: &str = "no process is traced, so there is nothing to dump";

/// The reason a dump at a child's exit names, its code read as `read`, when
/// the exit is dumped (`books/dev/src/explanation/design/dumps.md`, "Which ends
/// are dumped"): its end shows a defect, or Core made it and wanted the child,
/// or its snapshot was asked for. One Core ended is named by its crash where its
/// record holds one, since the crash came first and Core only ended what was
/// left of it (Claude, 2026-12-21).
fn reason(read: ExitRead, asked: Option<Asked>) -> Option<DumpReason> {
    let end = read.end();
    let wanted = read != ExitRead::Code(UNWANTED_BY_CORE);
    let of_end = end.is_defect() || (end == ChildEnd::EndedByCore && wanted);
    if !of_end && asked.is_none() {
        return None;
    }
    Some(match end {
        ChildEnd::EndedByCore => match asked {
            Some(Asked::Crashed) => DumpReason::CrashedThenEnded,
            Some(Asked::Unrecorded) | None => DumpReason::EndedByCore,
        },
        ChildEnd::Crashed(FAST_FAIL) => DumpReason::FastFail,
        ChildEnd::Crashed(_) => DumpReason::Crashed,
        ChildEnd::Unknown(_) => DumpReason::UnknownEnd,
        ChildEnd::Unread => DumpReason::Unread,
        ChildEnd::Deliberate(ReaderEnd::Panicked) => DumpReason::Panicked,
        ChildEnd::Deliberate(ReaderEnd::Defect | ReaderEnd::Malformed) => DumpReason::Deliberate,
        ChildEnd::Deliberate(
            ReaderEnd::PipeClosed
            | ReaderEnd::PipeBroke
            | ReaderEnd::StartFailed
            | ReaderEnd::ProgramGone,
        ) => match asked {
            Some(Asked::Crashed) => DumpReason::CrashedThenEnded,
            Some(Asked::Unrecorded) | None => DumpReason::HungThenEnded,
        },
    })
}

#[cfg(test)]
#[path = "dumping_tests.rs"]
pub(super) mod tests;
