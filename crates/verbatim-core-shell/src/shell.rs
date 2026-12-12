//! Core's shell as Core's thread runs it (`docs/design/protocol.md`,
//! change 1): one completion port, whose inbox brings what the I/O thread
//! read, each launch's answer and each exit, and whose completions are the
//! children's writes; the resource table, which only this thread writes;
//! and the effects the reducer gives, applied in order.
//!
//! The shell I/O thread, started with it at `Highest` priority, reads every
//! child's message pipe (`verbatim_live::core_shell::door::link::ReadSet`), decodes each
//! frame once, as its child's pair's message, and posts it and each pipe's
//! end to Core's inbox. Core's thread writes every pipe itself, through each
//! child's `PipeWriter`.
//!
//! The keyboard hook's thread ([`crate::keys`]) puts each key Core takes
//! something from in Core's ring, which wakes Core's port, and today's
//! speech pipeline ([`crate::speech`]) carries out Core's speech effects
//! and tells Core's inbox what speech reached.
//!
//! The control plane's thread (`verbatim_control::plane`) serves the
//! control pipe, and posts each request it forwards to Core's inbox
//! ([`crate::control`]); Core's thread answers through each request's
//! token, which posts to the plane, and posts it the frames it broadcasts.

use std::convert::Infallible;
use std::num::NonZeroU32;
use std::os::windows::io::OwnedHandle;
use std::sync::Arc;
use std::time::{Duration, Instant};
use verbatim_core_shell_logic::{ExitRead, RunOpened, inbox};
use verbatim_recording::ids::{Dir, LogId, PipeId, Places, ReaderRole};
use verbatim_recording::recorder::{Recorder, Stamped};
use verbatim_windows_calls::api::{ClockApi, Recorded};

use verbatim_live::core_shell::door::guardian::{
    ExitingSignal, GuardianLink, StampReader, StampWriter, Started, Stops,
};
use verbatim_protocol::peer::end::CoreEnd;

use verbatim_control::plane::{Broadcast, ControlPlane, CoreSink, Finished, PlaneInbox, Responder};
use verbatim_control::protocol::Program;
use verbatim_core_rewrite::{
    ChildKind, ControlInput, Effect, HarnessNumber, IdleAnswer, Input, LaunchTicket, Leaving,
    Reducer, ToChild, Wake, Work, WorkAnswered,
};
use verbatim_gui::MenuHandle;
use verbatim_windows_calls::api::{Held, MenuApi, MenuAt, MenuEnded, MenuPosted};

use crate::menu::{Gui, GuiEnding};
use crate::windows::IgnoredProcesses;
use verbatim_input::FromHook;
use verbatim_input_windows::{InputHook, KeyRecords, LastKey};
use verbatim_live::core_shell::door::launch::Kept;
use verbatim_live::core_shell::door::link::Completion;
use verbatim_live::core_shell::door::link::port_queue;
use verbatim_live::core_shell::door::link::{
    Arrived, Decode, Inbox, PipeWriter, ReadControl, ReadSet, RingTaker, RootPort, SleepTimer,
    Slept, Unposted, Unsent, Woke, decode, encode,
};
use verbatim_live::core_shell::door::process::end_without_detach;
use verbatim_live::core_shell::door::run::report_error;
use verbatim_live::core_shell::door::run::{ThreadPriority, prioritize_role};
use verbatim_model::{DEFECT_TARGET, Earcon, Pid, ReaderSettings};
use verbatim_protocol::peer::end::{ChildEnd, ENDED_BY_CORE};
use verbatim_protocol::peer::{FromListener, FromOutpost, PeerGeneration, ProcessRun, Time};

use verbatim_live::core_shell::door::process::{ExitWait, Exiting, RunState, run_state};

use crate::control::{Control, answer_open_menu, dump_reply, idle_reply};
use crate::harness::{Acts, Fault, ReadyEvent};
use crate::keys::{KeysStart, RING_KEYS};
use crate::latency::Ledger;
use crate::launch::{Launcher, Resources};
use crate::speech::{Speech, SpeechEffect, SpeechStart};
use crate::table::{Closed, Settles, Table};
use crate::windows::Windows;
use crate::{Ended, Lost, Taken};

/// The priority of the threads that move messages: Core's thread and the
/// shell I/O thread (`verbatim_process::scheduling`; Dickson, 2026-10-08
/// and 2026-11-14).
pub const PRIORITY: ThreadPriority = ThreadPriority::Highest;

/// A child's message, of its pair's, written in a recording as the pair
/// writes it.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum FromChild {
    /// The listener's.
    Listener(FromListener),
    /// An outpost's, in either of its states.
    Outpost(FromOutpost),
}

impl FromChild {
    /// How a child of `kind` has its frames decoded, as its pair's, on the
    /// I/O thread as each is read (`docs/design/protocol.md`, change 16).
    fn decode(kind: ChildKind) -> Decode<Self> {
        match kind {
            ChildKind::Listener => |parts| decode(parts).map(Self::Listener),
            ChildKind::Outpost => |parts| decode(parts).map(Self::Outpost),
        }
    }

    /// The reducer's input of it, from `generation`.
    fn input(self, generation: PeerGeneration) -> Input {
        match self {
            Self::Listener(message) => Input::Listener(generation, message),
            Self::Outpost(message) => Input::Outpost(generation, message),
        }
    }
}

/// What other threads send Core's thread, with its live parts. Each but
/// `Arrived` crosses stamped by the `send` line its sender writes, which
/// Core's `take` names (`docs/design/recording.md`, section 3.3); a
/// message the I/O thread read is stamped by its `receive` line instead.
/// Its form is the one the replay reads ([`inbox::Item`]).
pub type Item = inbox::Item<Live>;

/// The live parts of Core's inbox items.
#[derive(Debug)]
pub enum Live {}

impl inbox::Parts for Live {
    type Arrived = Arrived<FromChild>;
    type Ticket = LaunchTicket;
    type Launched = Resources;
    type Exit = Exit;
    type Lost = Lost;
    type Reply = Responder;
}

pub use inbox::Stop;

/// A closing child's exit, as its exit wait posts it: only the close that
/// starts the wait makes one, so no other path tells an exit.
#[derive(serde::Serialize, Clone, Debug)]
pub struct Exit(PeerGeneration);

/// What arrives in Core's inbox: an item to take, or the end of the shell
/// I/O thread.
#[derive(Debug)]
pub enum ToCore {
    /// An item Core's thread takes in turn, stamped.
    Item(Stamped<Item>),
    /// What the I/O thread read, stamped by its `receive` line.
    Arrived(Arrived<FromChild>),
    /// The shell I/O thread's wait failed, and nothing reads the children's
    /// pipes: Core's wait fails with it, so that both failed waits end the
    /// process on one path (`docs/design/guardian.md`).
    IoFailed(std::io::Error),
    /// The control plane's wait failed, and nothing serves the control
    /// pipe: Core's wait fails with it, as at the I/O thread's.
    PlaneFailed(std::io::Error),
}

/// Core's inbox with the process's recorder, which writes each item's
/// `send` line on the sending thread and stamps it, so that no item is
/// posted unrecorded and no sender reads a process-wide recorder
/// (`docs/design/recording.md`, "How the compiler enforces it").
#[derive(Clone, Debug)]
pub struct CoreInbox {
    inbox: Inbox<ToCore>,
    recorder: &'static Recorder,
}

impl CoreInbox {
    /// Posts to `inbox`, writing through `recorder`.
    #[must_use]
    pub fn new(inbox: Inbox<ToCore>, recorder: &'static Recorder) -> Self {
        Self { inbox, recorder }
    }

    /// Sends `item`, written in a `send` line on this thread and stamped
    /// by it; an arrival is stamped already, by its `receive` line.
    ///
    /// # Errors
    ///
    /// As [`Inbox::send`].
    pub fn send(&self, item: Item) -> Result<(), Unposted<ToCore>> {
        self.inbox.send(match item {
            Item::Arrived(arrived) => ToCore::Arrived(arrived),
            item @ (Item::Launched(..)
            | Item::LaunchFailed(_)
            | Item::Exited(_)
            | Item::ProgramExited(_)
            | Item::Unwaited(_)
            | Item::Unjoined(_)
            | Item::Strayed(_)
            | Item::Spoke(_)
            | Item::Hooked
            | Item::Control(_)
            | Item::Stop(_)
            | Item::ReleaseHeldKeys(_)
            | Item::Quit
            | Item::ErrorLogged) => ToCore::Item(self.recorder.send(item)),
        })
    }

    /// The inbox itself, for what is not an item: an arrival's reader and
    /// a failed wait.
    #[must_use]
    pub fn inbox(&self) -> &Inbox<ToCore> {
        &self.inbox
    }

    /// The process's recorder.
    #[must_use]
    pub fn recorder(&self) -> &'static Recorder {
        self.recorder
    }
}

impl From<Arrived<FromChild>> for ToCore {
    fn from(arrived: Arrived<FromChild>) -> Self {
        Self::Arrived(arrived)
    }
}

/// What a wait of Core's thread brought, taken in turn.
#[derive(Debug)]
pub struct Woken(Waking);

/// What a wait brought.
#[derive(Debug)]
enum Waking {
    /// An item of the inbox.
    Item(Item),
    /// A write's completion.
    Io(Completion),
    /// What the keyboard hook told, in the order it decided keys.
    Hooked(FromHook),
    /// The wake asked for is due.
    Due,
    /// The sleep's timer went off, its wake due.
    Slept,
}

