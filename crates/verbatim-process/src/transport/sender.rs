//! Writing a child's commands: inline when no write is in flight, and from the
//! backlog when one ends.

use std::io;
use std::os::windows::io::OwnedHandle;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use verbatim_log::{self as log, Category};

use crate::overlapped::{
    Completion, Completions, InFlight, PipeIo, Port, PortFile, Started, Writes,
};

/// What a [`Sender`] holds while a write is in flight, under the caller's
/// overflow policy, and how each item is encoded. Every item sent passes
/// through it, even one written at once, so the policy sees every item in
/// the order it was sent and every frame in the order it is written.
pub trait Backlog: Send + 'static {
    /// One frame's content, encoded only when it is written.
    type Item: Send;
    /// Why the policy refused an item.
    type Refused;

    /// Adds `item` under the policy, or refuses it.
    ///
    /// # Errors
    ///
    /// Returns the policy's refusal.
    fn push(&mut self, item: Self::Item) -> Result<(), Self::Refused>;

    /// The next item to write.
    fn pop(&mut self) -> Option<Self::Item>;

    /// Whether nothing waits.
    fn is_empty(&self) -> bool;

    /// Appends `item`'s frame to `buffer` ([`put_frame`](super::frame::put_frame)) just before it is
    /// written, whichever thread writes it, so a time stamped then is the
    /// write's, and frames are encoded in the order they are written. An
    /// item that appends nothing is a marker: it is reached only once every
    /// write before it has completed.
    ///
    /// # Errors
    ///
    /// Returns the encoding's error; the item is then skipped.
    fn encode(&mut self, item: Self::Item, buffer: &mut Vec<u8>) -> io::Result<()>;
}

/// Why a [`Sender`] did not take an item.
#[derive(Debug, PartialEq, Eq)]
pub enum SendError<R> {
    /// The backlog's policy refused it.
    Refused(R),
    /// The sender is closed: it was closed, or a write failed, the child
    /// having gone.
    Closed,
}

/// The key a sender with a thread of its own gives its pipe on its own
/// port; its close is posted with the same key.
const OWN_KEY: usize = 1;

/// One writing end, shared by every thread that sends on it and by the
/// thread that finishes its writes that pend: a thread of its own
/// ([`start`](Self::start)), or one serving a port it shares
/// ([`on_port`](Self::on_port)), which hands it each completion carrying
/// its key ([`complete`](Self::complete)).
pub struct Sender<B: Backlog> {
    shared: Arc<Shared<B>>,
}

