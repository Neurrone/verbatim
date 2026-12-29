//! Core's inbox items as the hand-off lines write them: one type, which
//! Core's shell fills with its live parts and the replay with what a line
//! holds of them, so that the form Core writes and the form the replay
//! reads cannot differ.

use std::fmt::Debug;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_config::dialog::{FromDialog, SaveOutcome, WaitingKeep};
use verbatim_core::{ChildKind, HarnessNumber, ReloadOf};
use verbatim_input::FromHook;
use verbatim_model::TraceId;
use verbatim_protocol::peer::{
    NonEmpty, PeerGeneration, ProcessRun, RequestNumber, UndecodedFrame,
};
use verbatim_protocol::speech::FromSpeech;
use verbatim_windows_calls::utf16::Utf16;

use crate::child::FromChild;
use crate::modules::LoadedModules;
use crate::recording::ToRecording;

/// The parts of an item that differ between Core's shell, which holds
/// them live, and the replay, which reads what a line holds of them.
pub trait Parts {
    /// A launch's ticket, written as its generation.
    type Ticket: Debug + Serialize;
    /// The ticket of a read of the built-in modules, never written.
    type ModulesTicket: Debug;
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
                   P::Exit: Deserialize<'de>, P::Lost: Deserialize<'de>, P::Reply: Default, \
                   P::ModulesTicket: Default"
))]
pub enum Item<P: Parts> {
    /// A launch's child started, with its resources.
    Launched(P::Ticket, P::Launched),
    /// A launch's child could not be started.
    LaunchFailed(P::Ticket),
    /// The built-in modules were read again, as a reload asked, or could not be:
    /// posted by the loader's thread.
    ModulesRead {
        /// The read's ticket.
        #[serde(skip)]
        ticket: P::ModulesTicket,
        /// What the disk gave, which is what the line holds, with what it came
        /// to.
        modules: LoadedModules,
    },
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
    /// What the settings dialog says, posted from the GUI's thread.
    Dialog(FromDialog),
    /// The GUI refused the settings dialog or Exit, since a message box is up.
    BlockedByBox,
    /// The saver's word on a write that changes of the settings dialog, or the
    /// command that saves the settings, waited for, posted from its thread.
    Saved {
        /// What waited, all that the write covered.
        keeps: NonEmpty<WaitingKeep>,
        /// What became of the write.
        written: SaveOutcome,
    },
    /// Whether the audio device that Core asked for opened, posted from the mixer's
    /// delivery thread; from Core's own where the mixer could not be asked.
    DeviceOpened {
        /// Core's request.
        request: RequestNumber,
        /// Whether it is the one in use.
        opened: bool,
    },
    /// An error was logged on some thread of Core's process, for which the
    /// reducer plays the error sound, as NVDA plays it for a logged error.
    ErrorLogged {
        /// The trace the line was written in.
        line: Option<TraceId>,
    },
    /// What speech tells, whose line is its own, as the next one's is: no variant
    /// above may have the name of one of theirs, nor may the two share one, since
    /// it could be read back as the first of that name.
    #[serde(untagged)]
    Speech(FromSpeech),
    /// What the recording is told.
    #[serde(untagged)]
    Recording(ToRecording),
}

/// Each kind of item by the thread that posts it.
impl<P: Parts> verbatim_windows_calls::api::HandOff for Item<P> {
    fn route(&self) -> verbatim_windows_calls::api::route::Route {
        match self {
            Self::Speech(_) => verbatim_windows_calls::api::route::Route::SpeechToCore,
            Self::Hooked => verbatim_windows_calls::api::route::Route::CoreStart,
            Self::Launched(..)
            | Self::LaunchFailed(_)
            | Self::ModulesRead { .. }
            | Self::Ended(_)
            | Self::Exited(_)
            | Self::ProgramExited(_)
            | Self::Unwaited(_)
            | Self::Unjoined(_)
            | Self::Strayed(_)
            | Self::Control(_)
            | Self::Stop(_)
            | Self::ReleaseHeldKeys(_)
            | Self::Quit
            | Self::Dialog(_)
            | Self::BlockedByBox
            | Self::Saved { .. }
            | Self::DeviceOpened { .. }
            | Self::ErrorLogged { .. }
            | Self::Recording(_) => verbatim_windows_calls::api::route::Route::CoreInbox,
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
    /// `ReloadRules`, stepped.
    ReloadRules {
        /// Which modules'.
        of: ReloadOf,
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
    /// (`books/dev/src/explanation/design/dumps.md`, "Dumps").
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