/// A child's writer, as its entry holds it.
#[derive(Debug)]
enum Writer {
    /// Its pipe, on Core's port, with the places of Core's messages on it
    /// while Core records.
    Pipe(PipeWriter, Option<Places>),
    /// No pipe to write: its end could not join Core's port, and the
    /// child's pipe was taken as ended, or a write to it failed, and its
    /// failed writer, which holds no write, was dropped. Each later
    /// message is dropped, since the child's end reaches the reducer by its
    /// pipe's read end.
    Broken,
}

impl Settles for Writer {
    fn close(&mut self) {
        match self {
            Self::Pipe(writer, _) => writer.close(),
            Self::Broken => {}
        }
    }

    fn settled(&self) -> bool {
        match self {
            Self::Pipe(writer, _) => writer.state().ended(),
            Self::Broken => true,
        }
    }
}

/// The places of each direction of the pipe of the child of `generation`,
/// a `kind` with process `pid`, Core's own then the child's, while Core
/// records (`docs/design/recording.md`, section 3.12).
fn pipe_places(
    recorder: &Recorder,
    kind: ChildKind,
    pid: u32,
    generation: PeerGeneration,
) -> Option<(Places, Places)> {
    let core = recorder.id()?.generation()?;
    let Some(pid) = NonZeroU32::new(pid) else {
        tracing::error!(target: DEFECT_TARGET, ?generation, "a launched child has process id 0");
        return None;
    };
    let child = LogId::Reader {
        role: match kind {
            ChildKind::Listener => ReaderRole::Listener,
            ChildKind::Outpost => ReaderRole::Outpost,
        },
        pid,
        generation: core,
        peer: generation.0.0,
    };
    let place = |dir| Places::new(PipeId { child, dir });
    Some((place(Dir::ToChild), place(Dir::ToCore)))
}

/// Writes `frame` to a child's writer. A write that fails leaves it
/// `Broken`, so that no message is given to a failed writer, which would
/// take it for a defect of Core's.
fn write(recorder: &Recorder, writer: &mut Writer, generation: PeerGeneration, frame: Vec<u8>) {
    let Writer::Pipe(pipe, places) = writer else {
        return;
    };
    if let Some(places) = places {
        recorder.pipe_send(places.next_place());
    }
    match pipe.send(frame) {
        // `Ended` is logged as a defect by the writer: the table gives no
        // closed writer.
        Ok(()) | Err(Unsent::Ended) => {}
        // The pipe's end, read by the I/O thread, is the one path by
        // which the child's end reaches the reducer.
        Err(Unsent::Failed(error)) => {
            tracing::debug!(?generation, %error, "a write to a child failed");
            *writer = Writer::Broken;
        }
    }
}

/// What Core's reducer starts from: the `[reader]` settings, Core's own
/// process and the recording's announcement. It is a hand-off like any
/// other, written in a `send` line by the thread that builds Core's start
/// and named by Core's thread's `take` before the reducer's first step
/// (`docs/design/recording.md`, section 3.5).
#[derive(Debug, serde::Serialize)]
pub struct Reducing {
    /// The `[reader]` settings.
    settings: ReaderSettings,
    /// Core's own process, whose outpost the reducer opens.
    own: ProcessRun,
    /// The words the recording's level is announced with, owed to the
    /// first focus, or none when the generation records nothing.
    announcement: Option<verbatim_model::Message>,
}

impl Reducing {
    /// What the reducer starts from, `settings`, `own` and
    /// `announcement`, given to Core's thread through a `send` line.
    #[must_use]
    pub fn send(
        recorder: &Recorder,
        settings: ReaderSettings,
        own: ProcessRun,
        announcement: Option<verbatim_model::Message>,
    ) -> Stamped<Self> {
        recorder.send(Self {
            settings,
            own,
            announcement,
        })
    }
}

/// Everything Core's run takes at its start, by value.
#[derive(Debug)]
pub struct Start {
    /// What the reducer starts from, stamped by its `send` line.
    reducing: Stamped<Reducing>,
    /// What each launch is given.
    launcher: Launcher,
    /// The processes Verbatim ignores, held open.
    ignored: IgnoredProcesses,
    /// The keyboard hook's settings.
    keys: KeysStart,
    /// Speech's settings.
    speech: SpeechStart,
    /// The event set at readiness.
    ready: ReadyEvent,
    /// The handle on the GUI, which the main thread runs.
    menu: MenuHandle,
    /// Core's side of its guardian's link.
    link: GuardianLink,
    /// The control pipe Core serves.
    pipe: String,
    /// A test's fault, injected at the first wait.
    fault: Fault,
    /// The process's recorder, as `verbatim_live::Live::start` handed it.
    recorder: &'static Recorder,
}

impl Start {
    /// What Core's run takes: the `[reader]` settings, what each launch is
    /// given, the processes Verbatim ignores, Core's own process, what the
    /// keyboard hook and speech start with, the event set at readiness, the
    /// handle on the GUI, Core's side of its guardian's link, the control
    /// pipe it serves, a test's fault and the process's recorder. The
    /// reducer's part is written in a `send` line here, on the thread that
    /// builds it.
    #[must_use]
    pub fn new(
        recorder: &'static Recorder,
        settings: ReaderSettings,
        launcher: Launcher,
        ignored: IgnoredProcesses,
        own: ProcessRun,
        (keys, speech, ready, menu): (KeysStart, SpeechStart, ReadyEvent, MenuHandle),
        (link, pipe, fault): (GuardianLink, String, Fault),
    ) -> Self {
        let reducing = Reducing::send(recorder, settings, own, launcher.announcement());
        Self {
            reducing,
            launcher,
            ignored,
            keys,
            speech,
            ready,
            menu,
            link,
            pipe,
            fault,
            recorder,
        }
    }
}

/// Why Core's shell could not start.
#[derive(Debug)]
pub enum Unstarted {
    /// The control pipe is held by another process, or could not be made.
    ControlPipe(std::io::Error),
    /// A port, a thread or a device could not start.
    Other(std::io::Error),
}

impl From<std::io::Error> for Unstarted {
    fn from(error: std::io::Error) -> Self {
        Self::Other(error)
    }
}

impl std::fmt::Display for Unstarted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ControlPipe(error) => write!(formatter, "the control pipe: {error}"),
            Self::Other(error) => error.fmt(formatter),
        }
    }
}

/// A control pipe's name for a shell started in a test: this process's,
/// and the test's, by the id of the thread the test harness runs it on.
#[cfg(test)]
pub(crate) fn test_pipe() -> String {
    format!(
        r"\\.\pipe\verbatim-core-shell-test-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    )
}

/// What Core's shell writes for its guardian: the busy stamp of Core's
/// thread, and the exiting event (`docs/design/guardian.md`, sections 2.1
/// and 6).
#[derive(Debug)]
pub struct Watched {
    stamp: StampWriter,
    exiting: ExitTold,
}

/// Who Core's exit is told to.
#[derive(Debug)]
enum ExitTold {
    /// The guardian, through its event.
    Guardian(ExitingSignal),
    /// No one: a shell tested with no guardian.
    Unwatched,
}

impl Watched {
    /// The guardian's: its stamp and its exiting event.
    #[must_use]
    pub const fn by_guardian(stamp: StampWriter, exiting: ExitingSignal) -> Self {
        Self {
            stamp,
            exiting: ExitTold::Guardian(exiting),
        }
    }

    /// No guardian's, for a shell tested alone, with a reader of its stamp.
    #[must_use]
    pub fn unwatched() -> (Self, StampReader) {
        let (stamp, reader) = StampWriter::private();
        (
            Self {
                stamp,
                exiting: ExitTold::Unwatched,
            },
            reader,
        )
    }
}

/// How long Core waits at its exit for the control plane to write what was
/// posted to it.
const PLANE_FINISH: Duration = Duration::from_secs(1);

/// How long Core waits at its exit, from the exit's start: for the exit
/// sound and its readers' exits, until the one deadline the exit computes,
/// and for the GUI's end, which the GUI bounds by this limit from its own
/// asking, made at the exit's start, since the bound is a recorded call's
/// argument. The old app's bound for the exit sound, inside the guardian's
/// 15-second exiting limit.
pub const EXIT_LIMIT: Duration = Duration::from_secs(2);

/// Whether the exit sound was heard to its end by the exit's deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Heard {
    /// It was.
    Heard,
    /// The deadline came first: a stalled device, or a lane that refused it.
    NotHeard,
}

/// The keyboard hook and speech, as Core's shell holds them: [`Attached`]
/// in Verbatim, and none in a test of the shell's other work.
pub trait Devices {
    /// An end asked of the GUI, which its wait takes.
    type MenuEnding;

    /// Carries out one of Core's speech effects.
    fn speak(&self, effect: SpeechEffect);

    /// What the hook told, when `completion` is its ring's wake; `None`
    /// for any other completion.
    fn keys(&mut self, completion: &Completion) -> Option<Vec<FromHook>>;

    /// Gives `answer` once speech has taken everything said before it.
    fn after_speech(&self, answer: IdleAnswer);

    /// Stops the keyboard hook, at a quit, so that no key joins Core's key
    /// line after it; the keys already in Core's ring are still taken.
    fn stop_keys(&mut self);

