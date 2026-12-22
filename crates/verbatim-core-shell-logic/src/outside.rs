//! What Core's shell reaches outside Core's thread's own work, which is all
//! that differs between the live shell and the replay's: [`Outside`]. The
//! rules over it are [`crate::items`]' and [`crate::effects`]' alone, so none
//! is written twice.

use verbatim_core_rewrite::settings::Stack;
use verbatim_core_rewrite::{
    ChildKind, Decision, DumpAnswer, IdleAnswer, Idleness, LaunchTicket, Leaving, Path, Reply,
    Speech, Started, ToChild,
};
use verbatim_input::RaisedGesture;
use verbatim_model::{
    CallerUtteranceId, Earcon, HookForeground, KeySeq, Pid, TraceId, UtteranceId,
};
use verbatim_protocol::peer::end::{ChildEnd, EndWhy};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_windows_calls::api::{
    Hands, Injected, MenuAt, MenuPosted, Sends, ShellApi, Signalled, TestFault, Witnessed,
};
use verbatim_windows_calls::utf16::Utf16;

use crate::inbox::{Parts, Read, Stop};
use crate::serve::{Lost, Steps};
use crate::start::Ignored;
use crate::{ExitRead, RunOpened, Windows};

/// The outside of Core's thread: Windows, the children, the devices and the
/// control plane live, and the recording in the replay. No method has a
/// default, so neither side can leave one out unsaid, and none decides
/// anything the reducer is told: what a body needs back is in its answer.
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

    /// How Core's loop ends here ([`crate::serve::Shell::Exited`]). A miss
    /// is one such end, so no body goes on past one.
    type Exited: From<Self::Miss>;

    /// A step finished, and its effects are not yet applied.
    fn stepped(&mut self);

    /// The view the keyboard hook has, as it was last published; none before
    /// the first.
    fn published(&self) -> Option<HookForeground>;

    /// Gives the keyboard hook `view`, another than it has.
    fn publish(&mut self, view: Option<HookForeground>);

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
    /// Whatever the holding posts to Core's inbox, `by` writes.
    fn adopt(
        &mut self,
        generation: PeerGeneration,
        launched: <Self::Parts as Parts>::Launched,
        by: &impl Hands,
    ) -> Pid;

    /// The process of the closing child of `generation` whose exit has not
    /// been taken; its handle is held until [`Outside::ended`]. None when
    /// no such child is held.
    fn exiting(&self, generation: PeerGeneration) -> Option<Pid>;

    /// The exit of the child of `generation` is taken, its code read as
    /// `read`: what it left is let go.
    fn ended(&mut self, generation: PeerGeneration, pid: Pid, read: ExitRead);

    /// Watches `run` for its exit. Whatever that posts to Core's inbox, `by`
    /// writes.
    fn watch(&mut self, run: ProcessRun, by: &impl Hands);

    /// The exit of a program's run is taken: its watch ends.
    fn unwatch(&mut self, run: ProcessRun);

    /// Closes the pipe of the child of `generation` and has its exit
    /// awaited. Whatever that posts to Core's inbox, `by` writes.
    ///
    /// # Errors
    ///
    /// The child has no open pipe.
    fn close(&mut self, generation: PeerGeneration, by: &impl Hands) -> Result<(), NotOpen>;

    /// Starts a child of `kind`, whose launch answers with `ticket`.
    fn launch(&mut self, ticket: LaunchTicket, kind: ChildKind);

    /// Writes `message` to the child of `generation`, its `send` line by
    /// `by`.
    ///
    /// # Errors
    ///
    /// Nothing was written, and no place of the pipe taken.
    fn write(
        &mut self,
        generation: PeerGeneration,
        message: ToChild,
        by: &impl Sends,
    ) -> Result<(), Unwritten>;

    /// Ends the process of the child of `generation`, for `why`.
    fn end_child(&mut self, generation: PeerGeneration, why: EndWhy);

    /// Hands speech an utterance, with the `path` it took to be said.
    fn say(
        &mut self,
        id: CallerUtteranceId,
        key: KeySeq,
        speech: Speech,
        path: Path,
        by: &impl Hands,
    );

    /// Has speech stop all it says.
    fn stop_speech(&mut self, by: &impl Hands);

    /// Has speech drop each of these utterances it still holds.
    fn drop_speech(&mut self, ids: Vec<UtteranceId>, by: &impl Hands);

    /// Gives `answer` once speech has taken everything said before it.
    fn after_speech(&mut self, answer: IdleAnswer, by: &impl Hands);

    /// Plays `earcon` on `trace`.
    fn play(&mut self, earcon: Earcon, trace: TraceId, by: &impl Hands);

    /// Ends Core, `leaving` as it says, on `trace`: live, with its process.
    fn exit(&mut self, leaving: Leaving, trace: TraceId, by: &impl Hands) -> Self::Exited;

    /// Stops the keyboard hook, so that it tells Core no later key.
    fn stop_keys(&mut self);

    /// The thread of Core's an item says is lost.
    ///
    /// # Errors
    ///
    /// None of either side's: it is the exit's type that the rest share.
    fn lost(&mut self, named: <Self::Parts as Parts>::Lost) -> Result<Lost, Self::Exited>;

    /// Answers a read of `reducer`'s records.
    fn read(&mut self, read: Read<<Self::Parts as Parts>::Reply>, reducer: &impl Steps);

    /// The reducer's token of an `AwaitIdle`'s `reply`.
    fn idle(&mut self, reply: <Self::Parts as Parts>::Reply) -> Reply<Idleness>;

    /// The reducer's token of a `DumpTree`'s `reply`.
    fn tree(&mut self, reply: <Self::Parts as Parts>::Reply) -> Reply<DumpAnswer>;

    /// Answers an `OpenMenu`'s `reply` with what became of the menu's post.
    fn menu_told(&mut self, reply: <Self::Parts as Parts>::Reply, posted: MenuPosted);

    /// Starts the dump a `DumpRecorder` asks for, which answers its `reply`.
    fn dump(&mut self, reply: <Self::Parts as Parts>::Reply);

    /// Acts `fault` on Core's process.
    ///
    /// # Errors
    ///
    /// The recorded fault ended Core.
    fn fault(&mut self, fault: &TestFault) -> Result<(), Self::Exited>;

    /// Says `told`, in the log or to the control plane's subscribers, which
    /// nothing of Core's reads back.
    fn tell(&mut self, told: Told);

    /// A defect of Core's a body found: logged live, a miss in the replay.
    fn defect(&mut self, defect: Defect);
}

/// What Core's shell says of its work.
#[derive(Debug)]
pub enum Told {
    /// The guardian asked Core to stop.
    StopAsked(Stop),
    /// Exit was chosen in Verbatim's menu.
    ExitChosen,
    /// Windows refused the wake of a key the hook put in Core's ring.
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
    /// The profile stack changed.
    Profiles(Stack),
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

/// Why a message to a child was not written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unwritten {
    /// The child has no open pipe.
    NotOpen(NotOpen),
    /// It could not be encoded, with the error's text. The replay encodes
    /// nothing, so it never says so.
    Unencodable(String),
}

/// A defect of Core's that its shell finds.
#[derive(Debug)]
pub enum Defect {
    /// An exit of a child that is not closing, or whose exit was taken.
    NoClosingChild(PeerGeneration),
    /// A close of the pipe of a child with none open.
    NoOpenPipe(PeerGeneration),
    /// A message to a child, not written.
    Unwritten(PeerGeneration, Unwritten),
    /// Blocking work of a kind the shell does not do yet, by its name.
    UnbuiltWork(&'static str),
    /// A chord the reducer pressed, which no command does yet.
    PressedChord,
}
