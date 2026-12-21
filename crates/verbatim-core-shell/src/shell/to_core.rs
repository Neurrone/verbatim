//! What reaches Core's thread: the messages each of the shell's threads posts
//! to Core's inbox, and each pipe's writer.

use verbatim_control::plane::Responder;
use verbatim_core_rewrite::{ChildKind, Input, LaunchTicket};
use verbatim_core_shell_logic::inbox;
use verbatim_live::core_shell::door::link::{
    Arrived, Decode, Inbox, PipeWriter, Unposted, Unsent, decode,
};
use verbatim_log::{self as log, Category};
use verbatim_model::Pid;
use verbatim_protocol::peer::{FromListener, FromOutpost, PeerGeneration};
use verbatim_recording::ids::{Dir, LogId, PipeId, Places, ReaderRole};
use verbatim_recording::recorder::{Carrier, Hands, Recorder, Sends, Stamped, carrier};

use crate::Lost;
use crate::launch::Resources;
use crate::table::Settles;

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
    /// I/O thread as each is read.
    pub(super) fn decode(kind: ChildKind) -> Decode<Self> {
        match kind {
            ChildKind::Listener => |parts| decode(parts).map(Self::Listener),
            ChildKind::Outpost => |parts| decode(parts).map(Self::Outpost),
        }
    }

    /// The reducer's input of it, from `generation`.
    pub(super) fn input(self, generation: PeerGeneration) -> Input {
        match self {
            Self::Listener(message) => Input::Listener(generation, message),
            Self::Outpost(message) => Input::Outpost(generation, message),
        }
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
    type Message = FromChild;
    type Ticket = LaunchTicket;
    type Launched = Resources;
    type Exit = Exit;
    type Lost = Lost;
    type Reply = Responder;
}

/// A closing child's exit, as its exit wait posts it: only the close that
/// starts the wait makes one, so no other path tells an exit.
#[derive(serde::Serialize, Clone, Debug)]
pub struct Exit(pub(super) PeerGeneration);

/// What arrives in Core's inbox: an item to take, or the end of the shell
/// I/O thread.
#[derive(Debug)]
pub enum ToCore {
    /// An item Core's thread takes in turn, stamped.
    Item(Stamped<Item>),
    /// What the I/O thread read: a frame, stamped by its `receive` line, or
    /// a pipe's end, an item.
    Arrived(Arrived<FromChild, Item>),
    /// The shell I/O thread's wait failed, and nothing reads the children's
    /// pipes: Core's wait fails with it, so that both failed waits end the
    /// process on one path (ADR 0010, "The guardian").
    IoFailed(std::io::Error),
    /// The control plane's wait failed, and nothing serves the control
    /// pipe: Core's wait fails with it, as at the I/O thread's.
    PlaneFailed(std::io::Error),
}

/// Core's inbox as Core's own thread posts to it, each item's `send` line
/// written by what the thread hands on by, its turn or, before the first,
/// its start, so that no item is posted unrecorded. Whatever else posts
/// holds an [`OutsideInbox`].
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

    /// Sends `item`, written in a `send` line by `by` and stamped by it.
    ///
    /// # Errors
    ///
    /// As [`Inbox::send`].
    pub fn send(&self, item: Item, by: &impl Hands) -> Result<(), Unposted<ToCore>> {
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
    inbox: Inbox<ToCore>,
    carrier: Carrier<carrier::Inbox>,
    recorder: &'static Recorder,
}

impl OutsideInbox {
    /// Sends `item`, written in a `send` line on this thread and stamped
    /// by it.
    ///
    /// # Errors
    ///
    /// As [`Inbox::send`].
    pub fn send(&self, item: Item) -> Result<(), Unposted<ToCore>> {
        self.inbox.send(ToCore::Item(self.carrier.send(item)))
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

impl From<Arrived<FromChild, Item>> for ToCore {
    fn from(arrived: Arrived<FromChild, Item>) -> Self {
        Self::Arrived(arrived)
    }
}

/// An item of Core's thread's turn, as its wait brought it.
#[derive(Debug, serde::Serialize)]
#[serde(transparent)]
pub struct Woken(pub(super) Waking);

/// What an item of Core's turn is, with its live parts, of the one type
/// the replay reads ([`inbox::Waking`]).
pub(super) type Waking = inbox::Waking<Live>;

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
    let child = LogId::Reader {
        role: match kind {
            ChildKind::Listener => ReaderRole::Listener,
            ChildKind::Outpost => ReaderRole::Outpost,
        },
        pid: pid.into(),
        generation: core,
        peer: generation.0.0,
    };
    let place = |dir| Places::new(PipeId { child, dir });
    Some((place(Dir::ToChild), place(Dir::ToCore)))
}

/// Writes `frame` to a child's writer, its `send` line first, by `by`, whether or
/// not its pipe is broken: a write's failure is a fact of the live shell
/// alone, which no line tells and the replay needs not know. A write that
/// fails leaves the end `Broken`, so that no message is given to a failed
/// writer, which would take it for a defect of Core's.
pub(super) fn write(
    writer: &mut Writer,
    generation: PeerGeneration,
    frame: Vec<u8>,
    by: &impl Sends,
) {
    if let Some(places) = &mut writer.places {
        by.pipe_send(places.next_place());
    }
    let WritingEnd::Pipe(pipe) = &mut writer.end else {
        return;
    };
    match pipe.send(frame) {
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