    /// Plays `earcon` outside any utterance, as the theme gives it: the
    /// start sound as Core starts, the error sound for an error logged.
    fn play(&mut self, earcon: Earcon);

    /// Plays the exit sound and waits until it has been heard, or `until`.
    fn farewell(&mut self, until: Instant) -> Heard;

    /// Asks the GUI to pop Verbatim's menu, as `at` says.
    fn show_menu(&mut self, at: MenuAt) -> MenuPosted;

    /// Asks the GUI to end, its end to be waited for up to `within` by
    /// [`Devices::menu_ended`], which takes the end this gives.
    fn end_menu(&mut self, within: Duration) -> Self::MenuEnding;

    /// Waits for the GUI's end `ending`, until its bound.
    fn menu_ended(&mut self, ending: Self::MenuEnding) -> MenuEnded;
}

/// The GUI's menu calls, each recorded: a shell's devices hold one.
#[derive(Debug)]
struct Menu(Recorded<Gui>);

impl Menu {
    /// The GUI behind `menu`, its calls recorded to `recorder`.
    fn new(menu: MenuHandle, recorder: &'static Recorder) -> Self {
        Self(Recorded::new(Gui::new(menu), recorder))
    }

    fn show(&mut self, at: MenuAt) -> MenuPosted {
        let result = self.0.show(&at);
        match result {
            Ok(answer) => answer,
            Err(never) => match never {},
        }
    }

    fn end(&mut self, within: Duration) -> MenuEnding {
        let result = self.0.end(&within);
        match result {
            Ok(ending) => MenuEnding(ending),
            Err(never) => match never {},
        }
    }

    /// Waits for `ending`, which is let go once waited for.
    fn ended(&mut self, ending: MenuEnding) -> MenuEnded {
        let MenuEnding(held) = ending;
        let result = self.0.ended(&held);
        // Its `release` line follows the wait's answer.
        drop(held);
        match result {
            Ok(answer) => answer,
            Err(never) => match never {},
        }
    }
}

/// An end asked of the GUI through a shell's [`Menu`], recorded as an
/// object of its own, which the wait takes.
#[derive(Debug)]
pub struct MenuEnding(Held<GuiEnding>);

/// The keyboard hook and today's speech pipeline, started with Core's
/// shell and held for the process's life.
pub struct Attached {
    /// Where the keyboard hook's keys wait for Core's thread, each stamped
    /// by its key and its place among that key's posts.
    keys: RingTaker<Stamped<FromHook>>,
    hook: Hook,
    speech: Speech,
    /// The GUI, which the main thread runs.
    menu: Menu,
    /// The process's recorder, which writes each key's `take`.
    recorder: &'static Recorder,
}

/// The keyboard hook, installed until a quit stops it.
enum Hook {
    /// Held for its drop, which unhooks it and joins its thread, with the
    /// ring of its key records while the run is recorded.
    Installed {
        held: InputHook,
        records: Option<KeyRecords>,
    },
    Stopped,
}

impl Hook {
    /// Writes the key records the hook has pushed.
    fn drain(&mut self) {
        if let Self::Installed {
            records: Some(records),
            ..
        } = self
        {
            records.drain();
        }
    }

    /// Unhooks, joining the hook's thread, then writes the key records it
    /// pushed before it ended.
    fn stop(&mut self) {
        if let Self::Installed { held, records } = std::mem::replace(self, Self::Stopped) {
            match records {
                Some(mut records) => held.stop_recorded(&mut records),
                None => drop(held),
            }
        }
    }
}

impl Drop for Attached {
    fn drop(&mut self) {
        self.hook.stop();
    }
}

impl std::fmt::Debug for Attached {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Attached")
    }
}

impl Attached {
    /// Starts speech, telling Core's inbox `core` what it reaches and
    /// reporting it to the control plane's `plane`, then installs the
    /// keyboard hook, whose ring wakes `port`: speech first, so that the
    /// hook's first cut has a queue. It holds `menu`, the GUI's handle.
    ///
    /// # Errors
    ///
    /// The error of a port that could not be made, of speech that could
    /// not start or of a hook that could not be installed.
    pub fn start(
        (keys, speech, menu): (KeysStart, SpeechStart, MenuHandle),
        port: &mut RootPort<ToCore>,
        (core, plane): (&CoreInbox, &PlaneInbox),
    ) -> std::io::Result<Self> {
        let (cuts, queue) = port_queue()?;
        let last_key = Arc::new(LastKey::new());
        let ledger = Arc::new(Ledger::new(Arc::clone(&last_key)));
        let speech = Speech::start(
            speech,
            (cuts.clone(), queue),
            (core.clone(), plane.clone()),
            ledger,
        )?;
        let (ring, taker) = port.ring(RING_KEYS)?;
        let (hook, records) = crate::keys::start(keys, ring, cuts, last_key, core.recorder())?;
        // Taken at Core's first wait, after its first `Time`.
        core.send(Item::Hooked).map_err(|unposted| {
            std::io::Error::other(format!(
                "Core could not be told its hook is installed: {unposted:?}"
            ))
        })?;
        Ok(Self {
            keys: taker,
            hook: Hook::Installed {
                held: hook,
                records,
            },
            speech,
            menu: Menu::new(menu, core.recorder()),
            recorder: core.recorder(),
        })
    }
}

impl Devices for Attached {
    type MenuEnding = MenuEnding;

    fn speak(&self, effect: SpeechEffect) {
        self.speech.apply(effect);
    }

    fn keys(&mut self, completion: &Completion) -> Option<Vec<FromHook>> {
        if !self.keys.woke(completion) {
            return None;
        }
        // The ring is taken before the hook's records are written: the hook
        // pushes a key's record before it posts anything of the key, so
        // every post taken here has its record in by now, and its `key`
        // line comes before the post's `take`.
        let taken = self.keys.take();
        self.hook.drain();
        Some(
            taken
                .into_iter()
                .map(|told| self.recorder.take(told))
                .collect(),
        )
    }

    fn after_speech(&self, answer: IdleAnswer) {
        self.speech.after_queued(answer);
    }

    fn stop_keys(&mut self) {
        self.hook.stop();
    }

    fn play(&mut self, earcon: Earcon) {
        self.speech.play(earcon);
    }

    fn farewell(&mut self, until: Instant) -> Heard {
        self.speech.farewell(until)
    }

    fn show_menu(&mut self, at: MenuAt) -> MenuPosted {
        self.menu.show(at)
    }

    fn end_menu(&mut self, within: Duration) -> MenuEnding {
        self.menu.end(within)
    }

    fn menu_ended(&mut self, ending: MenuEnding) -> MenuEnded {
        self.menu.ended(ending)
    }
}

/// No keyboard hook, no speech and no GUI, for a shell tested on its other
/// work: it takes no key, drops each speech effect and earcon, hears the
/// exit sound at once, and holds a GUI whose loop has gone, so it answers
/// every menu post `Ended`.
#[derive(Debug)]
pub struct Detached {
    menu: Menu,
}

impl Detached {
    /// Attaches nothing, in the shape [`CoreShell::start`] takes.
    ///
    /// # Errors
    ///
    /// None: the shape's.
    pub fn attach(
        _: &mut RootPort<ToCore>,
        (core, _): (&CoreInbox, &PlaneInbox),
    ) -> std::io::Result<Self> {
        // The loop is dropped unrun, so the handle's posts are refused.
        let (menu, _gone) = verbatim_gui::menu();
        Ok(Self {
            menu: Menu::new(menu, core.recorder()),
        })
    }
}

impl Devices for Detached {
    type MenuEnding = MenuEnding;

    fn speak(&self, effect: SpeechEffect) {
        tracing::debug!(?effect, "a shell with no speech drops a speech effect");
    }

    fn keys(&mut self, _: &Completion) -> Option<Vec<FromHook>> {
        None
    }

    /// With no speech, nothing was said before it.
    fn after_speech(&self, answer: IdleAnswer) {
        answer.give();
    }

    fn stop_keys(&mut self) {}

    fn play(&mut self, earcon: Earcon) {
        tracing::debug!(?earcon, "a shell with no speech drops an earcon");
    }

    fn farewell(&mut self, _: Instant) -> Heard {
        Heard::Heard
    }

    fn show_menu(&mut self, at: MenuAt) -> MenuPosted {
        self.menu.show(at)
    }

    fn end_menu(&mut self, within: Duration) -> MenuEnding {
        self.menu.end(within)
    }

    fn menu_ended(&mut self, ending: MenuEnding) -> MenuEnded {
        self.menu.ended(ending)
    }
}

/// A program's run Core had the shell watch for its exit.
enum ProgramWatch {
    /// It runs: the wait on Windows' thread pool, which holds the process
    /// open and posts its exit.
    Waiting(ExitWait),
    /// Its exit is posted, and not yet stepped.
    Told,
}

