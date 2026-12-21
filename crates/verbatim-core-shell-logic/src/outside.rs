//! What Core's shell reaches outside Core's thread's own work, which is all
//! that differs between the live shell and the replay's: [`Outside`]. The
//! rules over it are [`crate::items`]' alone, so none is written twice.

use verbatim_core_rewrite::{DumpAnswer, Idleness, LaunchTicket, Reply};
use verbatim_model::Pid;
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_windows_calls::api::{Hands, MenuAt, MenuPosted, TestFault};

use crate::inbox::{Parts, Read, Stop};
use crate::serve::{Lost, Steps};
use crate::start::Ignored;
use crate::{ExitRead, Windows};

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

    /// How Core's loop ends here ([`crate::serve::Shell::Exited`]). A miss
    /// is one such end, so no body goes on past one.
    type Exited: From<Self::Miss>;

    /// Windows' answers, and the processes Core ignores.
    fn windows(&mut self) -> (&mut Self::Windows, &Ignored<Self::Process>);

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

    /// The exit of a program's run is taken: its watch ends.
    fn unwatch(&mut self, run: ProcessRun);

    /// Closes the pipe of the child of `generation` and has its exit
    /// awaited. Whatever that posts to Core's inbox, `by` writes.
    fn close(&mut self, generation: PeerGeneration, by: &impl Hands);

    /// Ends the process of the child of `generation`, for `why`.
    fn end_child(&mut self, generation: PeerGeneration, why: EndWhy);

    /// Stops the keyboard hook, so that it tells Core no later key.
    fn stop_keys(&mut self);

    /// The thread of Core's an item says is lost.
    ///
    /// # Errors
    ///
    /// The replay does not follow Core's end as a thread is lost.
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

    /// Says `told`, which nothing of Core's reads back.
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
}

/// A defect of Core's that its shell finds.
#[derive(Debug)]
pub enum Defect {
    /// An exit of a child that is not closing, or whose exit was taken.
    NoClosingChild(PeerGeneration),
}
