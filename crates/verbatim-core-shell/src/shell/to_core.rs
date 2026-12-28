//! What reaches Core's thread: the messages each of the shell's threads posts
//! to Core's inbox, and each pipe's writer.

use verbatim_control::plane::{PlaneInbox, Responder};
use verbatim_core::{ChildKind, LaunchTicket, ModulesTicket};
use verbatim_core_shell_logic::child::{FromChild, child_log};
use verbatim_core_shell_logic::inbox;
use verbatim_input::FromHook;
use verbatim_input_windows::RecordsHalfFull;
use verbatim_live::core_shell::door::link::{
    Arrived, Decode, PipeWriter, Poster, Unposted, Unsent, decode, framed,
};
use verbatim_log::{self as log, Category};
use verbatim_model::{Pid, UtteranceId};
use verbatim_protocol::peer::PeerGeneration;
use verbatim_recording::ids::{Dir, PipeId, Places};
use verbatim_recording::recorder::{Carrier, Hands, Recorder, Sends, Stamped, carrier};
use verbatim_windows_calls::json::Body;

use crate::Lost;
use crate::launch::Resources;
use crate::speech::children::HostItem;
use verbatim_core_shell_logic::table::Settles;

/// How a child of `kind` has its frames decoded, as its pair's, on the I/O
/// thread as each is read.
pub(super) fn decode_of(kind: ChildKind) -> Decode<FromChild> {
    match kind {
        ChildKind::Listener => |parts| decode(parts).map(FromChild::Listener),
        ChildKind::Outpost => |parts| decode(parts).map(FromChild::Outpost),
    }
}

/// What other threads send Core's thread, with its live parts. Each
/// crosses stamped by the `send` line its sender writes, which Core's
/// `take` names; a message the I/O thread read is no item, stamped by its
/// `receive` line instead. Its form is the one the replay reads ([`inbox::Item`]).
pub type Item = inbox::Item<Live>;

/// The live parts of Core's inbox items.
#[derive(Debug)]
pub enum Live {}

impl inbox::Parts for Live {
    type Ticket = LaunchTicket;
    type ModulesTicket = ModulesTicket;
    type Launched = Resources;
    type Exit = Exit;
    type Lost = Lost;
    type Reply = Responder;
}

/// A closing child's exit, as its exit wait posts it: only the close that
/// starts the wait makes one, so no other path tells an exit.
#[derive(serde::Serialize, Clone, Debug)]
pub struct Exit(pub(super) PeerGeneration);

impl From<Exit> for PeerGeneration {
    fn from(Exit(generation): Exit) -> Self {
        generation
    }
}

/// What is posted to Core's port, taken in the order it reached it.
#[derive(Debug)]
pub enum ToCore {
    /// An item Core's thread takes in turn, stamped.
    Item(Stamped<Item>),
    /// What the I/O thread read: a frame, stamped by its `receive` line, or
    /// a pipe's end, an item.
    Arrived(Arrived<FromChild, Item>),
    /// What the keyboard hook told, stamped by its key and its place among that
    /// key's posts.
    Hooked(Stamped<FromHook>),
    /// The keyboard hook's key records are to be written, their ring half
    /// full: no turn's.
    KeyRecords,
    /// What is asked of a synthesizer host's process, or came of it. Core's
    /// reducer never sees it, so it takes no turn and has no line.
    Host(HostItem),
    /// The sound or words of an event ended, which only Core's exit waits for and
    /// is told of. Core's reducer never sees it, so it takes no turn and has no
    /// line.
    EventEnded(UtteranceId),
    /// The shell I/O thread's wait failed, and nothing reads the children's
    /// pipes: Core's wait fails with it, so that both failed waits end the
    /// process on one path (ADR 0010, "The guardian").
    IoFailed(std::io::Error),
    /// The control plane's wait failed, and nothing serves the control
    /// pipe: Core's wait fails with it, as at the I/O thread's.
    PlaneFailed(std::io::Error),
}