/// Core's shell, on Core's thread.
pub struct CoreShell<W, D> {
    port: RootPort<ToCore>,
    /// The high-resolution timer a job's sleep is timed on, used for that
    /// wait only (`docs/design/jobs-and-pump.md`, "The timer's
    /// resolution").
    sleep: SleepTimer,
    inbox: CoreInbox,
    /// The I/O thread's inbox.
    io: Inbox<ReadControl<FromChild>>,
    table: Table<Writer, Kept, ExitWait>,
    /// The runs Core has the shell watch, each until its exit is stepped
    /// (`docs/design/protocol.md`, change 4).
    programs: std::collections::BTreeMap<ProcessRun, ProgramWatch>,
    /// The waits of the exits taken for the last step, each holding its
    /// process open until that step is made, so that no other process
    /// takes the id while Core still holds a record of the run.
    stepped_exits: Vec<ExitWait>,
    launcher: Launcher,
    ignored: IgnoredProcesses,
    windows: W,
    devices: D,
    /// The control plane, served until Core exits.
    plane: ControlPlane,
    /// Where the frames Core broadcasts are posted.
    frames: PlaneInbox,
    /// The event set at readiness.
    ready: ReadyEvent,
    /// What the shell writes for its guardian.
    watched: Watched,
    /// A test's fault, injected at the first wait, then none, unless it
    /// waits for the exit.
    fault: Fault,
    /// The shell's recorded acts on its process and its harness.
    acts: Acts,
    /// The run's clock, each read recorded.
    clock: Recorded<verbatim_live::System>,
    /// The process's recorder.
    recorder: &'static Recorder,
}

impl<W, D> std::fmt::Debug for CoreShell<W, D> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CoreShell")
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

/// Runs Core on this thread, at `Highest` priority: the shell and its I/O
/// thread started, speech and the keyboard hook started, and the reducer
/// made and served until a wait fails, when the process ends
/// ([`end_core`]). The process's main thread calls it, or spawns a thread
/// that does; it depends on neither.
///
/// # Errors
///
/// The error of a control pipe another process holds, of a port or a
/// thread that could not be made, of an audio device or a synthesizer that
/// could not start, or of a hook that could not be installed, before Core
/// runs.
pub fn run_core(start: Start, windows: impl Windows) -> Result<Infallible, Unstarted> {
    prioritize_role(crate::core_exit::CORE_THREAD, PRIORITY);
    let Start {
        reducing,
        launcher,
        ignored,
        keys,
        speech,
        ready,
        menu,
        link,
        pipe,
        fault,
        recorder,
    } = start;
    fault.hold_start(&mut Acts::new(verbatim_live::core_shell::Shell, recorder));
    let (stamp, started, exiting, stops) = link.into_parts();
    let watched = Watched::by_guardian(stamp, exiting);
    let control = (pipe.as_str(), ready);
    let mut shell = CoreShell::start(
        launcher,
        ignored,
        windows,
        control,
        (watched, fault),
        recorder,
        |port, core| Attached::start((keys, speech, menu), port, core),
    )?;
    crate::core_exit::connect(shell.inbox.clone());
    let errors = shell.inbox.clone();
    verbatim_live::core_shell::door::run::on_error(move || {
        // Refused only as the process ends.
        let _ = errors.send(Item::ErrorLogged);
    });
    let _stops = watch_stops(stops, &shell.inbox)?;
    // The start sound, before anything else Core plays or says, as NVDA
    // plays it (`core.py` 737 to 741), and before Core's first step: every
    // start plays it, a restart's included (`docs/design/guardian.md`,
    // section 2.5).
    shell.devices.play(Earcon::Start);
    let Reducing {
        settings,
        own,
        announcement,
    } = recorder.take(reducing);
    let mut reducer = Reducer::new(crate::Shell::now(&mut shell), &settings, own);
    if let Some(said) = announcement {
        reducer.announce_recording(said);
    }
    if let Err(error) = shell.mark_started(started) {
        tracing::error!(target: DEFECT_TARGET, %error, "Core could not tell its guardian it started");
        end_without_detach(CoreEnd::Defect.code());
    }
    match crate::serve_to_end(reducer, &mut shell, end_core) {}
}

/// Waits on the guardian's two stop events on Windows' pool, each wait's
/// callback posting its stop to Core's inbox and nothing else, as an exit
/// wait's does. The waits are held for the process's life.
fn watch_stops(stops: Stops, inbox: &CoreInbox) -> std::io::Result<[ExitWait; 2]> {
    let Stops { quit, replaced } = stops;
    let wait = |event: OwnedHandle, stop: Stop| {
        let inbox = inbox.clone();
        ExitWait::start(Exiting::event(event), move || {
            // Refused only as the process ends.
            let _ = inbox.send(Item::Stop(stop));
        })
    };
    Ok([wait(quit, Stop::Quit)?, wait(replaced, Stop::Replaced)?])
}

/// Core's end (`docs/design/guardian.md`, section 2.2), on Core's thread,
/// taking the reducer by value so no step can follow it, and ending the
/// process with the reason's code, the reducer still held, so no live
/// child's open pipe is dropped and logged as a stray.
///
/// The keys in Core's line would go out first; but no key is held or
/// deferred until Core publishes a hook view, and Core's shell sends no key
/// yet, both with live focus, so the line is always empty here.
fn end_core(ended: Ended, _held: Reducer) -> Infallible {
    end_without_detach(why_ended(ended).code())
}

/// Logs why Core's loop stopped, and gives Core's end for it.
pub(crate) fn why_ended(ended: Ended) -> CoreEnd {
    match ended {
        Ended::WaitFailed(error) => {
            tracing::error!(target: DEFECT_TARGET, %error, "Core's wait failed; the process ends");
            report_error!("Core's wait failed: {error}");
            CoreEnd::Defect
        }
        Ended::Released(Lost::Panicked { thread }) => {
            tracing::error!(target: DEFECT_TARGET, %thread, "another thread of Core's panicked; the process ends");
            CoreEnd::Panicked
        }
        // Core's restart path: a Core without its GUI cannot open its menu.
        Ended::Released(Lost::GuiLoopEnded) => {
            tracing::error!(target: DEFECT_TARGET, "the GUI's loop ended without being asked; the process ends");
            // Unlike a panic's end, the log's writer is healthy here, so
            // the line is written before the process ends.
            verbatim_live::core_shell::door::run::finish(verbatim_recording::recorder::quit());
            CoreEnd::Panicked
        }
        // The panic hook logged it.
        Ended::Panicked(_) => CoreEnd::Panicked,
        Ended::Exited(never) => match never {},
    }
}

impl<W: Windows, D: Devices> CoreShell<W, D> {
    /// The shell, with its I/O thread started, the control plane serving
    /// the pipe `control`'s name, setting its event at readiness, and its
    /// devices made by `attach` on its port, its inbox and the plane's:
    /// the plane first, so that speech's first frame is in its history.
    /// Its lines are written through `recorder`.
    ///
    /// # Errors
    ///
    /// The error of a control pipe another process holds, of a port or a
    /// thread that could not be made, or of devices that could not start.
    pub fn start(
        launcher: Launcher,
        ignored: IgnoredProcesses,
        windows: W,
        (pipe, ready): (&str, ReadyEvent),
        (watched, fault): (Watched, Fault),
        recorder: &'static Recorder,
        attach: impl FnOnce(&mut RootPort<ToCore>, (&CoreInbox, &PlaneInbox)) -> std::io::Result<D>,
    ) -> Result<Self, Unstarted> {
        let mut port = RootPort::<ToCore>::new()?;
        let inbox = CoreInbox::new(port.inbox(), recorder);
        let io = start_io(inbox.clone())?;
        let plane = ControlPlane::start_on(pipe, forward_to(inbox.clone()))
            .map_err(Unstarted::ControlPipe)?;
        let frames = plane.inbox();
        let devices = attach(&mut port, (&inbox, &frames))?;
        let sleep = port.sleep_timer()?;
        Ok(Self {
            port,
            sleep,
            inbox,
            io,
            table: Table::default(),
            programs: std::collections::BTreeMap::new(),
            stepped_exits: Vec::new(),
            launcher,
            ignored,
            windows,
            devices,
            plane,
            frames,
            ready,
            watched,
            fault,
            acts: Acts::new(verbatim_live::core_shell::Shell, recorder),
            clock: Recorded::new(verbatim_live::System, recorder),
            recorder,
        })
    }

    /// Marks Core's thread busy for its first turn and tells the guardian
    /// Core has started (`docs/design/guardian.md`, section 1).
    ///
    /// # Errors
    ///
    /// The error of an event that could not be set.
    pub fn mark_started(&self, started: Started) -> std::io::Result<()> {
        started.set(&self.watched.stamp)
    }