impl<B: Backlog> Clone for Sender<B> {
    fn clone(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

struct Shared<B: Backlog> {
    state: Mutex<State<B>>,
    /// Where a write that pended completes.
    port: Arc<Port>,
    /// The key the pipe's completions carry.
    key: usize,
    /// Whether a thread of the sender's own waits on the port, which a
    /// close or a failure must wake.
    own_thread: bool,
}

struct State<B: Backlog> {
    backlog: B,
    /// The one write slot.
    slot: SenderSlot,
    /// Where the sender is in its life, with the pipe while it has one.
    stage: Stage,
}

/// A [`Sender`]'s one write slot, by what it is doing.
enum SenderSlot {
    /// No write in flight.
    Idle(PipeIo),
    /// A write in flight.
    Writing(InFlight<PortFile, Writes>),
    /// A write failed: the slot is dropped, and nothing more is written.
    Failed,
}

/// Where a [`Sender`] is in its life.
enum Stage {
    /// Items are taken and written to the pipe.
    Open(PortFile),
    /// No more items are taken: closed, or a write failed, the reader
    /// having gone, which dropped the backlog. What waits, and the write
    /// in flight, are still finished.
    Closing(PortFile),
    /// Closed, with everything written: the pipe is dropped, so the reader
    /// sees the end of the stream, and no completion of the sender's will
    /// come again.
    Finished,
}

impl Stage {
    /// The pipe, until the sender has finished.
    fn pipe(&self) -> Option<&PortFile> {
        match self {
            Self::Open(pipe) | Self::Closing(pipe) => Some(pipe),
            Self::Finished => None,
        }
    }

    /// No more items are taken: the pipe, if it is still there, is kept
    /// until everything is written.
    fn close(&mut self) {
        *self = match std::mem::replace(self, Self::Finished) {
            Self::Open(pipe) | Self::Closing(pipe) => Self::Closing(pipe),
            Self::Finished => Self::Finished,
        };
    }
}

impl<B: Backlog> Sender<B> {
    /// A sender writing `pipe`, an overlapped end, holding frames in
    /// `backlog` while a write is in flight, whose writes that pend complete
    /// on `port` under `key`; the thread serving `port` hands each such
    /// completion to [`complete`](Self::complete).
    ///
    /// # Errors
    ///
    /// Returns the error of associating the pipe with the port.
    pub fn on_port(pipe: OwnedHandle, backlog: B, port: Arc<Port>, key: usize) -> io::Result<Self> {
        Self::make(pipe, backlog, port, key, false)
    }

    /// A sender as [`on_port`](Self::on_port) makes one, on a port of its
    /// own served by a finishing thread named `name`, which first calls
    /// `started` (to set its priority) and ends once the sender has
    /// finished, so joining it waits for every write to complete.
    ///
    /// # Errors
    ///
    /// Returns the error of making the completion port, associating the
    /// pipe with it, or spawning the thread.
    pub fn start(
        pipe: OwnedHandle,
        backlog: B,
        name: &str,
        started: impl FnOnce() + Send + 'static,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        let port = Arc::new(Port::new()?);
        let sender = Self::make(pipe, backlog, Arc::clone(&port), OWN_KEY, true)?;
        let finishing = sender.clone();
        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                started();
                let mut completions = Completions::with_capacity(4);
                while !finishing.is_finished() {
                    if port.wait(&mut completions, None).is_err() {
                        return;
                    }
                    for completion in completions.iter() {
                        finishing.complete(&completion);
                    }
                }
            })?;
        Ok((sender, thread))
    }

    fn make(
        pipe: OwnedHandle,
        backlog: B,
        port: Arc<Port>,
        key: usize,
        own_thread: bool,
    ) -> io::Result<Self> {
        let pipe = port.associate(pipe, key)?;
        Ok(Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    backlog,
                    slot: SenderSlot::Idle(PipeIo::new(0)),
                    stage: Stage::Open(pipe),
                }),
                port,
                key,
                own_thread,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State<B>> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The key this sender's completions carry on its port.
    #[must_use]
    pub fn key(&self) -> usize {
        self.shared.key
    }

    /// Sends `item`: it joins the backlog, and is written at once when no
    /// write is in flight, on this thread, so in the common case no other
    /// thread wakes. Never waits for the pipe.
    ///
    /// # Errors
    ///
    /// Returns [`SendError::Closed`] once the sender is closed, or when the
    /// write fails, the reader having gone; and the backlog's refusal when
    /// it refuses the item.
    pub fn send(&self, item: B::Item) -> Result<(), SendError<B::Refused>> {
        let mut state = self.lock();
        if !matches!(state.stage, Stage::Open(_)) {
            return Err(SendError::Closed);
        }
        state.backlog.push(item).map_err(SendError::Refused)?;
        let written = state.drain();
        self.settle(&mut state);
        if written {
            Ok(())
        } else {
            Err(SendError::Closed)
        }
    }

    /// Closes the sender: nothing more is taken, what waits is still
    /// written, and then the pipe is closed, so the child reads the end of
    /// the stream.
    pub fn close(&self) {
        let mut state = self.lock();
        state.stage.close();
        self.settle(&mut state);
    }

    /// Takes `completion`, carrying this sender's key, from the thread
    /// serving its port: finishes the write that pended, writes what waited
    /// meanwhile, and drops the pipe once the sender is closed and
    /// everything is written. A posted wake-up is only looked at.
    pub fn complete(&self, completion: &Completion) {
        let mut state = self.lock();
        if !completion.is_posted() {
            state.complete(completion);
        }
        state.drain();
        self.settle(&mut state);
    }

