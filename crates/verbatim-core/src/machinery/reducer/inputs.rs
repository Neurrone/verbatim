//! What one step of the reducer takes and what it gives.

use std::time::Duration;

use verbatim_input::RaisedGesture;
#[cfg(test)]
use verbatim_model::act::Act;
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_model::{CallerUtteranceId, Earcon, KeySeq, OutputDevice, Pid, TraceId, WindowHandle};
use verbatim_protocol::cause::SeenKey;
use verbatim_protocol::peer::end::{ChildEnd, EndWhy};
use verbatim_protocol::peer::{
    AppName, FromListener, FromOutpost, NonEmpty, PeerGeneration, ProcessRun, RequestNumber,
};
use verbatim_protocol::speech::{SpeechAnswer, SpeechAsk};

use verbatim_settings::dialog::{FromDialog, SaveOutcome, ToDialog, WaitingKeep};
use verbatim_settings::{AwakeSeconds, Rendering};

use super::Leaving;
use super::check::InUse;
use super::decisions::Decision;
#[cfg(any(test, feature = "sim"))]
use crate::features::probe;
use crate::machinery::commands::{Chord, Resolved};
use crate::machinery::harness::{self, ControlInput, HarnessNumber};
use crate::machinery::keys::Press;
use crate::machinery::links::{ChildKind, Integrity, LaunchTicket, Open, Sending};
use crate::machinery::queue::Unsaid;
use crate::machinery::rules::BuiltInModules;
use crate::machinery::rules::reload::ModulesTicket;
use crate::machinery::speech::Speech;
use crate::machinery::started::Started;
#[cfg(test)]
use crate::machinery::work::WorkDone;
use crate::machinery::work::{Work, WorkAnswered};

/// What Core's shell hands the reducer.
#[derive(Debug)]
pub enum Input {
    /// The listener's message.
    Listener(PeerGeneration, FromListener),
    /// An outpost's message, in either of its states.
    Outpost(PeerGeneration, FromOutpost),
    /// A child's message that did not decode as its pair's.
    Undecoded(PeerGeneration),
    /// A peer's pipe ended, after every message it wrote.
    PipeEnded(PeerGeneration),
    /// A child's process started, with this id: its launch's ticket, become
    /// its open pipe.
    Launched(Open, Pid),
    /// A child's process could not be started: its launch's ticket, given
    /// back.
    LaunchFailed(LaunchTicket),
    /// A program was opened for its outpost: its run, as read, with its name
    /// and its integrity level.
    Opened(PeerGeneration, ProcessRun, AppName, Integrity),
    /// A program could not be opened for its outpost, for this reason.
    Unopened(PeerGeneration, Unopened),
    /// A child's process exited, for this reason.
    Exited(PeerGeneration, ChildEnd),
    /// A program's run that Core had its shell watch ([`Effect::Watch`])
    /// exited, or was gone as its watch opened.
    ProgramExited(ProcessRun),
    /// The keyboard hook is installed, a fact of Core's readiness.
    Hooked,
    /// A key was pressed, and this is what it comes to, found as it arrived
    /// ([`commands::resolve`](crate::commands::resolve)). A command's job
    /// owns the key if the hook held it.
    Pressed(Press, Resolved),
    /// The hook deferred a key behind a held one.
    Deferred {
        /// The key.
        stroke: Stroke,
        /// Whether it was pressed, or else released.
        pressed: bool,
        /// Its number, for a press that is no modifier's.
        key: Option<KeySeq>,
    },
    /// The shell did not send this request, since its window is hung.
    RefusedHung(RequestNumber),
    /// The answer of the last [`Effect::Check`], read as it is given: the
    /// requests whose windows are hung, and what is in use, `None` with no
    /// window in front.
    Checked(Vec<RequestNumber>, Option<InUse>),
    /// A job's blocking work ended, as its [`Answer`](crate::WorkAnswer) said.
    Worked(WorkAnswered),
    /// The reducer's next wake, [`Reducer::next_due`](super::Reducer::next_due), came.
    Time,
    /// What speech told, posted by its thread.
    Speech(SpeechAnswer),
    /// What the settings dialog says.
    Dialog(FromDialog),
    /// The saver's word on a write that changes of the dialog, or the command that
    /// saves the settings, waited for: all of them, by [`Effect::Save`]'s `keep`, and
    /// what became of it.
    Saved {
        /// What waited, each told of it now.
        keeps: NonEmpty<WaitingKeep>,
        /// Whether the file holds the settings, and if not, why.
        written: SaveOutcome,
    },
    /// The audio thread's one answer to an [`Effect::OpenDevice`].
    DeviceOpened {
        /// The request.
        request: RequestNumber,
        /// Whether the device is the one in use. Where it is not, the one before is,
        /// and it was not opened or never tried.
        opened: bool,
    },
    /// The built-in modules were read again, as [`Effect::ReadModules`] asked:
    /// its ticket, and what was read, [`BuiltInModules::Unlisted`] too where
    /// the reading could not be done at all.
    ModulesRead(ModulesTicket, BuiltInModules),
    /// The harness's key of this number reached Core, after every
    /// transition of its stroke.
    HarnessKey(HarnessNumber),
    /// A request of the control plane's.
    Control(ControlInput),
    /// An error line was logged in Core's process, on this trace, none when
    /// it showed none: the error sound is played, as NVDA's log handler
    /// plays one for each.
    ErrorLogged(Option<TraceId>),
    /// The shell has this said, in turn with the queue's jobs.
    Say(verbatim_model::Message),
    /// The shell is to be reminded after this long, by one [`Effect::Reminded`]: the
    /// last asked for replaces one still to come.
    Remind(Duration),
    /// Quit, in this way: every child is closed, and Core exits at the end
    /// of the step. A second quit does nothing.
    Quit(Leaving),
    /// A probe to queue.
    #[cfg(any(test, feature = "sim"))]
    Probe(probe::Job),
}

