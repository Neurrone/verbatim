//! Core's shell's dumps (`docs/design/trace.md`, "4. Dumps"): at
//! `DumpRecorder`, and at a child's end that shows a defect or that Core
//! made of one it wanted, the shell drains the keyboard hook's ring, so that Core's ring
//! holds every key decided so far, takes a shared handle on each section
//! it holds, and starts a short-lived `MayBlock` thread that copies them
//! and writes the dump. Each dump is named with the shell's own count of
//! its dumps, so two started at once never share a name. A dump thread is
//! held until it has ended: joined at the next dump's start, or waited for
//! at Core's exit within its bound ([`Dumping::finish`]); one still
//! writing then ends with Core's process, and the next Core's first dump
//! deletes its part.
//!
//! A dump thread that panicked is never joined as one: in Core a panic on
//! any thread ends Core (`docs/design/containment.md`, "Decided"), and a
//! `DumpRecorder` client sees its connection close.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Instant;

use verbatim_control::plane::{Answer, Responder};
use verbatim_control::protocol::ReplyPayload;
use verbatim_core_shell_logic::ExitRead;
use verbatim_live::core_shell::door::dump::{
    DumpName, Kind, MayBlock, ToCopy, Traced, Writers, write,
};
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd, UNWANTED_BY_CORE};

/// Where Core's dumps go, as its line and its recording say.
#[derive(Debug)]
pub struct Dumps(DumpsTo);

/// Where Core's dumps go.
#[derive(Debug)]
enum DumpsTo {
    /// A traced run: each dump written into `folder`, the dumps folder its
    /// guardian derived, with `own`, Core's own section, when its ring
    /// began there.
    Traced {
        folder: PathBuf,
        own: Option<Traced>,
    },
    /// A recorded run: `DumpRecorder` is answered with the recording's
    /// `folder`, and nothing is copied.
    Recorded { folder: PathBuf },
    /// A shell tested alone: no dump is written, and `DumpRecorder` is
    /// answered that nothing is traced.
    Untraced,
}

impl Dumps {
    /// A traced run's: into `folder`, the dumps folder, with `own`,
    /// Core's own section when its ring began there.
    #[must_use]
    pub const fn traced(folder: PathBuf, own: Option<Traced>) -> Self {
        Self(DumpsTo::Traced { folder, own })
    }

    /// A recorded run's: `DumpRecorder` names the recording's `folder`.
    #[must_use]
    pub const fn recorded(folder: PathBuf) -> Self {
        Self(DumpsTo::Recorded { folder })
    }

    /// A shell's tested alone, which writes no dump.
    #[must_use]
    pub const fn untraced() -> Self {
        Self(DumpsTo::Untraced)
    }
}

/// The shell's dumps: where they go, how many it has named, and the
/// threads writing them.
#[derive(Debug)]
pub(super) struct Dumping {
    dumps: DumpsTo,
    /// The dumps named so far, which numbers the next.
    named: u64,
    threads: Vec<DumpThread>,
}

/// A dump thread, and the end of the token it holds until its work is
/// done, whose drop says so.
#[derive(Debug)]
struct DumpThread {
    /// The dump's number, for the log.
    n: u64,
    /// The dump's reason, for the log.
    reason: &'static str,
    thread: JoinHandle<()>,
    done: Receiver<Infallible>,
}

/// Who a dump thread answers.
enum Answering {
    /// `DumpRecorder`'s responder, whose drop answers it abandoned.
    Control(Responder),
    /// No one: a child's end, whose dump is logged.
    Logged,
}

impl Dumping {
    /// `dumps`, with no thread.
    pub(super) fn new(dumps: Dumps) -> Self {
        Self {
            dumps: dumps.0,
            named: 0,
            threads: Vec::new(),
        }
    }

    /// Answers `DumpRecorder` with a dump of Core's section and `live`,
    /// every live child's, the hook's ring drained by `drain` first; or
    /// at once with the recording's folder.
    pub(super) fn asked(&mut self, reply: Responder, live: Vec<Traced>, drain: impl FnOnce()) {
        if let DumpsTo::Recorded { folder } = &self.dumps {
            reply.answer(Answer::Reply(ReplyPayload::DumpRecorder {
                path: folder.display().to_string(),
            }));
            return;
        }
        let sections = live
            .into_iter()
            .map(|traced| ToCopy {
                traced,
                ended: false,
            })
            .collect();
        self.start("asked", sections, (Answering::Control(reply), drain));
    }

