//! A child's launch, on a short-lived thread of its own, so that a launch
//! stuck in `CreateProcess` holds no other: it makes the child's two pipes, its job, its log file
//! and, when Core traces, the section of its trace
//! (`books/dev/src/explanation/design/dumps.md`, "The ring"), starts it, hands
//! Core's thread the resources in `Launched`, and ends. Its one answer is its
//! reply token: posted as `Launched` when the launch hands it its resources, and
//! as `LaunchFailed` when it is dropped unanswered, by a failed launch or a
//! thread that never started. A panic of the thread ends Core, as any does, and
//! answers nothing.

use std::ffi::OsString;
use std::num::{NonZeroU32, NonZeroU64};
use std::os::windows::io::OwnedHandle;
use std::path::PathBuf;
use std::sync::Arc;

use verbatim_core::{ChildKind, LaunchTicket};
use verbatim_live::core_shell::door::launch::EVENT_PIPE_BUFFER;
use verbatim_live::core_shell::door::launch::{
    ChildEnds, ChildSpec, CrashLink, EndRefused, Kept, ReaderGiven, launch_kept,
};
use verbatim_live::core_shell::door::launch::{End, Flow, pipe};
use verbatim_live::core_shell::door::launch::{
    GenerationRecording, Recorded, Recording, SectionValue, trace,
};
use verbatim_live::core_shell::door::launch::{ListenerLine, OutpostLine};
use verbatim_live::core_shell::door::launch::{OutpostOptions, Pipes};
use verbatim_live::core_shell::door::run::ProcessName;
use verbatim_log::{self as log, Category};
use verbatim_model::{Message, Pid, ReaderGeneration};
use verbatim_protocol::peer::{PeerGeneration, RequestNumber};
use verbatim_recording::ids::ReaderRole;
use verbatim_recording::recorder::{Carrier, Hands as _, Recorder, carrier};
use verbatim_windows_calls::api::OutsideCall;
use verbatim_windows_calls::utf16::Utf16;

use crate::shell::{Item, OutsideInbox};
use crate::short_lived;
use verbatim_core_shell_logic::inbox::LaunchedChild;
use verbatim_core_shell_logic::not_ended::{Child, NotEnded};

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
    /// The folder of the recording it was launched to record into, if any.
    recording: Option<Utf16>,
}

/// A launch's resources in its hand-off, as the replay reads them: the
/// child's process id, its kind and what it was launched to record into; the
/// handles are no content.
impl serde::Serialize for Resources {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        LaunchedChild {
            pid: self.child.pid,
            kind: self.kind,
            recording: self.recording.clone(),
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
            recording: None,
        }
    }

    /// Its parts, taken by Core's thread: the commands' end, the messages'
    /// end, the child, its kind and what it was launched to record into.
    #[must_use]
    pub fn into_parts(self) -> (OwnedHandle, OwnedHandle, Kept, ChildKind, Option<Utf16>) {
        let Self {
            commands,
            messages,
            child,
            kind,
            recording,
        } = self;
        (commands, messages, *child, kind, recording)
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
}

impl Launcher {
    /// The readers beside `folder`, named as their crate builds them.
    #[must_use]
    pub fn beside(
        folder: &std::path::Path,
        (options, windows_crash_dumps): (OutpostOptions, bool),
        ignored: Vec<Pid>,
        generation: NonZeroU32,
    ) -> Self {
        Self {
            listener: folder.join("verbatim-listener.exe"),
            outpost: folder.join("verbatim-outpost.exe"),
            options,
            windows_crash_dumps,
            ignored,
            generation,
        }
    }

    /// This Core's generation, the origin of its traces.
    pub(crate) const fn generation(&self) -> NonZeroU32 {
        self.generation
    }

