//! What Core's shell reaches outside Core's thread's own work, which is all
//! that differs between the live shell and the replay's: [`Outside`]. The
//! rules over it are [`crate::items`]' and [`crate::effects`]' alone, so none
//! is written twice.

use verbatim_config::Settings;
use verbatim_core_rewrite::{
    ChildKind, Decision, DumpAnswer, Exit, Idleness, LaunchTicket, Reply, Started, ToChild,
};
use verbatim_input::RaisedGesture;
use verbatim_input::{HookTable, TableGeneration};
use verbatim_model::synth::SynthRequest;
use verbatim_model::{HookForeground, Pid, TraceId, UtteranceId};
use verbatim_protocol::peer::end::{ChildEnd, EndWhy};
use verbatim_protocol::peer::recording::{FromGuardian, ToGuardian};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber};
use verbatim_speech::reducer::Say;
use verbatim_speech::{EventSound, Renderer};
use verbatim_windows_calls::api::{
    Hands, Injected, MenuAt, MenuPosted, Sends, ShellApi, Signalled, TestFault, Witnessed,
};
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::utf16::Utf16;

use crate::act::Acted;
#[cfg(doc)]
use crate::inbox::Item;
use crate::inbox::{Parts, Read, Stop};
use crate::recording::{Answered, Recording};
use crate::serve::{Lost, Steps};
use crate::start::Ignored;
use crate::{ExitRead, RunOpened, Windows};

/// The outside of Core's thread: Windows, the children, the devices and the
/// control plane live, and the recording in the replay. No method has a
/// default, so neither side can leave one out unsaid, and none decides
/// anything the reducer is told: what a body needs back is in its answer. One
/// that a body needs nothing back from gives [`Outside::Judged`], so that the
/// replay's cannot be left empty without saying why.
pub trait Outside {
    /// The parts of an inbox item this side holds.
    type Parts: Parts;

    /// What a read the recording does not answer gives, as
    /// [`Windows::Miss`].
    type Miss;

    /// Its reads of windows and processes.
    type Windows: Windows<Miss = Self::Miss>;

    /// An ignored process as it is held.
    type Process;

    /// Its acts on its process, on the keyboard and on its harness.
    type Acts: ShellApi<Miss = Self::Miss> + Witnessed;

    /// Core's copying of its own log, whose default is none.
    type Copying: Default;

    /// What holds the replay's doing of a method against the recording
    /// ([`Judged`]); live, nothing.
    type Judged;

    /// How Core's loop ends here ([`crate::serve::Shell::Exited`]). A miss
    /// is one such end, so no body goes on past one, and Core's exit another.
    type Exited: From<Self::Miss> + From<Exit>;

    /// A step finished, and its effects are not yet applied.
    fn stepped(&mut self) -> Self::Judged;

    /// The view the keyboard hook has, as it was last published; none before
    /// the first.
    fn published(&self) -> Option<HookForeground>;

    /// Gives the keyboard hook `view`, another than it has.
    fn publish(&mut self, view: Option<HookForeground>, line: Acted) -> Self::Judged;

    /// The generation of the table the keyboard hook decides keys with.
    fn table_generation(&self) -> TableGeneration;

    /// Has the keyboard hook decide keys with `table` from its next one on.
    fn publish_table(&mut self, table: HookTable, line: Acted) -> Self::Judged;

    /// Runs `apply`, which applies one effect, made for `trace` when it is
    /// of one: live, all that it writes shows the trace, and in the replay,
    /// what it told is Core's once it finished.
    ///
    /// # Errors
    ///
    /// As `apply`.
    fn applying(
        &mut self,
        trace: Option<TraceId>,
        apply: impl FnOnce(&mut Self) -> Result<(), Self::Exited>,
    ) -> Result<(), Self::Exited>;

    /// Windows' answers, and the processes Core ignores.
    fn windows(&mut self) -> (&mut Self::Windows, &Ignored<Self::Process>);

    /// Its recorded acts.
    fn acts(&mut self) -> &mut Self::Acts;