impl ToCore {
    /// What a turn takes, each with its stamp.
    ///
    /// # Errors
    ///
    /// What it is, where it is no turn's and has no line.
    pub(super) fn woken(self) -> Result<Stamped<Woken>, Aside> {
        Ok(match self {
            Self::Item(item) | Self::Arrived(Arrived::Ended(item)) => item.map(Woken::Item),
            Self::Arrived(Arrived::Message(generation, message)) => {
                message.map(|message| Woken::Message(generation, message))
            }
            Self::Arrived(Arrived::Undecoded(frame)) => frame.map(Woken::Undecoded),
            Self::Hooked(told) => told.map(Woken::Hooked),
            Self::KeyRecords => return Err(Aside::KeyRecords),
            Self::Host(item) => return Err(Aside::Host(item)),
            Self::EventEnded(ended) => return Err(Aside::EventEnded(ended)),
            Self::IoFailed(error) | Self::PlaneFailed(error) => return Err(Aside::Failed(error)),
        })
    }
}

/// What Core's port brings that is no turn's, each as [`ToCore`] says it.
#[derive(Debug)]
pub(super) enum Aside {
    /// [`ToCore::KeyRecords`].
    KeyRecords,
    /// [`ToCore::Host`].
    Host(HostItem),
    /// [`ToCore::EventEnded`].
    EventEnded(UtteranceId),
    /// [`ToCore::IoFailed`] or [`ToCore::PlaneFailed`].
    Failed(std::io::Error),
}

/// The inboxes a device of Core's shell tells what it does by, as it starts.
#[derive(Clone, Copy, Debug)]
pub struct Inboxes<'a> {
    /// Core's own.
    pub core: &'a CoreInbox,
    /// The control plane's.
    pub plane: &'a PlaneInbox,
}

/// Core's inbox as Core's own thread posts to it, each item's `send` line
/// written by what the thread hands on by, its turn or, before the first,
/// its start, so that no item is posted unrecorded. Whatever else posts
/// holds an [`OutsideInbox`].
#[derive(Clone, Debug)]
pub struct CoreInbox {
    inbox: Poster<ToCore>,
    recorder: &'static Recorder,
}

impl CoreInbox {
    /// Posts to `inbox`, writing through `recorder`.
    #[must_use]
    pub fn new(inbox: Poster<ToCore>, recorder: &'static Recorder) -> Self {
        Self { inbox, recorder }
    }

    /// Sends `item`, written in a `send` line by `by` and stamped by it. One
    /// the port refuses ends Core ([`Poster::post`]); one whose port has gone
    /// is dropped, the process ending.
    pub fn send(&self, item: Item, by: &impl Hands) {
        drop(self.inbox.post(ToCore::Item(by.send(item))));
    }

    /// [`CoreInbox::send`], for a start that ends with the error of a refusal.
    ///
    /// # Errors
    ///
    /// As [`Poster::send`].
    pub fn try_send(&self, item: Item, by: &impl Hands) -> Result<(), Unposted<ToCore>> {
        self.inbox.send(ToCore::Item(by.send(item)))
    }

    /// The inbox for what posts from outside Core's turns.
    #[must_use]
    pub fn outside(&self) -> OutsideInbox {
        OutsideInbox {
            inbox: self.inbox.clone(),
            carrier: Carrier::of(self.recorder),
            recorder: self.recorder,
        }
    }

    /// The process's recorder.
    #[must_use]
    pub fn recorder(&self) -> &'static Recorder {
        self.recorder
    }
}

/// Core's inbox as what is no turn of Core's posts to it: another thread, a
/// callback, or a token's drop, whichever thread drops it.
#[derive(Clone, Debug)]
pub struct OutsideInbox {
    inbox: Poster<ToCore>,
    carrier: Carrier<carrier::Inbox>,
    recorder: &'static Recorder,
}

impl OutsideInbox {
    /// Sends `item`, written in a `send` line on this thread and stamped
    /// by it, as [`CoreInbox::send`] does.
    pub fn send(&self, item: Item) {
        self.post(ToCore::Item(self.carrier.send(item)));
    }

    /// Posts what is no item of this thread's making, as
    /// [`OutsideInbox::send`] does: one already stamped, or one with no line.
    pub fn post(&self, item: ToCore) {
        drop(self.inbox.post(item));
    }