    /// Launches a child of `kind` on a thread of its own, which answers
    /// on `inbox` with `ticket`: to record into `recording`, if any.
    pub fn launch(
        &self,
        ticket: LaunchTicket,
        kind: ChildKind,
        recording: Option<Utf16>,
        inbox: OutsideInbox,
    ) {
        let generation = ticket.generation();
        let recorder = inbox.recorder();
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
        short_lived::start(&format!("verbatim-launch-{}", generation.0.0), move || {
            let reader = (kind, role, readers);
            match start(&exe, (&*line, recording), &log_name, reader, recorder) {
                Ok(resources) => reply.launched(resources),
                Err(error) => {
                    log::warning!(Category::Processes, ?generation, exe = %exe.display(), %error,
                        "a child could not be launched");
                }
            }
        });
    }
}

/// What Core says of its recording at its start, from the level it was handed;
/// nothing when it does not record.
#[must_use]
pub fn announcement(recording: &GenerationRecording) -> Option<Message> {
    match recording {
        GenerationRecording::DoesNotRecord => None,
        GenerationRecording::Records { recorded, .. } => Some(match recorded {
            Recorded::Detailed => Message::RecordingEnabled,
            Recorded::Video => Message::RecordingVideoEnabled,
            Recorded::VideoFailed => Message::RecordingVideoFailed,
            Recorded::RecorderFailed => Message::RecordingFailed,
        }),
    }
}

/// A reader's command line, given its pipes, its crash link's argument and its
/// recording.
type Line = dyn Fn(Pipes, Option<&str>, &Recording<SectionValue>) -> OsString + Send;

/// Makes the child's pipes, its crash link and its section, whose ring it
/// copies to the recording's folder where there is one, and starts it
/// in a job of its own. A section that cannot be made
/// leaves the child neither traced nor recorded
/// (`books/dev/src/explanation/design/dumps.md`, "The ring"), and a link that
/// cannot be made leaves it unlinked, each with a warning.
///
/// Making them and starting the child are each an [`OutsideCall`].
fn start(
    exe: &std::path::Path,
    (line, records): (&Line, Option<Utf16>),
    log_name: &ProcessName,
    (kind, role, generation): (ChildKind, ReaderRole, ReaderGeneration),
    recorder: &'static Recorder,
) -> std::io::Result<Resources> {
    let outside = Carrier::<carrier::Outside>::of(recorder);
    let made = outside.attempt(OutsideCall::MakeEnds, || {
        let commands = pipe(Flow::Outbound, EVENT_PIPE_BUFFER, End::Overlapped)?;
        let messages = pipe(Flow::Inbound, EVENT_PIPE_BUFFER, End::Overlapped)?;
        let section = trace::section(trace::RingOf::Reader);
        let crash = CrashLink::new()
            .map_err(|error| {
                log::warning!(
                    Category::Processes,
                    %error, "a child's crash link could not be made; a crash leaves no call stacks"
                );
            })
            .ok();
        Ok::<_, std::io::Error>((commands, messages, section, crash))
    });
    let ((commands, theirs_in), (messages, theirs_out), section, crash) = made?;
    let value = section.as_ref().map(SectionValue::of);
    let folder = records.as_ref().and_then(Utf16::path);
    let recording = Recording::of(value, folder.as_deref());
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
        refused: refused(generation.peer, recorder),
    };
    let child = outside.attempt(OutsideCall::LaunchChild, || launch_kept(&spec, ends, given))?;
    log::info!(
        Category::Processes,
        pid = child.pid.get(), exe = %exe.display(), "a child was launched"
    );
    Ok(Resources {
        commands,
        messages,
        child: Box::new(child),
        kind,
        recording: records,
    })
}

/// Writes that Windows would not end the reader of `generation`.
#[must_use]
pub fn refused(generation: NonZeroU64, recorder: &'static Recorder) -> EndRefused {
    let by = Carrier::<carrier::Inbox>::of(recorder);
    let child = Child::Reader(PeerGeneration(RequestNumber(generation)));
    Arc::new(move |pid, error| {
        let _ = by.send(NotEnded {
            child,
            pid,
            os_error: error.raw_os_error(),
        });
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
            inbox.send(Item::Launched(ticket, resources));
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if let Some((inbox, ticket)) = self.answer.take() {
            inbox.send(Item::LaunchFailed(ticket));
        }
    }
}