    /// Carries out Core's exit, in order: the guardian is told Core is
    /// exiting, so that it judges only its exiting limit; the GUI is asked
    /// to end; the exit sound is played and waited for, unless Core is
    /// replaced, and then the GUI's end, each bounded by [`EXIT_LIMIT`] from
    /// the exit's start ([`EXIT_LIMIT`] says how); the control plane writes what
    /// was posted to it, the `sound: exit` frame among it, up to its bound;
    /// the log's writer drains; and the process ends with Core's code for a
    /// quit. Nothing is applied after it.
    fn exit(&mut self, leaving: Leaving) -> ! {
        if let ExitTold::Guardian(exiting) = &self.watched.exiting
            && let Err(error) = exiting.set()
        {
            tracing::error!(target: DEFECT_TARGET, %error, "Core could not tell its guardian it is exiting");
        }
        self.fault.at_exit(&mut self.acts);
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "a clock reading plus two seconds stays in the clock's range"
        )]
        let deadline = Instant::now() + EXIT_LIMIT;
        let ending = self.devices.end_menu(EXIT_LIMIT);
        match leaving {
            Leaving::Quit => {
                if self.devices.farewell(deadline) == Heard::NotHeard {
                    tracing::warn!(bound = ?EXIT_LIMIT, "the exit sound was not heard by its bound");
                }
            }
            Leaving::Replaced => tracing::info!("Core is replaced, and plays no exit sound"),
        }
        match self.devices.menu_ended(ending) {
            MenuEnded::Gone => {}
            MenuEnded::TimedOut => {
                tracing::warn!(bound = ?EXIT_LIMIT, "the GUI did not end by its bound");
            }
        }
        self.await_exits(deadline);
        match self.plane.finish(PLANE_FINISH) {
            Finished::Done => {}
            Finished::TimedOut => {
                tracing::warn!(bound = ?PLANE_FINISH, "the control plane did not finish writing by its bound");
            }
            Finished::Gone => tracing::warn!("the control plane had already ended"),
        }
        tracing::info!("Core has quit; the process ends");
        verbatim_live::core_shell::door::run::finish(verbatim_recording::recorder::quit());
        end_without_detach(CoreEnd::Stopped.code())
    }

    /// Waits, until `deadline`, for the exits of the readers whose pipes
    /// Core's quit closed, and records each as it comes, so that a
    /// recording holds every reader's exit code (Dickson, 2026-12-11).
    /// Anything else Core's inbox brings now is too late to step, and is
    /// taken and dropped; a reader still running at the deadline is left to its
    /// guardian, as before (`docs/design/guardian.md`, section 7).
    fn await_exits(&mut self, deadline: Instant) {
        while self.table.awaiting() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                tracing::warn!(bound = ?EXIT_LIMIT, "a reader had not exited by Core's exit bound");
                return;
            }
            let woke = match self.port.wait(Some(left)) {
                Ok(woke) => woke,
                Err(error) => {
                    tracing::warn!(%error, "Core's wait for its readers' exits failed");
                    return;
                }
            };
            let Woke::Inbox(items) = woke else {
                continue;
            };
            for item in items {
                let ToCore::Item(item) = item else {
                    continue;
                };
                // Taken, so that the recording shows what Core's inbox gave
                // it after its last step.
                let Item::Exited(Exit(generation)) = self.recorder.take(item) else {
                    continue;
                };
                let read = self
                    .table
                    .exited(generation, |child| self.windows.exit_code(Pid(child.pid)));
                // Core has stepped its last: the exit is logged, not stepped.
                drop(exit_input(generation, read));
            }
        }
    }

    /// Whether it holds resources of `generation`.
    #[must_use]
    pub fn holds(&self, generation: PeerGeneration) -> bool {
        self.table.holds(generation)
    }

    /// Sends a message to a child, unless the request's window is hung.
    fn send(
        &mut self,
        generation: PeerGeneration,
        message: &ToChild,
        window: Option<verbatim_model::WindowHandle>,
        inline: &mut Vec<Input>,
    ) {
        if let (Some(number), Some(window)) = (message.asks(), window)
            && self.windows.hung(window)
        {
            inline.push(Input::RefusedHung(number));
            return;
        }
        let encoded = match message {
            ToChild::Listener(message) => encode(message),
            ToChild::Unassigned(message) => encode(message),
            ToChild::Assigned(message) => encode(message),
        };
        let frame = match encoded {
            Ok(frame) => frame,
            Err(error) => {
                tracing::error!(target: DEFECT_TARGET, ?generation, %error,
                    "a message of Core's could not be encoded");
                return;
            }
        };
        match self.table.writer(generation) {
            Some(writer) => write(self.recorder, writer, generation, frame),
            None => {
                tracing::error!(target: DEFECT_TARGET, ?generation,
                    "a message for a child with no open pipe");
            }
        }
    }

    /// Closes a child's pipe, which its launch opened, stops reading it,
    /// and waits for its exit: a wait that cannot start ends the child, and
    /// its exit comes as [`Item::Unwaited`].
    fn close_pipe(&mut self, generation: PeerGeneration) {
        let inbox = self.inbox.clone();
        let closed = self.table.close(generation, |child| {
            let exit = Exit(generation);
            let waited = child.process.try_clone().and_then(|process| {
                ExitWait::start(Exiting::from(process), move || {
                    let _ = inbox.send(Item::Exited(exit.clone()));
                })
            });
            match waited {
                Ok(wait) => Some(wait),
                Err(error) => {
                    tracing::warn!(?generation, %error,
                        "a child's exit cannot be awaited; it is ended");
                    if let Err(error) = child.terminate(ENDED_BY_CORE) {
                        tracing::error!(target: DEFECT_TARGET, ?generation, %error, "a child could not be ended");
                    }
                    None
                }
            }
        });
        match closed {
            Closed::Waiting => {}
            // Refused only as the process ends.
            Closed::Ended => drop(self.inbox.send(Item::Unwaited(generation))),
            // Its `Open` was made as its entry was, and is taken here.
            Closed::NotOpen => {
                tracing::error!(target: DEFECT_TARGET, ?generation,
                    "a close of a child with no open pipe");
                return;
            }
        }
        if self.io.send(ReadControl::Close(generation)).is_err() {
            tracing::error!(target: DEFECT_TARGET, ?generation,
                "the I/O thread has gone");
        }
    }

    /// Ends a child's process with Core's code.
    fn end_child(&self, generation: PeerGeneration) {
        let ended = self
            .table
            .child(generation)
            .map(|child| child.terminate(ENDED_BY_CORE));
        match ended {
            Some(Ok(())) => {}
            Some(Err(error)) => {
                tracing::error!(target: DEFECT_TARGET, ?generation, %error, "a child could not be ended");
            }
            None => tracing::warn!(?generation, "an end of a child no longer held"),
        }
    }

    /// Ends a child whose open pipe Core dropped undischarged, as Core ends
    /// one: its pipe closed, its exit awaited, and its process ended. Core,
    /// which holds the child no more, takes its exit as one of a
    /// generation it does not hold.
    fn strayed(&mut self, generation: PeerGeneration) -> Vec<Input> {
        self.close_pipe(generation);
        self.end_child(generation);
        Vec::new()
    }

    /// Opens a program for its outpost, inline, unless the harness names it
    /// to be ignored: by the one rule for "ended" over Core's recorded
    /// process calls, then its integrity level read on the same process.
    fn open(&mut self, generation: PeerGeneration, run: ProcessRun) -> Input {
        let opened = self.ignored.open_run(&mut self.windows, run);
        match opened {
            RunOpened::Ignored => {
                tracing::debug!(?generation, ?run, "an ignored program is not opened");
            }
            RunOpened::Refused => {
                tracing::debug!(?generation, ?run, "a program refused its opening");
            }
            RunOpened::Failed(code) => {
                tracing::warn!(?generation, ?run, code, "a program could not be opened");
            }
            RunOpened::Running(_) | RunOpened::Gone | RunOpened::Missed => {}
        }
        opened.input(generation, run)
    }

    /// Holds a launched child's resources, has the I/O thread read its
    /// pipe, and says it launched: then, if its writing end could not join
    /// Core's port, that its pipe ended.
    fn launched(&mut self, ticket: LaunchTicket, resources: Resources) -> Vec<Input> {
        let inbox = self.inbox.clone();
        let open = ticket.launched(move |generation| {
            tracing::error!(target: DEFECT_TARGET, ?generation,
                "a launched child's open pipe was dropped undischarged; the child is ended");
            // Core's thread has gone only as the process ends.
            let _ = inbox.send(Item::Strayed(generation));
        });
        let generation = open.generation();
        let (commands, messages, child, kind) = resources.into_parts();
        let pid = Pid(child.pid);
        let (to_child, to_core) = pipe_places(self.recorder, kind, child.pid, generation).unzip();
        let writer = match self.port.associate(commands) {
            Ok(file) => Writer::Pipe(PipeWriter::new(file), to_child),
            Err(error) => {
                tracing::warn!(?generation, %error, "a child's pipe could not join Core's port");
                Writer::Broken
            }
        };
        let joined = matches!(writer, Writer::Pipe(..));
        self.table.insert(generation, writer, child);
        if !joined {
            drop::<OwnedHandle>(messages);
            // Refused only as the process ends.
            drop(self.inbox.send(Item::Unjoined(generation)));
            return vec![Input::Launched(open, pid)];
        }
        if self
            .io
            .send(ReadControl::Open(
                generation,
                messages,
                FromChild::decode(kind),
                to_core,
            ))
            .is_err()
        {
            tracing::error!(target: DEFECT_TARGET, ?generation, "the I/O thread has gone");
        }
        vec![Input::Launched(open, pid)]
    }

    /// Watches `run` for its exit, posted as [`Item::ProgramExited`]: at
    /// once for a run that has ended by the one rule for "ended", or whose
    /// id names a later process; otherwise by a wait on Windows' thread
    /// pool. A run watched already is not watched again; one that cannot be
    /// opened is not watched, and its exit is never told, as an
    /// `Unopenable` program's is not (`docs/design/protocol.md`, change 4).
    fn watch(&mut self, run: ProcessRun) {
        if self.programs.contains_key(&run) {
            return;
        }
        let exiting = match run_state(run) {
            RunState::Runs(process) => Exiting::from(process),
            RunState::Ended => {
                self.programs.insert(run, ProgramWatch::Told);
                // Refused only as the process ends.
                drop(self.inbox.send(Item::ProgramExited(run)));
                return;
            }
            RunState::Refused => {
                tracing::debug!(pid = run.pid.0, "a program to watch cannot be opened now");
                return;
            }
            RunState::Failed(code) => {
                tracing::warn!(
                    pid = run.pid.0,
                    code,
                    "a program to watch could not be opened"
                );
                return;
            }
        };
        let inbox = self.inbox.clone();
        match ExitWait::start(exiting, move || {
            let _ = inbox.send(Item::ProgramExited(run));
        }) {
            Ok(wait) => {
                self.programs.insert(run, ProgramWatch::Waiting(wait));
            }
            // A failure of Windows' pool, such as no memory, outside
            // Verbatim's code: the run is not watched, and Core runs on.
            Err(error) => {
                tracing::error!(target: DEFECT_TARGET, pid = run.pid.0, %error,
                    "a program's exit cannot be waited for; it is not watched");
            }
        }
    }

    /// Takes a watched run's exit: its watch ends, its wait, which holds
    /// the process open, kept until the exit is stepped.
    fn program_exited(&mut self, run: ProcessRun) -> Vec<Input> {
        match self.programs.remove(&run) {
            Some(ProgramWatch::Waiting(wait)) => self.stepped_exits.push(wait),
            Some(ProgramWatch::Told) => {}
            None => {
                tracing::error!(target: DEFECT_TARGET, pid = run.pid.0,
                    "an exit of a program not watched");
                return Vec::new();
            }
        }
        vec![Input::ProgramExited(run)]
    }

    /// Takes a closing child's exit: its code read through Core's recorded
    /// process calls while its handle is held, and parsed once.
    fn exited(&mut self, exit: &Exit) -> Vec<Input> {
        let Exit(generation) = *exit;
        let read = self
            .table
            .exited(generation, |child| self.windows.exit_code(Pid(child.pid)));
        exit_input(generation, read)
    }

    /// Takes a write's completion.
    fn complete(&mut self, completion: &Completion) {
        let owner = self.table.owner(|writer| match writer {
            Writer::Pipe(writer, _) => writer.owns(completion),
            Writer::Broken => false,
        });
        let Some((generation, slot)) = owner else {
            tracing::error!(target: DEFECT_TARGET, key = completion.key,
                "a completion for no child's pipe");
            return;
        };
        if let Writer::Pipe(writer, _) = slot
            && let Err(error) = writer.complete(completion)
        {
            tracing::debug!(?generation, %error, "a write to a child failed");
            *slot = Writer::Broken;
        }
        self.table.settle(generation);
    }
}