#[cfg(test)]
impl Input {
    /// Work `number`'s answer, `None` when it had not started in time,
    /// made as no shell can make it, for tests of a malformed answer and
    /// of answers built by hand.
    pub(crate) const fn worked(number: RequestNumber, done: Option<WorkDone>) -> Self {
        Self::Worked(WorkAnswered::new(number, done))
    }
}

/// Why a program could not be opened for its outpost. Each leaves the run
/// as gone to Core, which opens it again for the next request that needs
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unopened {
    /// The harness names its process to be ignored.
    Ignored,
    /// Its run has ended, or its process is another run.
    Gone,
    /// Windows refused the opening, as for a protected process.
    Refused,
    /// The opening failed for another reason, logged where it failed.
    Failed,
}

/// What the reducer has Core's shell do, in order.
#[derive(Debug)]
pub enum Effect {
    /// Send a child a message of its pair's, unless this window of the
    /// request is hung. Only [`Open::send`] makes one, while the child's
    /// pipe is open.
    Send(Sending),
    /// Watch each of these runs for its exit, told as
    /// [`Input::ProgramExited`], at once for one already gone; a run
    /// watched already is not watched twice, and one that cannot be opened
    /// is not watched.
    Watch(NonEmpty<ProcessRun>),
    /// Close a child's pipe, and wait for its exit.
    ClosePipe(Open),
    /// Start a child of this kind, answering with the ticket.
    Launch(LaunchTicket, ChildKind),
    /// Open a program for its outpost, as the next input says.
    Open(PeerGeneration, ProcessRun),
    /// End a child, for this reason.
    EndChild(PeerGeneration, EndWhy),
    /// Speak. As it applies this, Core's shell posts the control plane the
    /// utterance's speech frame, so one is posted ahead of whatever a later
    /// effect posts.
    Say(Saying),
    /// Ask this of speech. Core's first effect is its ask for a synthesizer.
    Speech(SpeechAsk),
    /// Send the program these keys, in order, with one `SendInput`.
    SendKeys(Vec<SentTransition>),
    /// Release each of these keys that Windows still has down, in order,
    /// and send nothing else: at Core's exit, the keys whose last unsent
    /// transition is a release.
    ReleaseAtExit(Vec<Stroke>),
    /// Send the program this chord: its modifiers not down pressed first
    /// and released after, its key's press and its release.
    Press(Chord),
    /// Find which of these requests' windows are hung, and what is in use.
    Check(Vec<(RequestNumber, WindowHandle)>),
    /// Do this blocking work, unless its time has passed.
    Work(Work),
    /// Give up on the worker doing this blocking work.
    AbandonWork(RequestNumber),
    /// Core is ready, said once: its keyboard hook is installed, its
    /// listener's desktop registration is made, its first focus is committed, and
    /// Verbatim's own outpost and two unassigned outposts are up.
    Ready,
    /// The outpost of this program exited, for this reason, and Core has
    /// handled its end: sent to the control plane's event subscribers.
    OutpostEnded(ProcessRun, ChildEnd),
    /// An entry's job starts running: sent to the control plane's event
    /// subscribers, ahead of every other effect of the job's.
    Started(Started),
    /// Answer a control request now.
    Answer(harness::Answer),
    /// Open Verbatim's menu at the desktop's centre, as NVDA's `showGui`
    /// does (`gui/__init__.py` 202 to 207).
    ShowMenu,
    /// Give the keyboard hook a table of these rules, in place of the one it has:
    /// asked in the step that changes a setting they come from, by the one function
    /// that replaces the settings file. Core's shell numbers the table.
    // TODO(port): asked too when extensions or the user's map change the commands
    // (docs/roadmap/keys.md).
    KeyTable(Box<verbatim_input::HookRules>),
    /// Save the settings file.
    Save {
        /// All of it, as it is to be.
        settings: Box<verbatim_settings::Settings>,
        /// The change of the settings dialog, or the command, that is answered once this, or a
        /// newer save in its place, is written or has failed
        /// ([`Input::Saved`]), if one waits for it.
        keep: Option<WaitingKeep>,
    },
    /// Have the audio thread play on this device, answered once, by an
    /// [`Input::DeviceOpened`] of this request.
    OpenDevice {
        /// The request.
        request: RequestNumber,
        /// The device.
        device: OutputDevice,
    },
    /// Read the folder of the built-in modules again, off Core's thread, and
    /// answer with the ticket, once, by an [`Input::ModulesRead`].
    ReadModules(ModulesTicket),
    /// Have the audio thread keep the device awake this long, which it cannot refuse:
    /// in effect and saved already.
    KeepAwake(AwakeSeconds),
    /// Tell the settings dialog this.
    Dialog(Box<ToDialog>),
    /// What the shell asked to be reminded of by [`Input::Remind`] is due.
    Reminded,
    /// Play this sound.
    Play(Sounded),
    /// Log this gesture, which the user made, with the trace of what it
    /// began, none when it began nothing, as when it only passes.
    Gesture(Option<TraceId>, RaisedGesture),
    /// Log a decision, with the trace of the work it is about, none for one
    /// about a peer.
    Log(Option<TraceId>, Decision),
}

