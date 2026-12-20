//! Core's shell's dumps (`docs/design/trace.md`, "4. Dumps"): at
//! `DumpRecorder`, and at a child's end that shows a defect or that Core
//! made, the shell drains the keyboard hook's ring, so that Core's ring
//! holds every key decided so far, takes a shared handle on each section
//! it holds, and starts a short-lived `MayBlock` thread that copies them
//! and writes the dump. A dump thread is held until it has ended, and
//! joined at the next dump's start; Core's process's end ends any still
//! writing, whose part the next Core's first dump deletes.

use std::path::PathBuf;
use std::thread::JoinHandle;

use verbatim_control::plane::{Answer, Responder};
use verbatim_control::protocol::ReplyPayload;
use verbatim_live::core_shell::door::dump::{
    DumpName, Kind, MayBlock, ToCopy, Traced, Writers, write,
};
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};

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

    /// A shell's tested alone: traced, with no section of its own, its
    /// dumps' folder the system's temporary one.
    #[must_use]
    pub fn untraced() -> Self {
        Self::traced(std::env::temp_dir(), None)
    }
}

/// The shell's dumps: where they go, and the threads writing them.
#[derive(Debug)]
pub(super) struct Dumping {
    dumps: DumpsTo,
    threads: Vec<JoinHandle<()>>,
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
            threads: Vec::new(),
        }
    }

    /// Answers `DumpRecorder` with a dump of Core's section and `live`,
    /// every live child's, or at once with the recording's folder.
    pub(super) fn asked(&mut self, reply: Responder, live: Vec<Traced>) {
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
        self.start("asked", sections, Answering::Control(reply));
    }

    /// Whether a child's `end` is dumped: one that shows a defect or that
    /// Core made, in a traced run.
    pub(super) fn dumps_at(&self, end: ChildEnd) -> bool {
        matches!(self.dumps, DumpsTo::Traced { .. }) && reason(end).is_some()
    }

    /// Dumps at a child's `end`, when [`Self::dumps_at`] says so:
    /// `ended`, the ended child's section, Core's and `live`, every live
    /// child's.
    pub(super) fn child_ended(&mut self, end: ChildEnd, ended: Option<Traced>, live: Vec<Traced>) {
        let Some(reason) = reason(end) else {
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
        self.start(reason, ended.chain(live).collect(), Answering::Logged);
    }

    /// Starts a dump thread copying Core's section and `sections`, which
    /// answers `answering`; joins the threads that have ended.
    fn start(&mut self, reason: &'static str, sections: Vec<ToCopy>, answering: Answering) {
        self.join_ended();
        let DumpsTo::Traced { folder, own } = &self.dumps else {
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
        let folder = folder.clone();
        let pid = std::process::id();
        let spawned = MayBlock::spawn("verbatim-core-dump", move |_| {
            let name = DumpName::now(Kind::Trace, pid, reason);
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
            Ok(thread) => self.threads.push(thread),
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
            .partition(JoinHandle::is_finished);
        self.threads = running;
        for thread in ended {
            if thread.join().is_err() {
                log::defect!(Category::Recording, "a dump's thread panicked");
            }
        }
    }
}

/// What `DumpRecorder` is answered when no section is traced.
pub const NOTHING_TRACED: &str = "no process is traced, so there is nothing to dump";

/// The reason a dump at a child's `end` names, when the end is dumped:
/// one that shows a defect or that Core made.
fn reason(end: ChildEnd) -> Option<&'static str> {
    (end.is_defect() || end == ChildEnd::EndedByCore).then_some(match end {
        ChildEnd::EndedByCore => "ended-by-core",
        ChildEnd::Crashed(_) => "crashed",
        ChildEnd::Unknown(_) => "unknown-end",
        ChildEnd::Unread => "unread",
        ChildEnd::Deliberate(ReaderEnd::Panicked) => "panicked",
        ChildEnd::Deliberate(_) => "deliberate",
    })
}