    /// The name of the event Core sets once it is ready, when its harness
    /// named one.
    fn ready_event(&self) -> Option<Utf16>;

    /// Asks the GUI to pop Verbatim's menu, as `at` says.
    ///
    /// # Errors
    ///
    /// The recording holds no such post.
    fn show_menu(&mut self, at: MenuAt) -> Result<MenuPosted, Self::Miss>;

    /// The ticket of the launch an item names.
    ///
    /// # Errors
    ///
    /// Core never asked that launch.
    fn ticket(
        &mut self,
        named: <Self::Parts as Parts>::Ticket,
    ) -> Result<LaunchTicket, Self::Exited>;

    /// Where a launched child's open pipe says it was dropped undischarged,
    /// a defect of Core's.
    fn stray(&self) -> impl Fn(PeerGeneration) + Send + Sync + 'static;

    /// Holds what a launch of `generation` started, and gives its process.
    /// With it, the folder of the recording it was launched to record into.
    /// Whatever the holding posts to Core's inbox, `by` writes.
    fn adopt(
        &mut self,
        generation: PeerGeneration,
        launched: <Self::Parts as Parts>::Launched,
        by: &impl Hands,
    ) -> (Pid, Option<Utf16>);

    /// The process of the closing child of `generation` whose exit has not
    /// been taken; its handle is held until [`Outside::ended`]. None when
    /// no such child is held.
    fn exiting(&self, generation: PeerGeneration) -> Option<Pid>;

    /// The exit of the child of `generation` is taken, its code read as
    /// `read`: what it left is let go.
    fn ended(&mut self, generation: PeerGeneration, pid: Pid, read: ExitRead) -> Self::Judged;

    /// Watches `run` for its exit. Whatever that posts to Core's inbox, `by`
    /// writes.
    fn watch(&mut self, run: ProcessRun, line: Acted, by: &impl Hands) -> Self::Judged;

    /// The exit of a program's run is taken: its watch ends.
    fn unwatch(&mut self, run: ProcessRun, line: Acted) -> Self::Judged;

    /// Closes the pipe of the child of `generation` and has its exit
    /// awaited. Whatever that posts to Core's inbox, `by` writes.
    ///
    /// # Errors
    ///
    /// The child has no open pipe.
    fn close(
        &mut self,
        generation: PeerGeneration,
        line: Acted,
        by: &impl Hands,
    ) -> Result<Self::Judged, NotOpen>;

    /// Starts a child of `kind`, whose launch answers with `ticket`.
    fn launch(&mut self, ticket: LaunchTicket, kind: ChildKind, line: Acted) -> Self::Judged;

    /// Writes `message`, whose frame's body is `body`, to the child of
    /// `generation`, its `send` line by `by`.
    ///
    /// # Errors
    ///
    /// The child has no open pipe: nothing was written, and no place of the
    /// pipe taken.
    fn write(
        &mut self,
        generation: PeerGeneration,
        message: ToChild,
        body: &Body,
        by: &impl Sends,
    ) -> Result<Self::Judged, NotOpen>;

    /// Ends the process of the child of `generation`, for `why`.
    fn end_child(&mut self, generation: PeerGeneration, why: EndWhy, line: Acted) -> Self::Judged;

    /// Hands `settings`, the whole settings file, to the thread that writes it.
    fn save(&mut self, settings: Settings, line: Acted) -> Self::Judged;

    /// What renders all that Core says and plays.
    fn renderer(&mut self) -> &mut Renderer;

    /// Posts the control plane the speech frame of `said`, and hands it to
    /// speech: what is posted to the plane after this, by any thread that
    /// follows it, is behind the frame.
    fn say(&mut self, said: Say, by: &impl Hands) -> Self::Judged;

    /// Has speech stop all it says.
    fn stop_speech(&mut self, by: &impl Hands) -> Self::Judged;

    /// Has speech drop each of these utterances it still holds.
    fn drop_speech(&mut self, ids: Vec<UtteranceId>, by: &impl Hands) -> Self::Judged;

