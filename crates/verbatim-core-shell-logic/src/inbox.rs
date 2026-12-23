//! Core's inbox items as the hand-off lines write them: one type, which
//! Core's shell fills with its live parts and the replay with what a line
//! holds of them, so that the form Core writes and the form the replay
//! reads cannot differ.

use std::fmt::Debug;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_core_rewrite::{ChildKind, HarnessNumber, SpeechProgress};
use verbatim_input::FromHook;
use verbatim_model::synth::{RunningSynth, Unstarted};
use verbatim_model::{TraceId, UtteranceId};
use verbatim_protocol::peer::recording::{FromGuardian, ShortLog};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber, UndecodedFrame};
use verbatim_windows_calls::utf16::Utf16;

use crate::child::FromChild;

/// The parts of an item that differ between Core's shell, which holds
/// them live, and the replay, which reads what a line holds of them.
pub trait Parts {
    /// A launch's ticket, written as its generation.
    type Ticket: Debug + Serialize;
    /// A launched child's resources, written as a [`LaunchedChild`].
    type Launched: Debug + Serialize;
    /// A closing child's exit, written as its generation.
    type Exit: Debug + Serialize + Into<PeerGeneration>;
    /// The thread Core lost.
    type Lost: Debug + Serialize;
    /// A control request's reply token, never written.
    type Reply: Debug;
}

/// What Core's thread takes in one turn, live and replayed: every kind of
/// line its `take` may name is a variant here, and both read this one type
/// with a `match` of every variant, so a new kind does not compile until
/// the replay reads it back.
#[derive(Debug, Serialize)]
#[serde(untagged, bound(serialize = ""))]
pub enum Waking<P: Parts> {
    /// An item of the inbox, whose `send` line holds it.
    Item(Item<P>),
    /// A child's message, whose `receive` line holds it.
    Message(#[serde(skip)] PeerGeneration, FromChild),
    /// A child's frame that did not decode, whose `receive` line holds it.
    Undecoded(UndecodedFrame),
    /// What the keyboard hook told, in the order it decided keys, which the
    /// `take` itself holds.
    Hooked(FromHook),
}

/// An item of Core's inbox: all that crosses to Core's thread stamped by a
/// `send` line.
#[derive(Debug, Serialize, Deserialize)]
#[serde(bound(
    serialize = "",
    deserialize = "P::Ticket: Deserialize<'de>, P::Launched: Deserialize<'de>, \
                   P::Exit: Deserialize<'de>, P::Lost: Deserialize<'de>, P::Reply: Default"
))]
pub enum Item<P: Parts> {
    /// A launch's child started, with its resources.
    Launched(P::Ticket, P::Launched),
    /// A launch's child could not be started.
    LaunchFailed(P::Ticket),
    /// A child's pipe ended, after every frame the child wrote before its
    /// end: told by the I/O thread, which read it.
    Ended(PeerGeneration),
    /// A closing child's process exited, told by its wait.
    Exited(P::Exit),
    /// A program's run that Core had its shell watch exited, told by its
    /// wait, or was gone as its watch opened, told by the shell at once.
    ProgramExited(ProcessRun),
    /// A closing child whose exit could not be waited for, so Core's
    /// thread ended it: posted by Core's thread to itself, so that the
    /// failed start of the wait reaches the reducer as a stamped hand-off,
    /// which the replay takes as recorded.
    Unwaited(PeerGeneration),
    /// A launched child whose pipe could not join Core's port: its pipe's
    /// end, posted by Core's thread to itself, as at [`Item::Unwaited`].
    Unjoined(PeerGeneration),
    /// A launched child's open pipe was dropped undischarged, a defect: the
    /// child is ended.
    Strayed(PeerGeneration),
    /// What speech reached of an utterance Core said.
    Spoke(SpeechProgress),
    /// Speech's port refused an utterance Core said, which so ended: posted by
    /// Core's thread to itself, since speech never had it.
    Unsaid(UtteranceId),
    /// The answer to Core's ask for its synthesizers: what runs.
    SpeechApplied {
        /// The request it answers.
        request: RequestNumber,
        /// What runs.
        running: RunningSynth,
    },
    /// No synthesizer Core asked for could be started, each with why: Core
    /// ends. Taken between turns, never stepped.
    NoSpeech(Vec<Unstarted>),
    /// The keyboard hook is installed, a fact of Core's readiness, posted
    /// once as it starts.
    Hooked,
    /// A request the control plane forwarded.
    Control(Control<P::Reply>),
    /// A stop event of the guardian's was set, told by its pool wait.
    Stop(Stop),
    /// Another thread of Core's is lost: Core releases its held keys and
    /// ends (ADR 0010, "The guardian"). Taken between turns,
    /// never stepped.
    ReleaseHeldKeys(P::Lost),
    /// The menu's Exit was chosen, posted from the GUI's thread: Verbatim
    /// quits.
    Quit,
    /// The guardian answered a request of Core's about a recording, or cannot.
    Guardian(FromGuardian),
    /// Each rest a recording's stop saves is written or has failed, and Core's
    /// sound file is closed: what that lacks, if anything.
    RestsSaved(Option<ShortLog>),
    /// Core's copying began in this run: posted by Core's thread to itself
    /// behind all that waits, and taking it makes the first checkpoint due.
    RecordingBegun,
    /// Core's own copying ended before Core: posted by Core's thread to itself,
    /// once, so that the recording stops with nobody asking.
    CopyingEnded,
    /// An error was logged on some thread of Core's process, for which the
    /// reducer plays the error sound, as NVDA plays it for a logged error.
    ErrorLogged {
        /// The trace the line was written in.
        line: Option<TraceId>,
    },
}