/// An utterance to speak, with all that rendering, speech and the measure of
/// its latency take of Core. Only Core makes one.
#[derive(Debug)]
pub struct Saying {
    pub(super) id: CallerUtteranceId,
    pub(super) key: KeySeq,
    pub(super) speech: Speech,
    pub(super) rendering: Rendering,
    pub(super) unsaid: Unsaid,
    pub(super) last_key: SeenKey,
}

impl Saying {
    /// Its number.
    #[must_use]
    pub const fn id(&self) -> CallerUtteranceId {
        self.id
    }

    /// The newest key press as its job was queued, which a later one's cut
    /// fences off.
    #[must_use]
    pub const fn key(&self) -> KeySeq {
        self.key
    }

    /// What it says.
    #[must_use]
    pub const fn speech(&self) -> &Speech {
        &self.speech
    }

    /// How it is to sound.
    #[must_use]
    pub const fn rendering(&self) -> Rendering {
        self.rendering
    }

    /// Its cause, times and figures, which Core's shell completes as it applies
    /// this (ADR 0011, "Logging and latency").
    #[must_use]
    pub const fn unsaid(&self) -> Unsaid {
        self.unsaid
    }

    /// The last key Core took.
    #[must_use]
    pub const fn last_key(&self) -> SeenKey {
        self.last_key
    }

    /// `speech` for a test, said as utterance `id` after the first key press.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn fixture(
        id: CallerUtteranceId,
        speech: impl Into<Speech>,
        rendering: Rendering,
        unsaid: Unsaid,
    ) -> Self {
        Self {
            id,
            key: KeySeq::new(1),
            speech: speech.into(),
            rendering,
            unsaid,
            last_key: SeenKey::NoneYet,
        }
    }
}

/// A sound to play outside an utterance, or what the theme has in its place.
/// Only Core makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sounded {
    pub(super) earcon: Earcon,
    pub(super) trace: TraceId,
    pub(super) rendering: Rendering,
}

impl Sounded {
    /// The event it tells of.
    #[must_use]
    pub const fn earcon(self) -> Earcon {
        self.earcon
    }

    /// The trace it is played on.
    #[must_use]
    pub const fn trace(self) -> TraceId {
        self.trace
    }

    /// How it is to sound.
    #[must_use]
    pub const fn rendering(self) -> Rendering {
        self.rendering
    }