    /// Has speech run the synthesizer and the settings `asked`, its answer
    /// naming `request`.
    fn apply_speech(
        &mut self,
        request: RequestNumber,
        asked: SynthRequest,
        by: &impl Hands,
    ) -> Self::Judged;

    /// Plays an event's sound, whose line is written.
    fn play(&mut self, sound: EventSound) -> Self::Judged;

    /// Stops the keyboard hook, so that it tells Core no later key.
    fn stop_keys(&mut self, line: Acted) -> Self::Judged;

    /// The thread of Core's an item says is lost.
    ///
    /// # Errors
    ///
    /// None of either side's: it is the exit's type that the rest share.
    fn lost(&mut self, named: <Self::Parts as Parts>::Lost) -> Result<Lost, Self::Exited>;

    /// Answers a read of `reducer`'s records.
    fn read(
        &mut self,
        read: Read<<Self::Parts as Parts>::Reply>,
        reducer: &impl Steps,
    ) -> Self::Judged;

    /// The reducer's token of an `AwaitIdle`'s `reply`.
    fn idle(&mut self, reply: <Self::Parts as Parts>::Reply) -> Reply<Idleness>;

    /// The reducer's token of a `DumpTree`'s `reply`.
    fn tree(&mut self, reply: <Self::Parts as Parts>::Reply) -> Reply<DumpAnswer>;

    /// Answers an `OpenMenu`'s `reply` with what became of the menu's post.
    fn menu_told(
        &mut self,
        reply: <Self::Parts as Parts>::Reply,
        posted: MenuPosted,
    ) -> Self::Judged;

    /// Starts the dump a `DumpRecorder` asks for, which answers its `reply`.
    fn dump(&mut self, reply: <Self::Parts as Parts>::Reply) -> Self::Judged;

    /// Whether Core records.
    fn recording(&mut self) -> &mut Recording<Self::Copying, <Self::Parts as Parts>::Reply>;

    /// The readers whose pipes are open, in the order of their generations.
    fn open_readers(&self) -> Vec<PeerGeneration>;

    /// Asks the guardian, whose answer comes as [`Item::Guardian`], whatever
    /// fails.
    fn ask_guardian(&mut self, request: ToGuardian) -> Self::Judged;

    /// Begins copying Core's own log into the recording in `folder`: `by`
    /// posts [`Item::RecordingBegun`] first.
    fn begin_copying(&mut self, folder: &Utf16, by: &impl Hands) -> (Self::Copying, Self::Judged);

    /// Records what Core plays from now on to its sound file in `folder`, for the
    /// recording's video.
    fn record_sound(&mut self, folder: &Utf16) -> Self::Judged;

    /// Saves, away from Core's thread, the rest of Core's log, whose `copying`
    /// ends there and then, and of each reader's, ending each, and closes Core's
    /// sound file, if it writes one; [`Item::RestsSaved`] comes then, whatever
    /// fails.
    fn save_rests(&mut self, folder: &Utf16, copying: Self::Copying) -> Self::Judged;

    /// Answers a request about a recording; one that no client stopped, which
    /// ended early or at a quit, is only logged.
    fn recording_told(
        &mut self,
        reply: Option<<Self::Parts as Parts>::Reply>,
        answer: Answered,
    ) -> Self::Judged;

    /// Acts `fault` on Core's process.
    ///
    /// # Errors
    ///
    /// The recorded fault ended Core.
    fn fault(&mut self, fault: &TestFault) -> Result<(), Self::Exited>;

    /// Says `told`, in the log or to the control plane's subscribers, which
    /// nothing of Core's reads back.
    fn tell(&mut self, told: Told) -> Self::Judged;

    /// A defect of Core's a body found: logged live, a miss in the replay.
    fn defect(&mut self, defect: Defect) -> Self::Judged;
}

/// What holds the replay's doing of a method of [`Outside`] against the
/// recording.
#[derive(Debug)]
pub enum Judged {
    /// The line written just before it, which the replay has matched.
    ByItsLine(Acted),
    /// The method itself: against its line, by a miss, or by what it keeps for
    /// the end.
    Here,
    /// Nothing: a replay that does otherwise passes, whether or not a user would
    /// notice.
    Not(Why),
}