/// The input of a closing child's exit, given what was read of its code:
/// `None` when no child of the generation awaited its exit.
fn exit_input(generation: PeerGeneration, read: Option<ExitRead>) -> Vec<Input> {
    match read {
        Some(ExitRead::Code(code)) => {
            let end = ChildEnd::parse(code);
            crate::log::child_end(generation, end);
            vec![Input::Exited(generation, end)]
        }
        Some(read @ (ExitRead::Unopened(_) | ExitRead::Unread(_) | ExitRead::Missed)) => {
            tracing::error!(target: DEFECT_TARGET, ?generation, ?read,
                    "a child's exit code could not be read");
            vec![Input::Exited(generation, read.end())]
        }
        None => {
            tracing::error!(target: DEFECT_TARGET, ?generation,
                    "an exit for no closing child");
            Vec::new()
        }
    }
}

impl<W: Windows, D: Devices> crate::Shell for CoreShell<W, D> {
    type Woken = Woken;
    type Exited = Infallible;

    fn now(&mut self) -> Time {
        Time(self.clock.now())
    }

    fn due(&mut self) {
        self.recorder.due();
    }

    fn apply(&mut self, effect: Effect, inline: &mut Vec<Input>) -> Result<(), Infallible> {
        match effect {
            Effect::Send(sending) => {
                let (generation, message, window) = sending.into_parts();
                self.send(generation, &message, window, inline);
            }
            Effect::Watch(runs) => {
                for run in runs.iter() {
                    self.watch(*run);
                }
            }
            Effect::ClosePipe(open) => self.close_pipe(open.close()),
            Effect::Launch(ticket, kind) => {
                self.launcher.launch(ticket, kind, self.inbox.clone());
            }
            Effect::Open(generation, run) => inline.push(self.open(generation, run)),
            Effect::EndChild(generation) => self.end_child(generation),
            Effect::Check(windows) => {
                inline.push(verbatim_core_shell_logic::check(&mut self.windows, windows));
            }
            Effect::Log(traced, decision) => crate::log::decision(traced, &decision),
            Effect::Ready => {
                tracing::info!("Core is ready");
                self.ready.set(&mut self.acts);
            }
            // `Decision::Exited` has logged the exit at info.
            Effect::OutpostEnded(program, end) => {
                let program = Program::of(program);
                // A plane gone means the process is ending.
                let _ = self.frames.post(Broadcast::outpost_ended(program, end));
            }
            Effect::Answer(answer) => answer.give(),
            Effect::AnswerAfterSpeech(answer) => self.devices.after_speech(answer),
            Effect::ShowMenu => {
                if self.devices.show_menu(MenuAt::CentreOfDesktop) == MenuPosted::Ended {
                    tracing::warn!("Verbatim's menu was asked for after the GUI ended");
                }
            }
            Effect::Exit(leaving) => self.exit(leaving),
            Effect::Say(id, key, speech, unsaid) => {
                // Stamped as the shell applies it, after the step.
                let path = unsaid.said(Time(self.clock.now()));
                self.devices.speak(SpeechEffect::say(id, key, speech, path));
            }
            Effect::StopAllSpeech => self.devices.speak(SpeechEffect::stop_all()),
            Effect::DropStaleSpeech(ids) => self.devices.speak(SpeechEffect::drop_stale(ids)),
            // Today's speech speaks under the settings it started with:
            // configuration profiles come with the speech reducer.
            Effect::Profiles(stack) => {
                tracing::debug!(?stack, "today's speech takes no profile stack");
            }
            // No key is held or deferred until Core publishes a hook view
            // with live focus, and no command presses a chord yet.
            Effect::SendKeys(_) | Effect::Press(_) => {
                tracing::error!(target: DEFECT_TARGET, ?effect,
                    "Core sent keys, which no key held or command makes yet");
            }
            Effect::Work(work) => inline.push(Input::Worked(self.work(work))),
            // Every `Work` is answered at once.
            Effect::AbandonWork(_) => {}
        }
        Ok(())
    }

    fn take<S: crate::Steps>(&mut self, woken: Woken, reducer: &S) -> Taken {
        // The exits taken before were stepped, so their processes close.
        self.stepped_exits.clear();
        Taken::Inputs(match woken.0 {
            Waking::Item(Item::Arrived(Arrived::Message(generation, message))) => {
                vec![self.recorder.take(message).input(generation)]
            }
            Waking::Item(Item::Arrived(Arrived::Undecoded(frame))) => {
                let frame = self.recorder.take(frame);
                vec![Input::Undecoded(frame.generation)]
            }
            Waking::Item(Item::Arrived(Arrived::Ended(generation))) => {
                vec![Input::PipeEnded(self.recorder.take(generation))]
            }
            Waking::Item(Item::Launched(ticket, resources)) => self.launched(ticket, resources),
            Waking::Item(Item::LaunchFailed(ticket)) => vec![Input::LaunchFailed(ticket)],
            Waking::Item(Item::Exited(exit)) => self.exited(&exit),
            Waking::Item(Item::ProgramExited(run)) => self.program_exited(run),
            Waking::Item(Item::Unwaited(generation)) => {
                vec![Input::Exited(generation, ChildEnd::EndedByCore)]
            }
            Waking::Item(Item::Unjoined(generation)) => vec![Input::PipeEnded(generation)],
            Waking::Item(Item::Strayed(generation)) => self.strayed(generation),
            Waking::Item(Item::Spoke(progress)) => vec![Input::SpeechProgress(progress)],
            Waking::Item(Item::Hooked) => vec![Input::Hooked],
            Waking::Item(Item::Control(control)) => self.control(control, reducer),
            // The hook stops before each quit is stepped, so that no key
            // joins the key line after it; a replaced Core leaves with no
            // exit sound (`docs/parity/system.md`, "Replacing a running
            // instance").
            Waking::Item(Item::Stop(stop)) => {
                tracing::info!(?stop, "the guardian asked Core to stop");
                self.devices.stop_keys();
                vec![Input::Quit(match stop {
                    Stop::Quit => Leaving::Quit,
                    Stop::Replaced => Leaving::Replaced,
                })]
            }
            Waking::Item(Item::Quit) => {
                tracing::info!("Exit was chosen in Verbatim's menu");
                self.devices.stop_keys();
                vec![Input::Quit(Leaving::Quit)]
            }
            Waking::Item(Item::ReleaseHeldKeys(lost)) => return Taken::Release(lost),
            Waking::Item(Item::ErrorLogged) => {
                self.devices.play(Earcon::Error);
                Vec::new()
            }
            Waking::Hooked(FromHook::Key(key)) => reducer.key(&key),
            Waking::Hooked(FromHook::Handled(number)) => {
                vec![Input::HarnessKey(HarnessNumber::new(number))]
            }
            Waking::Hooked(FromHook::WakeRefused { os_error }) => {
                tracing::error!(target: verbatim_model::DEFECT_TARGET, ?os_error,
                    "Windows refused the wake of a key the hook put in Core's ring; it came with a later wake");
                Vec::new()
            }
            Waking::Io(completion) => {
                self.complete(&completion);
                Vec::new()
            }
            // Stepped as `Time`, before it is taken.
            Waking::Due | Waking::Slept => Vec::new(),
        })
    }
}

