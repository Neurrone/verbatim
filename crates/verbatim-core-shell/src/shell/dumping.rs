//! Core's shell's dumps (`docs/design/trace.md`, "4. Dumps"): at
//! `DumpRecorder`, and at a child's end that shows a defect or that Core
//! made of one it wanted, the shell drains the keyboard hook's ring, so that Core's ring
//! holds every key decided so far, takes a shared handle on each section
//! it holds, and sends them to the one dump thread
//! ([`DumpWriter`], `docs/design/crash-dumps.md`, "2. Threads"), which
//! copies and writes one dump at a time, so a dump holds up later dumps and
//! nothing else. `DumpRecorder`'s responder travels with its dump. At Core's
//! exit the thread is waited for within Core's bound ([`Dumping::finish`]);
//! a dump still being written then ends with Core's process, and the next
//! Core's first dump deletes its parts.
//!
//! The thread's panic is never met here: in Core a panic on any thread ends
//! Core (`docs/design/containment.md`, "Decided"), and a `DumpRecorder`
//! client sees its connection close.

use std::path::PathBuf;
use std::time::Instant;

use verbatim_control::plane::{Answer, Responder};
use verbatim_control::protocol::ReplyPayload;
use verbatim_core_shell_logic::ExitRead;
use verbatim_live::core_shell::door::dump::{
    Destination, Dump, DumpWriter, Kind, Named, ToCopy, Traced, WriterEnd,
};
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd, UNWANTED_BY_CORE};

/// Where Core's dumps go, as its line and its recording say.
#[derive(Debug)]
pub struct Dumps(DumpsTo);

/// Where Core's dumps go.
#[derive(Debug)]
enum DumpsTo {
    /// To `destination`, with `own`, Core's own section, when its ring began
    /// there. A recorded run has none, and answers `DumpRecorder` with the
    /// recording's folder.
    To {
        destination: Destination,
        own: Option<Traced>,
    },
    /// A shell tested alone: no dump is written, and `DumpRecorder` is
    /// answered that nothing is traced.
    Untraced,
}

impl Dumps {
    /// A traced run's: into `folder`, the dumps folder its guardian derived,
    /// with `own`, Core's own section when its ring began there.
    #[must_use]
    pub const fn traced(folder: PathBuf, own: Option<Traced>) -> Self {
        Self(DumpsTo::To {
            destination: Destination::Dumps(folder),
            own,
        })
    }

    /// A recorded run's: `DumpRecorder` names the recording's `folder`.
    #[must_use]
    pub const fn recorded(folder: PathBuf) -> Self {
        Self(DumpsTo::To {
            destination: Destination::Recording(folder),
            own: None,
        })
    }

    /// A shell's tested alone, which writes no dump.
    #[must_use]
    pub const fn untraced() -> Self {
        Self(DumpsTo::Untraced)
    }
}

/// The shell's dumps: where they go, and the thread that writes them.
#[derive(Debug)]
pub(super) struct Dumping {
    dumps: DumpsTo,
    writer: DumpWriter,
}

impl Dumping {
    /// `dumps`, none written yet.
    pub(super) fn new(dumps: Dumps) -> Self {
        Self {
            dumps: dumps.0,
            writer: DumpWriter::default(),
        }
    }

    /// Answers `DumpRecorder` with a dump of Core's section and `live`,
    /// every live child's, the hook's ring drained by `drain` first; or
    /// at once with the recording's folder.
    pub(super) fn asked(&mut self, reply: Responder, live: Vec<Traced>, drain: impl FnOnce()) {
        if let DumpsTo::To {
            destination: Destination::Recording(folder),
            ..
        } = &self.dumps
        {
            reply.answer(Answer::Reply(ReplyPayload::DumpRecorder {
                path: folder.display().to_string(),
            }));
            return;
        }
        let Some(dump) = self.dump("asked", copies(live, false)) else {
            reply.answer(Answer::Error(NOTHING_TRACED.to_owned()));
            return;
        };
        drain();
        self.writer.write(dump, move |written| {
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

    /// Whether a child's exit, its code read as `read`, is dumped: one that
    /// shows a defect or that Core made of a child it wanted, in a traced
    /// run.
    pub(super) fn dumps_at(&self, read: ExitRead) -> bool {
        let traced = matches!(
            self.dumps,
            DumpsTo::To {
                destination: Destination::Dumps(_),
                ..
            }
        );
        traced && reason(read).is_some()
    }

    /// Dumps at a child's exit, its code read as `read`, when [`Self::dumps_at`] says so:
    /// `ended`, the ended child's section, Core's and `live`, every live
    /// child's, the hook's ring drained by `drain` first.
    pub(super) fn child_ended(
        &mut self,
        read: ExitRead,
        (ended, live): (Option<Traced>, Vec<Traced>),
        drain: impl FnOnce(),
    ) {
        let Some(reason) = reason(read) else {
            return;
        };
        let sections = copies(ended, true).chain(copies(live, false));
        let Some(dump) = self.dump(reason, sections) else {
            return;
        };
        drain();
        // The writer's log line is all there is to tell.
        self.writer.write(dump, |_written| {});
    }

    /// The dump of Core's section and `sections`, for `reason`: none when
    /// nothing is traced. The hook's ring is drained before it is sent, so
    /// that Core's ring holds every key decided so far.
    fn dump(&self, reason: &'static str, sections: impl Iterator<Item = ToCopy>) -> Option<Dump> {
        let DumpsTo::To { destination, own } = &self.dumps else {
            return None;
        };
        let named = Named {
            kind: Kind::Trace,
            pid: std::process::id(),
            reason,
        };
        let sections = copies(own.clone(), false).chain(sections).collect();
        let dump = Dump::of(destination, named, None, sections);
        if dump.is_none() {
            // A section that could not be made was warned of at its making.
            log::debug!(Category::Recording, reason, "no section is traced; no dump");
        }
        dump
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

/// `sections` to copy, their processes `ended` or running.
fn copies(sections: impl IntoIterator<Item = Traced>, ended: bool) -> impl Iterator<Item = ToCopy> {
    sections
        .into_iter()
        .map(move |traced| ToCopy { traced, ended })
}

/// What `DumpRecorder` is answered when no section is traced.
pub const NOTHING_TRACED: &str = "no process is traced, so there is nothing to dump";

/// The reason a dump at a child's exit names, its code read as `read`, when
/// the exit is dumped: its end shows a defect, or Core made it and wanted the
/// child.
fn reason(read: ExitRead) -> Option<&'static str> {
    if read == ExitRead::Code(UNWANTED_BY_CORE) {
        return None;
    }
    let end = read.end();
    (end.is_defect() || end == ChildEnd::EndedByCore).then_some(match end {
        ChildEnd::EndedByCore => "ended-by-core",
        ChildEnd::Crashed(_) => "crashed",
        ChildEnd::Unknown(_) => "unknown-end",
        ChildEnd::Unread => "unread",
        ChildEnd::Deliberate(ReaderEnd::Panicked) => "panicked",
        ChildEnd::Deliberate(_) => "deliberate",
    })
}

#[cfg(test)]
#[path = "dumping_tests.rs"]
pub(super) mod tests;