/// Why nothing holds what a method of [`Outside`] did against the recording, each
/// with what a replay does not notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It lets go of a child whose recorded exit was just taken. The read of its
    /// code is held as a call ([`Windows::exit_code`]).
    ///
    /// Not noticed: what is logged of the exit, or that nothing is, and whether a
    /// dump and the call stacks of a reader that crashed are made.
    LetsGo,
    /// It answers a client of the control plane, or makes the dump one asked for.
    /// The replay has no client. The post of the menu that an `OpenMenu` asks for is
    /// held as a call ([`Outside::show_menu`]).
    ///
    /// Not noticed: a client told something else, or nothing, and a dump not made.
    AnswersAClient,
    /// It asks for, writes or ends a recording, of which a replay makes no files.
    /// What a client asked, with its level and folder, and what the guardian answered
    /// are items of Core's inbox, so their lines show both. What Core tells its
    /// readers of one is held as messages ([`Outside::write`]), and what it says as
    /// utterances ([`Outside::say`]). A scenario's recording, made from Core's launch
    /// to its end, holds no such asking; the trace a dump holds may.
    ///
    /// Not noticed: the guardian asked for another level or folder, or never asked,
    /// and a log or a sound file that is not copied, not saved or not closed.
    MakesTheRecording,
    /// It writes the log or tells the control plane's subscribers. What it tells of
    /// a call, as of keys sent, the menu, a program opened and the ready event, is
    /// held where the call is made.
    ///
    /// Not noticed: a line or a frame that is missing, added or says something else;
    /// a decision of the reducer's that changes nothing Core does, unless it is a
    /// defect Core found in itself (`Defect::found_by_core`); and a gesture. An error
    /// this build logs, or no longer logs, changes no sound here either, since the
    /// replay plays that sound where the recorded run logged one
    /// ([`Item::ErrorLogged`]).
    Logs,
}

/// What Core's shell says of its work.
#[derive(Debug)]
pub enum Told {
    /// The guardian asked Core to stop.
    StopAsked(Stop),
    /// Exit was chosen in Verbatim's menu.
    ExitChosen,
    /// Windows refused the post of a key of the hook's to Core, which went later.
    WakeRefused {
        /// Windows' error code, when it gave one.
        os_error: Option<i32>,
    },
    /// A decision of the reducer's.
    Decided(Decision),
    /// A gesture the user made.
    Gesture(RaisedGesture),
    /// The outpost of this program exited, and Core has handled its end.
    OutpostEnded(ProcessRun, ChildEnd),
    /// An entry's job starts running.
    Started(Started),
    /// What the opening of a program for the outpost of this generation
    /// came to.
    Opened(PeerGeneration, ProcessRun, RunOpened),
    /// Core is ready.
    Ready,
    /// The harness's ready event of this name was set, or could not be.
    ReadySet(Utf16, Signalled),
    /// What became of the menu a command asked for.
    MenuShown(MenuPosted),
    /// What Windows took of the keys sent.
    KeysSent(Injected),
    /// What Windows took of the keys released at Core's exit.
    KeysReleased {
        /// How many keys the reducer named.
        named: usize,
        /// What Windows took of those still down.
        released: Injected,
    },
}

/// A child has no open pipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotOpen;

/// A defect of Core's that its shell finds.
#[derive(Debug)]
pub enum Defect {
    /// An exit of a child that is not closing, or whose exit was taken.
    NoClosingChild(PeerGeneration),
    /// A close of the pipe of a child with none open.
    NoOpenPipe(PeerGeneration),
    /// A message to a child with no open pipe.
    Unwritten(PeerGeneration),
    /// A message to a child that could not be encoded, with the error's text.
    Unencodable(PeerGeneration, String),
    /// Blocking work of a kind the shell does not do yet, by its name.
    UnbuiltWork(&'static str),
    /// An answer of the guardian's that Core asked nothing for.
    UnaskedAnswer(FromGuardian),
    /// Rests saved for no stop.
    UnaskedRests,
    /// A chord the reducer pressed, which no command does yet.
    PressedChord,
}