    /// [`OutsideInbox::send`], for a thread that must not panic at a refusal.
    ///
    /// # Errors
    ///
    /// As [`Poster::send`].
    pub fn try_send(&self, item: Item) -> Result<(), Unposted<ToCore>> {
        self.inbox.send(ToCore::Item(self.carrier.send(item)))
    }

    /// The poster itself, for the I/O thread and the keyboard hook's.
    #[must_use]
    pub fn inbox(&self) -> &Poster<ToCore> {
        &self.inbox
    }

    /// The process's recorder.
    #[must_use]
    pub fn recorder(&self) -> &'static Recorder {
        self.recorder
    }
}

impl From<Arrived<FromChild, Item>> for ToCore {
    fn from(arrived: Arrived<FromChild, Item>) -> Self {
        Self::Arrived(arrived)
    }
}

impl From<Stamped<FromHook>> for ToCore {
    fn from(told: Stamped<FromHook>) -> Self {
        Self::Hooked(told)
    }
}

impl From<RecordsHalfFull> for ToCore {
    fn from(RecordsHalfFull: RecordsHalfFull) -> Self {
        Self::KeyRecords
    }
}

/// An item of Core's thread's turn, as its wait brought it, with its live
/// parts, of the one type the replay reads ([`inbox::Waking`]).
pub type Woken = inbox::Waking<Live>;

/// A child's writer, as its entry holds it.
#[derive(Debug)]
pub(super) struct Writer {
    /// The places of Core's messages to the child while Core records, each
    /// message's taken whether or not the pipe takes it.
    pub(super) places: Option<Places>,
    pub(super) end: WritingEnd,
}

/// A child's pipe's writing end.
#[derive(Debug)]
pub(super) enum WritingEnd {
    /// On Core's port.
    Pipe(PipeWriter),
    /// None: it could not join Core's port, and the child's pipe was taken
    /// as ended, or a write to it failed, and its failed writer, which holds
    /// no write, was dropped. Each later message is dropped, since the
    /// child's end reaches the reducer by its pipe's read end.
    Broken,
}

impl Settles for Writer {
    fn close(&mut self) {
        match &mut self.end {
            WritingEnd::Pipe(writer) => writer.close(),
            WritingEnd::Broken => {}
        }
    }

    fn settled(&self) -> bool {
        match &self.end {
            WritingEnd::Pipe(writer) => writer.state().ended(),
            WritingEnd::Broken => true,
        }
    }
}

/// The places of each direction of the pipe of the child of `generation`,
/// a `kind` with process `pid`, Core's own then the child's, while Core
/// records.
pub(super) fn pipe_places(
    recorder: &Recorder,
    kind: ChildKind,
    pid: Pid,
    generation: PeerGeneration,
) -> Option<(Places, Places)> {
    let core = recorder.id()?.generation()?;
    let child = child_log(core, kind, pid, generation);
    let place = |dir| Places::new(PipeId { child, dir });
    Some((place(Dir::ToChild), place(Dir::ToCore)))
}

/// Writes `body` as a frame to a child's writer, its `send` line first, by `by`, whether or
/// not its pipe is broken: a write's failure is a fact of the live shell
/// alone, which no line tells and the replay needs not know. A write that
/// fails leaves the end `Broken`, so that no message is given to a failed
/// writer, which would take it for a defect of Core's.
pub(super) fn write(writer: &mut Writer, generation: PeerGeneration, body: &Body, by: &impl Sends) {
    if let Some(places) = &mut writer.places {
        by.pipe_send(places.next_place());
    }
    let WritingEnd::Pipe(pipe) = &mut writer.end else {
        return;
    };
    let sent = framed(body)
        .map_err(Unsent::Failed)
        .and_then(|frame| pipe.send(frame));
    match sent {
        // `Ended` is logged as a defect by the writer: the table gives no
        // closed writer.
        Ok(()) | Err(Unsent::Ended) => {}
        // The pipe's end, read by the I/O thread, is the one path by
        // which the child's end reaches the reducer.
        Err(Unsent::Failed(error)) => {
            log::handled!(Category::Processes, ?generation, %error, "a write to a child failed");
            writer.end = WritingEnd::Broken;
        }
    }
}