    /// Whether the sender has closed and written everything, its pipe
    /// dropped: no completion of its will come again.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        matches!(self.lock().stage, Stage::Finished)
    }

    /// Drops the pipe once the sender is closed and nothing is in flight or
    /// waits, and wakes a finishing thread of its own to see it.
    fn settle(&self, state: &mut State<B>) {
        let written = matches!(state.stage, Stage::Closing(_))
            && !matches!(state.slot, SenderSlot::Writing(_))
            && state.backlog.is_empty();
        if written {
            state.stage = Stage::Finished;
            if self.shared.own_thread {
                let _ = self.shared.port.post(self.shared.key);
            }
        }
    }
}

impl<B: Backlog> State<B> {
    /// Takes `completion`, if it is the write in flight's: the slot idle
    /// again, or the pipe failed.
    fn complete(&mut self, completion: &Completion) {
        let Some(pipe) = self.stage.pipe() else {
            return;
        };
        match std::mem::replace(&mut self.slot, SenderSlot::Failed) {
            SenderSlot::Writing(writing) => match writing.complete(pipe, completion) {
                Err(writing) => self.slot = SenderSlot::Writing(writing),
                Ok((slot, Ok(_))) => self.slot = SenderSlot::Idle(slot),
                Ok((_, Err(error))) => {
                    log::handled!(
                        Category::Processes,
                        %error, "a write failed; the pipe is closed"
                    );
                    self.fail();
                }
            },
            other @ (SenderSlot::Idle(_) | SenderSlot::Failed) => self.slot = other,
        }
    }

    /// Writes `item`. Returns false when the pipe has failed, the sender
    /// being closed and its backlog dropped.
    fn write(&mut self, slot: PipeIo, item: B::Item) -> bool {
        let Self { backlog, stage, .. } = self;
        let Some(pipe) = stage.pipe() else {
            self.slot = SenderSlot::Idle(slot);
            return false;
        };
        let mut length = 0;
        let started = slot.write_with(pipe, |buffer| {
            backlog.encode(item, buffer)?;
            length = buffer.len();
            Ok::<(), io::Error>(())
        });
        match started {
            Ok(Started::Done(slot, moved)) if moved == length => {
                self.slot = SenderSlot::Idle(slot);
                true
            }
            Ok(Started::Pending(writing)) => {
                self.slot = SenderSlot::Writing(writing);
                true
            }
            Ok(Started::Done(_, moved)) => {
                log::warning!(
                    Category::Processes,
                    moved,
                    length,
                    "a write took part of a frame; the pipe is closed"
                );
                self.fail();
                false
            }
            Ok(Started::Failed(_, error)) => {
                log::handled!(Category::Processes, %error, "a write failed; the pipe is closed");
                self.fail();
                false
            }
            Err((slot, error)) => {
                self.slot = SenderSlot::Idle(slot);
                log::defect!(
                    Category::Processes,
                    %error, "a frame could not be encoded and is skipped"
                );
                true
            }
        }
    }

    /// The pipe failed: nothing more is taken or written.
    fn fail(&mut self) {
        self.stage.close();
        while self.backlog.pop().is_some() {}
    }

    /// Writes waiting items until one pends or none is left: false when a
    /// write failed, the pipe having failed.
    fn drain(&mut self) -> bool {
        loop {
            let slot = match std::mem::replace(&mut self.slot, SenderSlot::Failed) {
                SenderSlot::Idle(slot) => slot,
                writing @ SenderSlot::Writing(_) => {
                    self.slot = writing;
                    return true;
                }
                // Its backlog was dropped with the failure.
                SenderSlot::Failed => return true,
            };
            let Some(item) = self.backlog.pop() else {
                self.slot = SenderSlot::Idle(slot);
                return true;
            };
            if !self.write(slot, item) {
                return false;
            }
        }
    }
}
