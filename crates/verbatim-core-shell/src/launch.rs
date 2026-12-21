//! A child's launch, on a short-lived thread of its own, so that a launch
//! stuck in `CreateProcess` holds no other: it makes the child's two pipes, its job, its log file
//! and, when Core traces, the section of its trace (`docs/design/trace.md`, "1. Rings"),
//! starts it, hands Core's thread the resources in `Launched`, and ends.
//! Its one answer is its reply token: posted as `Launched` when the launch
//! hands it its resources, and as `LaunchFailed` when it is dropped
//! unanswered, by a failed launch, a panic or a thread that never started.

use std::ffi::OsString;
use std::num::NonZeroU32;
use std::os::windows::io::OwnedHandle;
use std::path::PathBuf;

use verbatim_core_rewrite::{ChildKind, LaunchTicket};
use verbatim_live::core_shell::door::launch::EVENT_PIPE_BUFFER;
use verbatim_live::core_shell::door::launch::{
    ChildEnds, ChildSpec, CrashLink, Kept, ReaderGiven, launch_kept,
};
use verbatim_live::core_shell::door::launch::{End, Flow, pipe};
use verbatim_live::core_shell::door::launch::{
    GenerationRecording, Recording, SectionValue, trace,
};
use verbatim_live::core_shell::door::launch::{ListenerLine, OutpostLine};
use verbatim_live::core_shell::door::launch::{OutpostOptions, Pipes};
use verbatim_live::core_shell::door::run::ProcessName;
use verbatim_log::{self as log, Category};
use verbatim_model::{Pid, ReaderGeneration};
use verbatim_recording::ids::ReaderRole;

use crate::shell::{Item, OutsideInbox};
use verbatim_core_shell_logic::inbox::LaunchedChild;

/// A launched child's resources, handed to Core's thread by move.
#[derive(Debug)]
pub struct Resources {
    /// Core's end of the pipe the child reads commands from.
    commands: OwnedHandle,
    /// Core's end of the pipe the child writes messages to.
    messages: OwnedHandle,
    /// The child, its job and its process, boxed so that the item that
    /// carries it stays small.
    child: Box<Kept>,
    /// Which pair its messages are of.
    kind: ChildKind,
}

/// A launch's resources in its hand-off, as the replay reads them: the
/// child's process id and its kind; the handles are no content.
impl serde::Serialize for Resources {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        LaunchedChild {
            pid: self.child.pid,
            kind: self.kind,
        }
        .serialize(serializer)
    }
}

impl Resources {
    /// A launched child's resources, from its parts, for a test that
    /// launches its own child.
    #[cfg(test)]
    pub(crate) fn of_parts(
        commands: OwnedHandle,
        messages: OwnedHandle,
        child: Kept,
        kind: ChildKind,
    ) -> Self {
        Self {
            commands,
            messages,
            child: Box::new(child),
            kind,
        }
    }

    /// Its parts, taken by Core's thread: the commands' end, the messages'
    /// end, the child and its kind.
    #[must_use]
    pub fn into_parts(self) -> (OwnedHandle, OwnedHandle, Kept, ChildKind) {
        (self.commands, self.messages, *self.child, self.kind)
    }
}

/// What every launch is given: the readers' executables and their lines'
/// settings, fixed for Core's run.
#[derive(Clone, Debug)]
pub struct Launcher {
    /// The listener's executable.
    listener: PathBuf,
    /// The outposts' executable.
    outpost: PathBuf,
    /// How every outpost reads, from `uia.remote_operations`.
    options: OutpostOptions,
    /// Whether every reader's crashes are left to Windows Error Reporting,
    /// from `windows_crash_dumps`.
    windows_crash_dumps: bool,
    /// The processes Verbatim ignores, given to every listener.
    ignored: Vec<Pid>,
    /// This Core's generation, which each reader's line holds.
    generation: NonZeroU32,
    /// Whether this generation records, from which each reader's own
    /// recording is made.
    recording: GenerationRecording,
}

impl Launcher {
    /// The readers beside `folder`, named as their crate builds them.
    #[must_use]
    pub fn beside(
        folder: &std::path::Path,
        (options, windows_crash_dumps): (OutpostOptions, bool),
        ignored: Vec<Pid>,
        generation: NonZeroU32,
        recording: GenerationRecording,
    ) -> Self {
        Self {
            listener: folder.join("verbatim-listener-rewrite.exe"),
            outpost: folder.join("verbatim-outpost-rewrite.exe"),
            options,
            windows_crash_dumps,
            ignored,
            generation,
            recording,
        }
    }

    /// What Core says of its recording at its start, from the level it was
    /// handed; nothing when the
    /// run is not recorded.
    #[must_use]
    pub fn announcement(&self) -> Option<verbatim_model::Message> {
        use verbatim_live::core_shell::door::launch::Recorded;
        use verbatim_model::Message;
        match &self.recording {
            GenerationRecording::DoesNotRecord => None,
            GenerationRecording::Records { recorded, .. } => Some(match recorded {
                Recorded::Detailed => Message::RecordingEnabled,
                Recorded::Video => Message::RecordingVideoEnabled,
                Recorded::VideoFailed => Message::RecordingVideoFailed,
                Recorded::RecorderFailed => Message::RecordingFailed,
            }),
        }
    }

    /// This Core's generation, the origin of its traces.
    pub(crate) const fn generation(&self) -> NonZeroU32 {
        self.generation
    }