impl<W: Windows, D: Devices> crate::Waits for CoreShell<W, D> {
    fn wait(&mut self, due: Option<Wake>) -> std::io::Result<Vec<Woken>> {
        let left = |at: Time| {
            let now = verbatim_live::core_shell::door::run::now_us();
            Duration::from_micros(at.0.saturating_sub(now))
        };
        // The stamp covers the whole turn: 0 just before the wait, busy as
        // it returns (`docs/design/guardian.md`, section 2.1). This is the
        // one place Core's thread waits.
        self.watched.stamp.idle();
        // A sleep's end is timed on its own high-resolution timer; every
        // other wake keeps the port's whole milliseconds.
        let woke = match due {
            Some(Wake::Sleep(at)) => match self.port.wait_for_sleep(&self.sleep, left(at)) {
                Ok(Slept::Ended) => Ok(None),
                Ok(Slept::Woke(woke)) => Ok(Some(woke)),
                Err(error) => Err(error),
            },
            Some(Wake::Timer(at)) => self.port.wait(Some(left(at))).map(Some),
            None => self.port.wait(None).map(Some),
        };
        self.watched.stamp.busy();
        // A test fault fires in the turn after the first wait, so a hang
        // starts from idle, as the stamp sees it.
        // A fault at the exit is kept for it.
        if !self.fault.waits_for_exit() {
            std::mem::replace(&mut self.fault, Fault::None).inject(&mut self.acts);
        }
        let Some(woke) = woke? else {
            return Ok(vec![Woken(Waking::Slept)]);
        };
        Ok(match woke {
            Woke::Inbox(items) => items
                .into_iter()
                .map(|item| match item {
                    ToCore::Item(item) => Ok(Woken(Waking::Item(self.recorder.take(item)))),
                    ToCore::Arrived(arrived) => Ok(Woken(Waking::Item(Item::Arrived(arrived)))),
                    ToCore::IoFailed(error) | ToCore::PlaneFailed(error) => Err(error),
                })
                .collect::<std::io::Result<_>>()?,
            Woke::Io(completion) => match self.devices.keys(&completion) {
                Some(told) => told
                    .into_iter()
                    .map(|told| Woken(Waking::Hooked(told)))
                    .collect(),
                None => vec![Woken(Waking::Io(completion))],
            },
            Woke::Due => vec![Woken(Waking::Due)],
        })
    }
}

impl<W: Windows, D: Devices> CoreShell<W, D> {
    /// Does `work` inline, as a check's reads are, by the shell's neutral
    /// half.
    fn work(&mut self, work: Work) -> WorkAnswered {
        let ignored = &self.ignored;
        let ignored = |pid| ignored.contains(pid);
        verbatim_core_shell_logic::work(&mut self.windows, &ignored, work, |work| {
            tracing::error!(target: DEFECT_TARGET, work, "Core's shell does no such blocking work yet");
        })
    }

    /// Takes a request of the control plane's: a read answered at once
    /// from the reducer's records, a menu opened at once, or an input to
    /// step.
    fn control<S: crate::Steps>(&mut self, control: Control, reducer: &S) -> Vec<Input> {
        match control {
            Control::Read(read) => {
                crate::control::answer_read(read, || reducer.status(), || reducer.focus_report());
                Vec::new()
            }
            Control::AwaitIdle {
                after,
                within,
                reply,
            } => vec![Input::Control(ControlInput::AwaitIdle {
                after,
                within,
                reply: idle_reply(reply),
            })],
            Control::DumpTree { locations, reply } => {
                vec![Input::Control(ControlInput::DumpTree {
                    locations,
                    reply: dump_reply(reply),
                })]
            }
            // The hook stops before the quit is stepped, so that no key
            // joins the key line after it.
            Control::Quit => {
                self.devices.stop_keys();
                vec![Input::Quit(Leaving::Quit)]
            }
            // As a click on the tray icon: at the pointer, without Core's
            // queue (`verbatim_control::protocol::Request::OpenMenu`).
            Control::OpenMenu(reply) => {
                answer_open_menu(reply, self.devices.show_menu(MenuAt::Pointer));
                Vec::new()
            }
        }
    }
}

/// The plane's sink: each request it forwards posted to Core's inbox, and
/// its failure as the end of Core's wait. A request Core's inbox refuses,
/// as the process ends, is dropped, and its token's drop answers it.
fn forward_to(core: CoreInbox) -> CoreSink {
    Box::new(move |forwarded| {
        let _ = match crate::control::control_of(forwarded) {
            Ok(control) => core.send(Item::Control(control)),
            Err(error) => core.inbox().send(ToCore::PlaneFailed(error)),
        };
    })
}

/// Starts the shell I/O thread, which reads every child's message pipe and
/// hands what it reads to `core`, and returns its inbox.
fn start_io(core: CoreInbox) -> std::io::Result<Inbox<ReadControl<FromChild>>> {
    let (made, port) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("verbatim-core-io".to_owned())
        .spawn(move || {
            prioritize_role("verbatim-core-io", PRIORITY);
            let mut io = match RootPort::<ReadControl<FromChild>>::new() {
                Ok(io) => io,
                Err(error) => {
                    let _ = made.send(Err(error));
                    return;
                }
            };
            if made.send(Ok(io.inbox())).is_err() {
                return;
            }
            let read = ReadSet::<FromChild, ToCore>::new(core.inbox().clone(), core.recorder());
            if let Err(error) = read.serve(&mut io) {
                tracing::error!(target: DEFECT_TARGET, %error, "the shell I/O thread's wait failed");
                // Core gone too means the process is already ending.
                let _ = core.inbox().send(ToCore::IoFailed(error));
            }
        })?;
    port.recv()
        .map_err(|ended| std::io::Error::other(format!("the shell I/O thread ended: {ended}")))?
}

#[cfg(test)]
#[path = "control_tests.rs"]
mod control_tests;

#[cfg(test)]
mod tests {
    /// An exit whose code cannot be read is stepped at once as an end that
    /// names the miss, not left to the reducer's bound.
    #[test]
    fn an_unreadable_exit_code_is_an_end_naming_the_miss() {
        let generation = PeerGeneration(verbatim_protocol::peer::fixtures::request(1));
        let read = Some(super::ExitRead::Unopened(5));
        let inputs = super::exit_input(generation, read);
        assert_eq!(
            format!("{inputs:?}"),
            format!("[Exited({generation:?}, Unread)]")
        );
    }

    /// A child's pipe that breaks: the first write fails, and every later
    /// one is dropped with no defect, since the child's end reaches the
    /// reducer by its pipe's read end (`Unsent::Ended` is a defect only
    /// after Core closed the pipe, which the table refuses).
    #[test]
    fn a_broken_pipe_takes_later_writes_with_no_defect() {
        use verbatim_live::core_shell::door::launch::{End, Flow, pipe};
        let mut port = RootPort::<()>::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let mut writer = Writer::Pipe(PipeWriter::new(port.associate(ours).expect("joined")), None);
        drop(theirs);
        let generation = PeerGeneration(verbatim_protocol::peer::fixtures::request(1));
        let defects = crate::tests::defects_logged(|| {
            for _ in 0..2 {
                super::write(
                    verbatim_recording::recorder::unrecorded(),
                    &mut writer,
                    generation,
                    vec![0; 8],
                );
            }
        });
        assert_eq!(defects, 0);
        assert!(writer.settled(), "a failed writer holds no write");
    }

    use crate::windows::IgnoredProcesses;
    use verbatim_core_rewrite::{InUse, Input};
    use verbatim_live::core_shell::door::launch::OutpostOptions;
    use verbatim_model::{Pid, WindowHandle};
    use verbatim_protocol::peer::RequestNumber;
    use verbatim_protocol::peer::{PeerGeneration, ProcessRun};

    use super::{CoreShell, Detached, PipeWriter, RootPort, Settles, ToCore, Writer};
    use crate::launch::Launcher;
    use crate::windows::Windows;

    struct NoWindows;

    impl Windows for NoWindows {
        fn hung(&mut self, _: WindowHandle) -> bool {
            false
        }

        fn in_use(&mut self) -> Option<InUse> {
            None
        }

        fn event_window(
            &mut self,
            _: WindowHandle,
            _: &dyn Fn(verbatim_model::Pid) -> bool,
        ) -> verbatim_core_rewrite::WindowRead {
            verbatim_core_rewrite::WindowRead::Gone
        }

        fn focus_window(
            &mut self,
            _: verbatim_core_rewrite::StartWindow,
        ) -> verbatim_core_rewrite::FocusWindowRead {
            verbatim_core_rewrite::FocusWindowRead::Gone
        }

        fn foreground_window(&mut self) -> Option<WindowHandle> {
            None
        }

        /// The test's opening is Windows' own, unrecorded.
        fn open_run(
            &mut self,
            run: verbatim_protocol::peer::ProcessRun,
        ) -> verbatim_core_shell_logic::RunOpened {
            crate::windows::system(verbatim_recording::recorder::unrecorded()).open_run(run)
        }