/// Each kind of item by the thread that posts it.
impl<P: Parts> verbatim_windows_calls::api::HandOff for Item<P> {
    fn route(&self) -> verbatim_windows_calls::api::route::Route {
        match self {
            Self::Spoke(_) | Self::SpeechApplied { .. } | Self::NoSpeech(_) => {
                verbatim_windows_calls::api::route::Route::SpeechToCore
            }
            Self::Hooked => verbatim_windows_calls::api::route::Route::CoreStart,
            Self::Launched(..)
            | Self::LaunchFailed(_)
            | Self::Ended(_)
            | Self::Exited(_)
            | Self::ProgramExited(_)
            | Self::Unwaited(_)
            | Self::Unjoined(_)
            | Self::Strayed(_)
            | Self::Unsaid(_)
            | Self::Control(_)
            | Self::Stop(_)
            | Self::ReleaseHeldKeys(_)
            | Self::Quit
            | Self::Guardian(_)
            | Self::RestsSaved(_)
            | Self::RecordingBegun
            | Self::CopyingEnded
            | Self::ErrorLogged { .. } => verbatim_windows_calls::api::route::Route::CoreInbox,
        }
    }
}

/// A launched child as its item's line holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchedChild {
    /// The child's process id.
    pub pid: verbatim_model::Pid,
    /// What kind of child it is.
    pub kind: ChildKind,
    /// The folder of the recording it was launched to record into, if any.
    pub recording: Option<Utf16>,
}

/// Which of the guardian's stop events was set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stop {
    /// `stop_quit`: Verbatim quits.
    Quit,
    /// `stop_replaced`: a new Verbatim replaces this one.
    Replaced,
}

/// A request the control plane forwarded, as Core's thread takes it; its
/// reply token, `R`, is no content of its hand-off.
#[derive(Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "", deserialize = "R: Default"))]
pub enum Control<R> {
    /// A read of Core's records between two steps.
    Read(Read<R>),
    /// `AwaitIdle`, stepped.
    AwaitIdle {
        /// The harness's numbered key to wait for, if any.
        after: Option<HarnessNumber>,
        /// How long Core waits, on its own clock.
        within: Duration,
        /// Its answer.
        #[serde(skip)]
        reply: R,
    },
    /// `DumpTree`, stepped.
    DumpTree {
        /// Whether each node's location is read.
        locations: bool,
        /// Its answer.
        #[serde(skip)]
        reply: R,
    },
    /// `Quit`, stepped once the keyboard hook is stopped.
    Quit,
    /// `OpenMenu`, taken between turns without stepping, as a click on the
    /// tray icon: the menu is asked to open at the pointer.
    OpenMenu(#[serde(skip)] R),
    /// `DumpRecorder`, taken between turns without stepping: the shell
    /// starts a dump of every section it holds, whose thread answers
    /// (`docs/design/trace.md`, "4. Dumps").
    DumpRecorder(#[serde(skip)] R),
    /// `StartRecording`, taken without stepping.
    StartRecording {
        /// The recording's folder.
        folder: String,
        /// Whether it has a video.
        video: bool,
        /// Its answer.
        #[serde(skip)]
        reply: R,
    },
    /// `StopRecording`, taken without stepping.
    StopRecording(#[serde(skip)] R),
    /// A debug build's `InjectFault` of a fault Core raises, acted in the
    /// turn that takes it, never stepped: its recorded `fault` call, whose
    /// line is written before the act, follows its hand-off line.
    InjectFault(verbatim_windows_calls::api::TestFault),
}

/// A read of Core's records, answered between two steps.
#[derive(Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "", deserialize = "R: Default"))]
pub enum Read<R> {
    /// `Status`.
    Status(#[serde(skip)] R),
    /// `DumpFocus`.
    Focus(#[serde(skip)] R),
    /// `DumpQueue`.
    Queue(#[serde(skip)] R),
}