    /// How a reader is handed its recording: traced in a run that does
    /// not record, whether or not Core's own section was made, since the
    /// reader's parent, Core's shell, makes the reader's.
    fn handed(&self) -> Handed {
        match &self.recording {
            GenerationRecording::DoesNotRecord => Handed::Traced,
            GenerationRecording::Records { folder, .. } => Handed::Recorded(folder.clone()),
        }
    }

    /// Launches a child of `kind` on a thread of its own, which answers
    /// on `inbox` with `ticket`.
    pub fn launch(&self, ticket: LaunchTicket, kind: ChildKind, inbox: OutsideInbox) {
        let generation = ticket.generation();
        let reply = Reply {
            answer: Some((inbox, ticket)),
        };
        let readers = ReaderGeneration {
            core: self.generation,
            peer: generation.0.0,
        };
        let role = match kind {
            ChildKind::Listener => ReaderRole::Listener,
            ChildKind::Outpost => ReaderRole::Outpost,
        };
        let handed = self.handed();
        let (exe, line, log_name) = match kind {
            ChildKind::Listener => {
                let line = ListenerLine {
                    generation: readers,
                    windows_crash_dumps: self.windows_crash_dumps,
                    ignored: self.ignored.clone(),
                };
                let log_name = line.log_name();
                let line: Box<Line> = Box::new(move |pipes, crash, recording| {
                    line.command_line(pipes, crash, recording)
                });
                (self.listener.clone(), line, log_name)
            }
            ChildKind::Outpost => {
                let line = OutpostLine {
                    generation: readers,
                    windows_crash_dumps: self.windows_crash_dumps,
                    options: self.options,
                };
                let log_name = line.log_name();
                let line: Box<Line> = Box::new(move |pipes, crash, recording| {
                    line.command_line(pipes, crash, recording)
                });
                (self.outpost.clone(), line, log_name)
            }
        };
        let spawned = std::thread::Builder::new()
            .name(format!("verbatim-launch-{}", generation.0.0))
            .spawn(move || {
                let reader = (kind, role, readers);
                match start(&exe, (&*line, handed), &log_name, reader) {
                Ok(resources) => reply.launched(resources),
                Err(error) => {
                    log::warning!(Category::Processes, ?generation, exe = %exe.display(), %error,
                        "a child could not be launched");
                }
                }
            });
        if let Err(error) = spawned {
            // The thread's closure, and its reply, were dropped with it, which
            // answered `LaunchFailed`.
            log::warning!(
                Category::Processes,
                ?generation, %error, "a launch's thread could not start"
            );
        }
    }
}

/// A reader's command line, given its pipes, its crash link's argument and its
/// recording.
type Line = dyn Fn(Pipes, Option<&str>, &Recording<SectionValue>) -> OsString + Send;

/// How a reader is handed its recording.
enum Handed {
    /// Recorded, into the recording's folder.
    Recorded(PathBuf),
    /// Traced, into a section its launch makes.
    Traced,
}

/// Makes the child's pipes, its crash link and, when it is traced, its
/// section, and starts it in a job of its own. A section that cannot be made
/// leaves the child untraced (`docs/design/trace.md`, "Failures"), and a link
/// that cannot be made leaves it unlinked, each with a warning.
fn start(
    exe: &std::path::Path,
    (line, handed): (&Line, Handed),
    log_name: &ProcessName,
    (kind, role, generation): (ChildKind, ReaderRole, ReaderGeneration),
) -> std::io::Result<Resources> {
    let (commands, theirs_in) = pipe(Flow::Outbound, EVENT_PIPE_BUFFER, End::Overlapped)?;
    let (messages, theirs_out) = pipe(Flow::Inbound, EVENT_PIPE_BUFFER, End::Overlapped)?;
    let (recording, section) = match handed {
        Handed::Recorded(folder) => (Recording::Recorded { folder }, None),
        Handed::Traced => trace::section().map_or((Recording::Off, None), |section| {
            let value = SectionValue::of(&section);
            (Recording::Traced { section: value }, Some(section))
        }),
    };
    let crash = CrashLink::new()
        .map_err(|error| {
            log::warning!(
                Category::Processes,
                %error, "a child's crash link could not be made; a crash leaves no call stacks"
            );
        })
        .ok();
    let linked = crash.as_ref().map(CrashLink::argument);
    let arguments =
        |pipe_in, pipe_out| line(Pipes { pipe_in, pipe_out }, linked.as_deref(), &recording);
    let spec = ChildSpec {
        exe,
        arguments: &arguments,
        log_name,
    };
    let ends = ChildEnds {
        commands: theirs_in,
        messages: theirs_out,
    };
    let given = ReaderGiven {
        role,
        generation,
        section,
        crash,
    };
    let child = launch_kept(&spec, ends, given)?;
    log::info!(
        Category::Processes,
        pid = child.pid.get(), exe = %exe.display(), "a child was launched"
    );
    Ok(Resources {
        commands,
        messages,
        child: Box::new(child),
        kind,
    })
}

/// A launch's one answer: `Launched` when it is given the resources,
/// `LaunchFailed` when it is dropped unanswered.
struct Reply {
    /// Where it answers, and the launch's ticket it hands back: taken by
    /// the answer, so that the drop answers only an unanswered reply.
    answer: Option<(OutsideInbox, LaunchTicket)>,
}

impl Reply {
    /// Answers with the child's resources.
    fn launched(mut self, resources: Resources) {
        if let Some((inbox, ticket)) = self.answer.take() {
            // Core's thread has gone only as the process ends.
            let _ = inbox.send(Item::Launched(ticket, resources));
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if let Some((inbox, ticket)) = self.answer.take() {
            let _ = inbox.send(Item::LaunchFailed(ticket));
        }
    }
}