        /// The test's read of an exit is Windows' own, unrecorded.
        fn exit_code(&mut self, pid: verbatim_model::Pid) -> verbatim_core_shell_logic::ExitRead {
            crate::windows::system(verbatim_recording::recorder::unrecorded()).exit_code(pid)
        }
    }

    /// A detached shell on a pipe of the test's own, which sets `ready` at
    /// readiness.
    fn detached(ready: crate::harness::ReadyEvent) -> CoreShell<NoWindows, Detached> {
        let launcher = Launcher::beside(
            &std::env::temp_dir(),
            OutpostOptions::default(),
            Vec::new(),
            verbatim_live::core_shell::door::launch::CoreRecording::Off,
        );
        let pipe = super::test_pipe();
        CoreShell::start(
            launcher,
            IgnoredProcesses::none(),
            NoWindows,
            (&pipe, ready),
            (super::Watched::unwatched().0, crate::harness::Fault::None),
            verbatim_recording::recorder::unrecorded(),
            Detached::attach,
        )
        .expect("the shell starts")
    }

    /// The shell I/O thread's failed wait, and the control plane's failure,
    /// each posted to Core's inbox, fail Core's wait with its error, so the
    /// process ends as at Core's own.
    #[test]
    fn the_io_threads_or_the_planes_failure_fails_cores_wait() {
        /// How a failure is posted to Core.
        type Failure = fn(std::io::Error) -> ToCore;
        let failures: [(Failure, &str); 2] = [
            (ToCore::IoFailed, "the I/O thread's wait failed"),
            (ToCore::PlaneFailed, "the control plane failed"),
        ];
        for (failure, message) in failures {
            let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
            shell
                .inbox
                .inbox()
                .send(failure(std::io::Error::other(message)))
                .expect("Core's inbox takes it");
            let error = crate::Waits::wait(&mut shell, None).expect_err("Core's wait fails");
            assert_eq!(error.to_string(), message);
        }
    }

    /// Core's readiness sets the harness's named event.
    #[test]
    fn readiness_sets_the_named_event() {
        let name = format!(
            "Local\\verbatim-core-shell-ready-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        let event = verbatim_process::event::Event::named(&name).expect("the event");
        let mut shell = detached(crate::harness::ReadyEvent::Named(name));
        assert!(!event.is_set());
        let mut inline = Vec::new();
        let Ok(()) = crate::Shell::apply(
            &mut shell,
            verbatim_core_rewrite::Effect::Ready,
            &mut inline,
        );
        assert!(inline.is_empty(), "{inline:?}");
        assert!(event.is_set());
    }

    /// A child pinging for a second, launched in a job of its own as a
    /// reader is, over pipes whose ends Core keeps: its commands' end, its
    /// messages' end and the child.
    fn pinging() -> (
        std::os::windows::io::OwnedHandle,
        std::os::windows::io::OwnedHandle,
        verbatim_live::core_shell::door::launch::Kept,
    ) {
        use verbatim_live::core_shell::door::launch::{
            ChildEnds, ChildSpec, EVENT_PIPE_BUFFER, End, Flow, launch_kept, pipe,
        };
        let (commands, theirs_in) =
            pipe(Flow::Outbound, EVENT_PIPE_BUFFER, End::Overlapped).expect("a pipe");
        let (messages, theirs_out) =
            pipe(Flow::Inbound, EVENT_PIPE_BUFFER, End::Overlapped).expect("a pipe");
        let arguments = |_: usize, _: usize| std::ffi::OsString::from("-n 2 127.0.0.1");
        let spec = ChildSpec {
            exe: std::path::Path::new(r"C:\Windows\System32\ping.exe"),
            arguments: &arguments,
            log_stem: "verbatim-core-shell-ping",
            memory_cap: None,
        };
        let ends = ChildEnds {
            commands: theirs_in,
            messages: theirs_out,
        };
        let child = launch_kept(&spec, ends).expect("ping starts");
        (commands, messages, child)
    }

    /// A launched child whose commands' end cannot join Core's port, here
    /// because it is already joined to another, is told launched and then
    /// that its pipe ended, posted by Core's thread to itself as
    /// `Item::Unjoined`, so the end reaches the reducer stamped.
    #[test]
    fn a_pipe_that_cannot_join_cores_port_ends() {
        let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
        let (commands, messages, child) = pinging();
        let mut other = RootPort::<ToCore>::new().expect("another port");
        let _joined = other
            .associate(commands.try_clone().expect("a second handle"))
            .expect("the pipe joins the other port");
        let resources = crate::launch::Resources::of_parts(
            commands,
            messages,
            child,
            verbatim_core_rewrite::ChildKind::Listener,
        );
        let launched = shell.launched(
            verbatim_core_rewrite::LaunchTicket::fixture(GENERATION),
            resources,
        );
        let [Input::Launched(open, _)] = <[Input; 1]>::try_from(launched).expect("one input")
        else {
            panic!("the child is told launched");
        };
        // The post is made before `launched` returns, so the wait's bound
        // passes only when none was made.
        let bound = verbatim_protocol::peer::Time(crate::Shell::now(&mut shell).0 + 20_000_000);
        let woken = crate::Waits::wait(&mut shell, Some(verbatim_core_rewrite::Wake::Timer(bound)))
            .expect("Core's wait");
        let inputs: Vec<Input> = woken
            .into_iter()
            .flat_map(
                |woken| match crate::Shell::take(&mut shell, woken, &NoSteps) {
                    verbatim_core_shell_logic::serve::Taken::Inputs(inputs) => inputs,
                    taken @ verbatim_core_shell_logic::serve::Taken::Release(_) => {
                        panic!("{taken:?}")
                    }
                },
            )
            .collect();
        assert!(
            matches!(inputs.as_slice(), [Input::PipeEnded(generation)] if *generation == GENERATION),
            "{inputs:?}"
        );
        let mut inline = Vec::new();
        let Ok(()) = crate::Shell::apply(
            &mut shell,
            verbatim_core_rewrite::Effect::EndChild(GENERATION),
            &mut inline,
        );
        let Ok(()) = crate::Shell::apply(
            &mut shell,
            verbatim_core_rewrite::Effect::ClosePipe(open),
            &mut inline,
        );
    }

    /// The reducer the shell's takes are given in a test that steps none.
    struct NoSteps;

    impl crate::Steps for NoSteps {
        fn step(
            &mut self,
            input: Input,
            _: verbatim_protocol::peer::Time,
        ) -> Vec<verbatim_core_rewrite::Effect> {
            panic!("this test steps no reducer: {input:?}")
        }

        fn next_due(&self) -> Option<verbatim_core_rewrite::Wake> {
            None
        }

        fn key(&self, hooked: &verbatim_input::HookedKey) -> Vec<Input> {
            panic!("a detached shell takes no key: {hooked:?}")
        }

        fn status(&self) -> verbatim_core_rewrite::Status {
            panic!("this test forwards no request")
        }

        fn focus_report(&self) -> verbatim_core_rewrite::FocusReport {
            panic!("this test forwards no request")
        }
    }

    /// The generation the tests open for.
    const GENERATION: PeerGeneration = PeerGeneration(RequestNumber(std::num::NonZeroU64::MIN));

    /// What the shell's `Open` of this test's own process steps, with it
    /// ignored or not.
    fn opened(ignored: IgnoredProcesses) -> verbatim_core_rewrite::Input {
        let launcher = Launcher::beside(
            &std::env::temp_dir(),
            OutpostOptions::default(),
            Vec::new(),
            verbatim_live::core_shell::door::launch::CoreRecording::Off,
        );
        let pipe = super::test_pipe();
        let control = (pipe.as_str(), crate::harness::ReadyEvent::Unnamed);
        let watched = (super::Watched::unwatched().0, crate::harness::Fault::None);
        let mut shell = CoreShell::start(
            launcher,
            ignored,
            NoWindows,
            control,
            watched,
            verbatim_recording::recorder::unrecorded(),
            Detached::attach,
        )
        .expect("the shell starts");
        let pid = std::process::id();
        let read = verbatim_live::core_shell::door::process::read_process(pid);
        let verbatim_live::core_shell::door::process::ProcessRead::Running { created, .. } = read
        else {
            panic!("this process reads as {read:?}");
        };
        let run = ProcessRun {
            pid: Pid(pid),
            created,
        };
        shell.open(GENERATION, run)
    }

    /// A process the harness names to ignore is never opened: its `Open`
    /// steps `Unopened` as ignored, while the same process not
    /// ignored is opened with its integrity level
    /// (`docs/design/protocol.md`, change 5).
    #[test]
    fn an_ignored_programs_open_is_unopened() {
        let ignored = crate::windows::hold_ignored(
            &[Pid(std::process::id())],
            verbatim_recording::recorder::unrecorded(),
        );
        let unopened = opened(ignored);
        assert!(
            matches!(
                unopened,
                Input::Unopened(GENERATION, verbatim_core_rewrite::Unopened::Ignored)
            ),
            "{unopened:?}"
        );
        let open = opened(IgnoredProcesses::none());
        assert!(
            matches!(open, Input::Opened(GENERATION, run, _) if run.pid == Pid(std::process::id())),
            "{open:?}"
        );
    }
}