    /// `earcon` on `trace`, for a test.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn fixture(earcon: Earcon, trace: TraceId) -> Self {
        Self {
            earcon,
            trace,
            rendering: Rendering::fixture(),
        }
    }
}

impl Effect {
    /// The trace it is made for, none for one that is of no one trace.
    #[must_use]
    pub const fn trace(&self) -> Option<TraceId> {
        match self {
            Self::Log(trace, _) | Self::Gesture(trace, _) => *trace,
            Self::Say(saying) => Some(saying.unsaid.trace()),
            Self::Work(work) => Some(work.trace()),
            Self::Started(started) => Some(started.trace()),
            Self::Play(sounded) => Some(sounded.trace),
            Self::Send(sending) => sending.message().trace(),
            Self::Watch(_)
            | Self::ClosePipe(_)
            | Self::Launch(..)
            | Self::Open(..)
            | Self::EndChild(..)
            | Self::Check(_)
            | Self::Ready
            | Self::OutpostEnded(..)
            | Self::Answer(_)
            | Self::ShowMenu
            | Self::Speech(_)
            | Self::SendKeys(_)
            | Self::ReleaseAtExit(_)
            | Self::Reminded
            | Self::KeyTable(_)
            | Self::Save { .. }
            | Self::OpenDevice { .. }
            | Self::ReadModules(_)
            | Self::KeepAwake(_)
            | Self::Dialog(_)
            | Self::Press(_)
            | Self::AbandonWork(_) => None,
        }
    }
}

#[cfg(test)]
impl Effect {
    /// The act it makes on Windows outside the batch, a row of the real-API
    /// matrix, none for an effect that stays in Verbatim's own processes: a new
    /// effect decides its row here (Claude, 2026-12-07).
    #[must_use]
    pub(crate) fn act(&self) -> Option<Act> {
        match self {
            Self::SendKeys(_) => Some(Act::SendHeldStroke),
            Self::ReleaseAtExit(_) => Some(Act::ReleaseAtExit),
            Self::Press(_) => Some(Act::PressChord),
            Self::Work(work) => work.work().act(),
            // A message to a reader runs in the batch; whether a window is hung
            // is read, which changes nothing; a child Core starts and ends is one
            // of Verbatim's own processes; a program's exit is waited on, which
            // changes nothing; a popped menu and the settings dialog are
            // Verbatim's own windows; the modules are Verbatim's own files,
            // which are read.
            Self::Send(..)
            | Self::Watch(_)
            | Self::ClosePipe(_)
            | Self::Launch(..)
            | Self::Open(..)
            | Self::EndChild(..)
            | Self::Say(_)
            | Self::Speech(_)
            | Self::Check(_)
            | Self::AbandonWork(_)
            | Self::Ready
            | Self::OutpostEnded(..)
            | Self::Started(_)
            | Self::Answer(_)
            | Self::ShowMenu
            | Self::KeyTable(_)
            | Self::Save { .. }
            | Self::OpenDevice { .. }
            | Self::ReadModules(_)
            | Self::KeepAwake(_)
            | Self::Dialog(_)
            | Self::Reminded
            | Self::Play(_)
            | Self::Gesture(..)
            | Self::Log(..) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use verbatim_model::act::Act;
    use verbatim_protocol::peer::fixtures::TRACE;
    use verbatim_protocol::peer::{RequestNumber, Time};
    use verbatim_protocol::speech::SpeechAsk;

    use super::Effect;
    use crate::machinery::commands::Chord;
    use crate::machinery::work::{PointerMove, ScreenPoint, ShellWork, Work};

    /// Every act of the matrix is one an effect makes, so no row stands for
    /// an act Core never makes.
    #[test]
    fn each_act_is_made_by_an_effect() {
        let number = RequestNumber(NonZeroU64::MIN);
        let work = |work| Effect::Work(Work::new((number, TRACE), work, Time(0)));
        let effects = [
            Effect::SendKeys(Vec::new()),
            Effect::ReleaseAtExit(Vec::new()),
            Effect::Press(Chord::new(Vec::new(), 0x41, 0x1E, false)),
            work(ShellWork::WriteClipboard(String::new())),
            work(ShellWork::Open(String::new())),
            work(ShellWork::MovePointer(PointerMove::new(
                ScreenPoint::new(0, 0),
                None,
            ))),
            work(ShellWork::ReadClipboard),
            Effect::Speech(SpeechAsk::StopAllSpeech),
        ];
        let made: Vec<Act> = effects.iter().filter_map(Effect::act).collect();
        assert_eq!(made, Act::ALL);
    }
}