    /// Whether a child's exit, its code read as `read`, is dumped: one that
    /// shows a defect or that Core made of a child it wanted, in a traced
    /// run.
    pub(super) fn dumps_at(&self, read: ExitRead) -> bool {
        matches!(self.dumps, DumpsTo::Traced { .. }) && reason(read).is_some()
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
        let ended = ended.into_iter().map(|traced| ToCopy {
            traced,
            ended: true,
        });
        let live = live.into_iter().map(|traced| ToCopy {
            traced,
            ended: false,
        });
        self.start(
            reason,
            ended.chain(live).collect(),
            (Answering::Logged, drain),
        );
    }

    /// Drains the hook's ring by `drain`, then starts a dump thread
    /// copying Core's section and `sections`, which answers `answering`;
    /// joins the threads that have ended.
    fn start(
        &mut self,
        reason: &'static str,
        sections: Vec<ToCopy>,
        (answering, drain): (Answering, impl FnOnce()),
    ) {
        self.join_ended();
        let DumpsTo::Traced { folder, own } = &self.dumps else {
            if let Answering::Control(reply) = answering {
                reply.answer(Answer::Error(NOTHING_TRACED.to_owned()));
            }
            return;
        };
        let own = own.iter().cloned().map(|traced| ToCopy {
            traced,
            ended: false,
        });
        let sections: Vec<ToCopy> = own.chain(sections).collect();
        // A section that could not be made was warned of at its making.
        if sections.is_empty() {
            log::debug!(Category::Recording, reason, "no section is traced; no dump");
            if let Answering::Control(reply) = answering {
                reply.answer(Answer::Error(NOTHING_TRACED.to_owned()));
            }
            return;
        }
        // Before the copy starts, so that Core's ring holds every key
        // decided so far.
        drain();
        let folder = folder.clone();
        let pid = std::process::id();
        let n = self.named;
        self.named = n.saturating_add(1);
        let (token, done) = std::sync::mpsc::channel::<Infallible>();
        let spawned = MayBlock::spawn("verbatim-core-dump", move |_| {
            // Dropped last, once the dump is answered and logged.
            let _token = token;
            let name = DumpName::now(Kind::Trace, pid, n, reason);
            let written = write(&folder, &name, &sections, Writers::Process(pid));
            match (&written, answering) {
                (Ok(path), Answering::Control(reply)) => {
                    reply.answer(Answer::Reply(ReplyPayload::DumpRecorder {
                        path: path.display().to_string(),
                    }));
                }
                (Err(error), Answering::Control(reply)) => {
                    reply.answer(Answer::Error(format!(
                        "the dump could not be written: {error}"
                    )));
                }
                (_, Answering::Logged) => {}
            }
            match written {
                Ok(path) => log::info!(
                    Category::Recording,
                    path = %path.display(), "a dump was written"
                ),
                Err(error) => log::warning!(
                    Category::Recording,
                    %error, reason, "a dump could not be written"
                ),
            }
        });
        match spawned {
            Ok(thread) => self.threads.push(DumpThread {
                n,
                reason,
                thread,
                done,
            }),
            // The closure, and any responder, were dropped with it, which
            // answered it abandoned.
            Err(error) => log::warning!(
                Category::Recording,
                %error, reason, "a dump's thread could not start; no dump"
            ),
        }
    }

    /// Joins the dump threads that have ended.
    fn join_ended(&mut self) {
        let (ended, running) = std::mem::take(&mut self.threads)
            .into_iter()
            .partition(|dump| dump.thread.is_finished());
        self.threads = running;
        for dump in ended {
            join(dump.thread);
        }
    }

    /// At Core's exit: waits until `deadline` for each dump thread's work,
    /// so that its dump is whole and any `DumpRecorder` is answered before
    /// the control plane's last writes, and joins each; one still writing
    /// at the deadline is logged and left, and ends with Core's process.
    pub(super) fn finish(&mut self, deadline: Instant) {
        for dump in std::mem::take(&mut self.threads) {
            let left = deadline.saturating_duration_since(Instant::now());
            match dump.done.recv_timeout(left) {
                Ok(never) => match never {},
                Err(RecvTimeoutError::Disconnected) => join(dump.thread),
                Err(RecvTimeoutError::Timeout) => log::warning!(
                    Category::Recording,
                    n = dump.n,
                    reason = dump.reason,
                    "a dump was still being written at Core's exit bound; it ends with Core"
                ),
            }
        }
    }
}

/// Joins a dump thread whose work is done. A panic on it has already
/// ended Core (the module's docs), so its result holds none.
fn join(thread: JoinHandle<()>) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "a dump thread's panic ends Core before any join"
    )]
    let _ = thread.join();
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
