//! The rewrite's transport between Core and its readers
//! (`docs/design/rewrite/design.md`, "Messages"): one completion port per
//! thread with an inbox ([`RootPort`]), a pipe's writing end owned by one
//! thread ([`PipeWriter`]), the codec of the peer messages ([`encode`],
//! [`decode`]), and the set of message pipes Core's I/O thread reads
//! ([`ReadSet`]).
//!
//! Nothing here merges, ranks or drops a message: a writer writes every
//! frame it is given, first in, first out, and a reader's coalescing is its
//! `Outbox`'s, under the window. Reading uses the transport's
//! [`PortReader`], so a frame's framing is the transport's.
//!
//! An inbox posts a packet with no pointer: the items wait on a channel,
//! and the packet only wakes the port's thread, which drains the channel
//! (`CLAUDE.md`, "Write no concurrency by hand").

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::os::windows::io::OwnedHandle;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use verbatim_model::peer::PeerGeneration;

use crate::overlapped::{
    Completion, Completions, InFlight, PipeIo, Port, PortFile, Started, Writes,
};
use crate::transport::{Parts, PortReader, Reading, put_frame};

/// The key an inbox's packets carry; files associated through a
/// [`RootPort`] take keys after it.
const INBOX_KEY: usize = 0;

/// How many completions one wait takes from the port.
const COMPLETIONS_PER_WAIT: usize = 16;

/// One thread's completion port, with an inbox other threads send to
/// ([`RootPort::inbox`]). It is made and waited on by the thread that owns
/// it, as a port's operations' memory is that thread's.
pub struct RootPort<T> {
    port: Arc<Port>,
    /// Kept to make inboxes; so the channel never ends while the port
    /// lives.
    sender: mpsc::Sender<T>,
    receiver: Receiver<T>,
    completions: Completions,
    /// Completions the last wait took and no call has returned yet.
    taken: VecDeque<Completion>,
    /// The key the next associated file takes; never used twice.
    next_key: usize,
}

/// What woke a [`RootPort`].
#[derive(Debug)]
pub enum Woke<T> {
    /// An operation's completion, or a wake posted with a file's key, such
    /// as a [`PortReader`]'s.
    Io(Completion),
    /// Everything the inbox held, in the order sent; never empty.
    Inbox(Vec<T>),
    /// The time given ran out.
    Due,
}

/// Where other threads send a [`RootPort`]'s thread items, each waking it.
pub struct Inbox<T> {
    sender: mpsc::Sender<T>,
    port: Arc<Port>,
}

impl<T> Clone for Inbox<T> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            port: Arc::clone(&self.port),
        }
    }
}

impl<T> std::fmt::Debug for Inbox<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Inbox").finish_non_exhaustive()
    }
}

/// Why an item was not sent.
#[derive(Debug)]
pub enum Unposted<T> {
    /// The port's thread has gone; the item is given back.
    Gone(T),
    /// The item waits on the channel, but the port refused the wake.
    Wake(io::Error),
}

impl<T> Inbox<T> {
    /// Sends `item`, then posts the wake that has the port's thread drain
    /// the inbox. Every send posts after it sends, so a drain that finds
    /// nothing is a wake for an item an earlier drain took, and nothing is
    /// lost.
    ///
    /// # Errors
    ///
    /// [`Unposted::Gone`] once the port's thread has dropped its port;
    /// [`Unposted::Wake`] if the port refused the wake.
    pub fn send(&self, item: T) -> Result<(), Unposted<T>> {
        self.sender
            .send(item)
            .map_err(|refused| Unposted::Gone(refused.0))?;
        self.port.post(INBOX_KEY).map_err(Unposted::Wake)
    }
}

impl<T> RootPort<T> {
    /// A new port with an empty inbox.
    ///
    /// # Errors
    ///
    /// Returns the error if the port cannot be created.
    pub fn new() -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        Ok(Self {
            port: Arc::new(Port::new()?),
            sender,
            receiver,
            completions: Completions::with_capacity(COMPLETIONS_PER_WAIT),
            taken: VecDeque::new(),
            next_key: INBOX_KEY + 1,
        })
    }

    /// An inbox of this port, for another thread.
    #[must_use]
    pub fn inbox(&self) -> Inbox<T> {
        Inbox {
            sender: self.sender.clone(),
            port: Arc::clone(&self.port),
        }
    }

    /// The port, for a [`PortReader`]'s turn.
    #[must_use]
    pub fn port(&self) -> &Port {
        &self.port
    }

    /// Associates `file`, opened for overlapped I/O, under a key no other
    /// file of this port has had.
    ///
    /// # Errors
    ///
    /// Returns the error if the association fails; the file is dropped.
    pub fn associate(&mut self, file: OwnedHandle) -> io::Result<PortFile> {
        let key = self.next_key;
        self.next_key = key
            .checked_add(1)
            .ok_or_else(|| io::Error::other("every port key has been given"))?;
        self.port.associate(file, key)
    }

    /// A ring of `capacity` items, which one other thread writes
    /// ([`RingPoster`]) and this port's thread drains when its wake's
    /// completion comes ([`RingTaker::woke`]), under a key no file or other
    /// ring of this port has had.
    ///
    /// # Errors
    ///
    /// The error if every key has been given.
    pub fn ring<U>(&mut self, capacity: usize) -> io::Result<(RingPoster<U>, RingTaker<U>)> {
        let key = self.next_key;
        self.next_key = key
            .checked_add(1)
            .ok_or_else(|| io::Error::other("every port key has been given"))?;
        let (producer, consumer) = rtrb::RingBuffer::new(capacity);
        Ok((
            RingPoster {
                ring: producer,
                port: Arc::clone(&self.port),
                key,
            },
            RingTaker {
                ring: consumer,
                key,
            },
        ))
    }

    /// Waits up to `timeout`, or for ever when `None`, and returns what
    /// woke the port: one completion at a time, in the order the port gave
    /// them, or everything the inbox holds. A wake whose drain finds
    /// nothing is not returned; the wait goes on to the same time.
    ///
    /// # Errors
    ///
    /// Returns the error if the wait fails.
    pub fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Woke<T>> {
        // A timeout too long to be a time waits for ever.
        let deadline = timeout.and_then(|timeout| Instant::now().checked_add(timeout));
        loop {
            let Some(completion) = self.taken.pop_front() else {
                let left =
                    deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
                if self.port.wait(&mut self.completions, left)? == 0 {
                    return Ok(Woke::Due);
                }
                self.taken.extend(self.completions.iter());
                continue;
            };
            if !(completion.is_posted() && completion.key == INBOX_KEY) {
                return Ok(Woke::Io(completion));
            }
            let items: Vec<T> = self.receiver.try_iter().collect();
            if !items.is_empty() {
                return Ok(Woke::Inbox(items));
            }
        }
    }
}

/// Where one thread, which may not block, sends a [`RootPort`]'s thread
/// items, each waking it: the keyboard hook's way to Core
/// (`books/dev/src/reference/crates/verbatim-input-windows.md`, "Core's
/// ports"). The items wait in a bounded ring with one writer, whose push
/// takes no lock and never waits (the `rtrb` crate's), and each push posts
/// a wake with no pointer under a key of the ring's own, after which the
/// port's thread drains the ring ([`RingTaker::take`]). It is not `Clone`:
/// one thread writes it.
pub struct RingPoster<T> {
    ring: rtrb::Producer<T>,
    port: Arc<Port>,
    key: usize,
}

impl<T> std::fmt::Debug for RingPoster<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("RingPoster").finish_non_exhaustive()
    }
}

/// An item put in a ring, and whether its wake went.
#[derive(Debug)]
#[must_use = "a wake the port refused is reported by the sender"]
pub enum RingSent {
    /// The wake that has the port's thread drain the ring was posted.
    Woken,
    /// The port refused the wake, which only a system out of memory does:
    /// the item waits in the ring for the next item's wake, since every
    /// drain takes all the ring holds, and the sender reports the refusal,
    /// so that a failure of Windows' is never silent.
    Unwoken(io::Error),
}

/// Why an item was not put in a ring.
#[derive(Debug, PartialEq, Eq)]
pub enum RingRefused<T> {
    /// The ring is full, its thread not having drained it: the item is
    /// given back, to be sent again.
    Full(T),
    /// The port's thread has dropped its taker; the item is given back.
    Gone(T),
}

impl<T> RingPoster<T> {
    /// Whether the port's thread still holds the ring's taker.
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.ring.is_abandoned()
    }

    /// Puts `item` in the ring, behind every item put before it, then posts
    /// the wake that has the port's thread drain the ring. Never waits,
    /// and never logs, since the keyboard hook's thread sends: a wake the
    /// port refuses is given to the sender to report ([`RingSent`]).
    ///
    /// # Errors
    ///
    /// The item, given back, when the ring is full or its taker has gone.
    pub fn send(&mut self, item: T) -> Result<RingSent, RingRefused<T>> {
        if self.ring.is_abandoned() {
            return Err(RingRefused::Gone(item));
        }
        self.ring
            .push(item)
            .map_err(|rtrb::PushError::Full(item)| RingRefused::Full(item))?;
        Ok(match self.port.post(self.key) {
            Ok(()) => RingSent::Woken,
            Err(error) => RingSent::Unwoken(error),
        })
    }
}

/// The port's thread's end of a ring ([`RootPort::ring`]).
pub struct RingTaker<T> {
    ring: rtrb::Consumer<T>,
    key: usize,
}

impl<T> std::fmt::Debug for RingTaker<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RingTaker")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl<T> RingTaker<T> {
    /// Whether `completion` is a wake of this ring's.
    #[must_use]
    pub fn woke(&self, completion: &Completion) -> bool {
        completion.is_posted() && completion.key == self.key
    }

    /// Everything the ring holds, in the order sent: empty for a wake
    /// whose items an earlier drain took.
    pub fn take(&mut self) -> Vec<T> {
        std::iter::from_fn(|| self.ring.pop().ok()).collect()
    }
}

/// A pipe's writing end, owned by one thread and associated with that
/// thread's [`RootPort`]: every frame it is given is written, whole, in
/// order, one write in flight at a time. A write once started is always
/// finished. It is not `Send`, so it stays on the thread whose port its
/// completions reach:
///
/// ```compile_fail,E0277
/// fn sent<T: Send>() {}
/// sent::<verbatim_process::link::PipeWriter>();
/// ```
#[derive(Debug)]
pub struct PipeWriter {
    writing: Writing,
    /// Not `Send`: its write in flight completes on its owner's port, which
    /// only its owner's thread waits on.
    _owner: std::marker::PhantomData<*const ()>,
}

/// A [`PipeWriter`]'s lifecycle. Only the states that write own the slot,
/// the buffer and `OVERLAPPED` of the write in flight, so a writer that has
/// closed or failed holds no memory the kernel may still write; while a
/// write is in flight they hold only its [`InFlight`], so no other write
/// starts and its buffer is not touched.
#[derive(Debug)]
enum Writing {
    /// Nothing in flight.
    Idle { file: PortFile, slot: PipeIo },
    /// A write in flight, these frames after it.
    InFlight {
        file: PortFile,
        write: InFlight<PortFile, Writes>,
        queued: VecDeque<Vec<u8>>,
    },
    /// Closed by its owner with a write in flight: these frames are
    /// written, then the handle dropped.
    Closing {
        file: PortFile,
        write: InFlight<PortFile, Writes>,
        queued: VecDeque<Vec<u8>>,
    },
    /// Closed, everything written.
    Closed,
    /// A write failed; the handle is dropped and nothing more is written.
    Failed,
}

/// A [`PipeWriter`]'s state, as its owner may ask it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriterState {
    /// Nothing in flight.
    Idle,
    /// A write in flight.
    InFlight,
    /// Closing, its queue still being written.
    Closing,
    /// Closed, everything written.
    Closed,
    /// A write failed.
    Failed,
}

/// Why a frame was not written.
#[derive(Debug)]
pub enum Unsent {
    /// The writer was closing, closed or had failed: a defect of its
    /// owner's, which sends nothing after the end.
    Ended,
    /// The write failed; the writer has failed with it.
    Failed(io::Error),
}

impl PipeWriter {
    /// Writes `file`, associated with its owner's [`RootPort`].
    #[must_use]
    pub fn new(file: PortFile) -> Self {
        Self {
            writing: Writing::Idle {
                file,
                slot: PipeIo::new(0),
            },
            _owner: std::marker::PhantomData,
        }
    }

    /// Its state.
    #[must_use]
    pub fn state(&self) -> WriterState {
        match self.writing {
            Writing::Idle { .. } => WriterState::Idle,
            Writing::InFlight { .. } => WriterState::InFlight,
            Writing::Closing { .. } => WriterState::Closing,
            Writing::Closed => WriterState::Closed,
            Writing::Failed => WriterState::Failed,
        }
    }

    /// How many frames wait behind the write in flight: what a subscriber
    /// that reads nothing has let pile up.
    #[must_use]
    pub fn queued(&self) -> usize {
        match &self.writing {
            Writing::InFlight { queued, .. } | Writing::Closing { queued, .. } => queued.len(),
            Writing::Idle { .. } | Writing::Closed | Writing::Failed => 0,
        }
    }

    /// The key its completions carry, while it has a handle.
    #[must_use]
    pub fn key(&self) -> Option<usize> {
        match &self.writing {
            Writing::Idle { file, .. }
            | Writing::InFlight { file, .. }
            | Writing::Closing { file, .. } => Some(file.key()),
            Writing::Closed | Writing::Failed => None,
        }
    }

    /// Whether `completion` is its write's.
    #[must_use]
    pub fn owns(&self, completion: &Completion) -> bool {
        match &self.writing {
            Writing::InFlight { write, .. } | Writing::Closing { write, .. } => {
                write.owns(completion)
            }
            Writing::Idle { .. } | Writing::Closed | Writing::Failed => false,
        }
    }

    /// Writes `frame` now when nothing is in flight, else after the frames
    /// before it.
    ///
    /// # Errors
    ///
    /// [`Unsent::Ended`] once closing, closed or failed, which is logged as
    /// a defect; [`Unsent::Failed`] when the write failed, the writer having
    /// failed with it.
    pub fn send(&mut self, frame: Vec<u8>) -> Result<(), Unsent> {
        match std::mem::replace(&mut self.writing, Writing::Failed) {
            Writing::Idle { file, slot } => {
                let mut queued = VecDeque::from([frame]);
                self.write_queued(file, slot, &mut queued, false)
                    .map_err(Unsent::Failed)
            }
            Writing::InFlight {
                file,
                write,
                mut queued,
            } => {
                queued.push_back(frame);
                self.writing = Writing::InFlight {
                    file,
                    write,
                    queued,
                };
                Ok(())
            }
            ended @ (Writing::Closing { .. } | Writing::Closed | Writing::Failed) => {
                self.writing = ended;
                tracing::error!(target: verbatim_model::DEFECT_TARGET,
                    state = ?self.state(),
                    "a frame was sent to a pipe writer after its end"
                );
                Err(Unsent::Ended)
            }
        }
    }

    /// Takes `completion`, its write's ([`owns`](Self::owns)), and writes
    /// the frames queued after it; a closing writer with none left drops
    /// its handle.
    ///
    /// # Errors
    ///
    /// Returns the error of the write that failed, the writer having
    /// failed with it; or an error, the writer left as it was, when no
    /// write is in flight.
    pub fn complete(&mut self, completion: &Completion) -> io::Result<()> {
        let (file, write, mut queued, closing) =
            match std::mem::replace(&mut self.writing, Writing::Failed) {
                Writing::InFlight {
                    file,
                    write,
                    queued,
                } => (file, write, queued, false),
                Writing::Closing {
                    file,
                    write,
                    queued,
                } => (file, write, queued, true),
                other @ (Writing::Idle { .. } | Writing::Closed | Writing::Failed) => {
                    self.writing = other;
                    return Err(io::Error::other(
                        "a write's completion with no write in flight",
                    ));
                }
            };
        let slot = match write.complete(&file, completion) {
            Ok((slot, Ok(_))) => slot,
            Ok((_, Err(error))) => {
                tracing::debug!(%error, "a write failed; the pipe writer has failed");
                return Err(error);
            }
            Err(write) => {
                self.writing = if closing {
                    Writing::Closing {
                        file,
                        write,
                        queued,
                    }
                } else {
                    Writing::InFlight {
                        file,
                        write,
                        queued,
                    }
                };
                return Err(io::Error::other("a completion that is not the write's"));
            }
        };
        self.write_queued(file, slot, &mut queued, closing)
    }

    /// Closes it: at once when nothing is in flight, else once the frames
    /// queued are written. Closing a writer that is closing, closed or has
    /// failed does nothing.
    pub fn close(&mut self) {
        self.writing = match std::mem::replace(&mut self.writing, Writing::Failed) {
            Writing::Idle { file, slot } => {
                drop((file, slot));
                Writing::Closed
            }
            Writing::InFlight {
                file,
                write,
                queued,
            } => Writing::Closing {
                file,
                write,
                queued,
            },
            other @ (Writing::Closing { .. } | Writing::Closed | Writing::Failed) => other,
        };
    }

    /// Writes `queued` in order until a write pends or none is left, and
    /// sets the state that follows: in flight or closing while one pends,
    /// else idle, or closed when `closing`.
    fn write_queued(
        &mut self,
        file: PortFile,
        mut slot: PipeIo,
        queued: &mut VecDeque<Vec<u8>>,
        closing: bool,
    ) -> io::Result<()> {
        while let Some(frame) = queued.pop_front() {
            slot = match slot.write(&file, &frame) {
                Started::Done(slot, moved) if moved == frame.len() => slot,
                Started::Done(_, moved) => {
                    tracing::warn!(
                        moved,
                        length = frame.len(),
                        "a write took part of a frame; the pipe writer has failed"
                    );
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "a write took part of a frame",
                    ));
                }
                Started::Pending(write) => {
                    let queued = std::mem::take(queued);
                    self.writing = if closing {
                        Writing::Closing {
                            file,
                            write,
                            queued,
                        }
                    } else {
                        Writing::InFlight {
                            file,
                            write,
                            queued,
                        }
                    };
                    return Ok(());
                }
                Started::Failed(_, error) => {
                    tracing::debug!(%error, "a write failed; the pipe writer has failed");
                    return Err(error);
                }
            };
        }
        self.writing = if closing {
            drop((file, slot));
            Writing::Closed
        } else {
            Writing::Idle { file, slot }
        };
        Ok(())
    }
}

/// A frame whose body did not decode as the message expected.
#[derive(Debug)]
pub struct Undecoded(pub String);

/// `message` as a frame, its body JSON, with no raw section.
///
/// # Errors
///
/// Returns the error if the message cannot be written as JSON, or is
/// larger than a frame may be.
pub fn encode<M: Serialize>(message: &M) -> io::Result<Vec<u8>> {
    let mut frame = Vec::new();
    put_frame(&mut frame, |body| {
        serde_json::to_writer(body, message).map_err(io::Error::other)
    })?;
    Ok(frame)
}

/// The message a frame's parts hold.
///
/// # Errors
///
/// Returns [`Undecoded`] when the frame has a raw section or its body is
/// not the message.
pub fn decode<M: DeserializeOwned>(parts: Parts<'_>) -> Result<M, Undecoded> {
    let body = parts
        .without_raw()
        .map_err(|error| Undecoded(error.to_string()))?;
    serde_json::from_slice(body).map_err(|error| Undecoded(error.to_string()))
}

/// How a pipe's frames are decoded: as the message of the pair its peer
/// writes, turned into the one type Core's inbox takes.
pub type Decode<M> = fn(Parts<'_>) -> Result<M, Undecoded>;

/// An item of Core's I/O thread's inbox: what has it read a peer's message
/// pipe, or stop.
#[derive(Debug)]
pub enum ReadControl<M> {
    /// Read this peer's message pipe, Core's end, opened for overlapped
    /// I/O, decoding each frame by its peer's pair, where it is read.
    Open(PeerGeneration, OwnedHandle, Decode<M>),
    /// Stop reading this peer's pipe: its read in flight is cancelled and
    /// its handle dropped.
    Close(PeerGeneration),
}

/// What Core's I/O thread read from a peer, sent to Core's inbox in the
/// order read.
#[derive(Debug, PartialEq, Eq)]
pub enum Arrived<M> {
    /// A message.
    Message(PeerGeneration, M),
    /// A frame that did not decode as a message.
    Undecoded(PeerGeneration),
    /// The pipe ended, after every frame the peer wrote before its end.
    Ended(PeerGeneration),
}

/// Core's inbox has gone, so nothing read can be handed on.
#[derive(Debug)]
pub struct CoreGone;

/// The message pipes Core's I/O thread reads, by generation: its own
/// record, written only by it, from its inbox's [`ReadControl`] items and
/// each pipe's end. Every frame read is decoded once, by its pipe's
/// [`Decode`], and sent to Core's inbox as an [`Arrived`] in the order
/// read, a pipe's end after its last frame.
pub struct ReadSet<M, T> {
    /// By port key, which is never used twice.
    pipes: BTreeMap<usize, Pipe<M>>,
    out: Inbox<T>,
}

/// A pipe of a [`ReadSet`].
enum Pipe<M> {
    /// Read, its frames decoded by `decode` and handed on.
    Reading {
        generation: PeerGeneration,
        reader: PortReader,
        decode: Decode<M>,
    },
    /// Closed with a read in flight, kept until the read's completion
    /// comes; nothing it brings is handed on.
    Cancelled { reader: PortReader },
}

impl<M, T: From<Arrived<M>>> ReadSet<M, T> {
    /// An empty set, handing what it reads to `out`, Core's inbox.
    #[must_use]
    pub const fn new(out: Inbox<T>) -> Self {
        Self {
            pipes: BTreeMap::new(),
            out,
        }
    }

    /// Whether it reads `generation`'s pipe.
    #[must_use]
    pub fn holds(&self, generation: PeerGeneration) -> bool {
        self.pipes.values().any(
            |pipe| matches!(pipe, Pipe::Reading { generation: held, .. } if *held == generation),
        )
    }

    /// Runs the I/O thread on `port` until Core's inbox has gone.
    ///
    /// # Errors
    ///
    /// Returns the error if the port's wait fails.
    pub fn serve(mut self, port: &mut RootPort<ReadControl<M>>) -> io::Result<()> {
        loop {
            let turned = match port.wait(None)? {
                Woke::Inbox(items) => items
                    .into_iter()
                    .try_for_each(|item| self.control(port, item)),
                Woke::Io(completion) => self.io(port, &completion),
                Woke::Due => Ok(()),
            };
            if turned.is_err() {
                return Ok(());
            }
        }
    }

    /// Acts on one item of the I/O thread's inbox.
    ///
    /// # Errors
    ///
    /// [`CoreGone`] once Core's inbox has gone.
    pub fn control(
        &mut self,
        port: &mut RootPort<ReadControl<M>>,
        item: ReadControl<M>,
    ) -> Result<(), CoreGone> {
        match item {
            ReadControl::Open(generation, pipe, decode) => match port.associate(pipe) {
                Ok(file) => {
                    let key = file.key();
                    self.pipes.insert(
                        key,
                        Pipe::Reading {
                            generation,
                            reader: PortReader::new(file),
                            decode,
                        },
                    );
                    if let Err(error) = port.port().post(key) {
                        tracing::warn!(?generation, %error, "a peer's pipe could not start reading");
                        self.pipes.remove(&key);
                        return self.hand_on(Arrived::Ended(generation));
                    }
                    Ok(())
                }
                Err(error) => {
                    tracing::warn!(?generation, %error, "a peer's pipe could not join the port");
                    self.hand_on(Arrived::Ended(generation))
                }
            },
            ReadControl::Close(generation) => {
                let key = self.pipes.iter().find_map(|(key, pipe)| match pipe {
                    Pipe::Reading {
                        generation: held, ..
                    } if *held == generation => Some(*key),
                    Pipe::Reading { .. } | Pipe::Cancelled { .. } => None,
                });
                if let Some(key) = key
                    && let Some(Pipe::Reading { mut reader, .. }) = self.pipes.remove(&key)
                    && reader.cancel()
                {
                    self.pipes.insert(key, Pipe::Cancelled { reader });
                }
                Ok(())
            }
        }
    }

    /// Takes one completion, or a wake posted with a pipe's key.
    ///
    /// # Errors
    ///
    /// [`CoreGone`] once Core's inbox has gone.
    pub fn io(
        &mut self,
        port: &RootPort<ReadControl<M>>,
        completion: &Completion,
    ) -> Result<(), CoreGone> {
        let Some(pipe) = self.pipes.get_mut(&completion.key) else {
            if !completion.is_posted() {
                tracing::error!(target: verbatim_model::DEFECT_TARGET,
                    key = completion.key,
                    "a completion for no pipe Core's I/O thread reads"
                );
            }
            // A wake posted for a pipe since closed.
            return Ok(());
        };
        match pipe {
            Pipe::Cancelled { reader } => {
                if reader.settle(completion) {
                    self.pipes.remove(&completion.key);
                }
                Ok(())
            }
            Pipe::Reading {
                generation,
                reader,
                decode,
            } => {
                let (generation, decode) = (*generation, *decode);
                let out = &self.out;
                let mut gone = false;
                let reading = reader.take(completion, port.port(), |parts| {
                    let arrived = match decode(parts) {
                        Ok(message) => Arrived::Message(generation, message),
                        Err(Undecoded(error)) => {
                            tracing::warn!(?generation, %error, "a peer's frame did not decode");
                            Arrived::Undecoded(generation)
                        }
                    };
                    handed(out.send(arrived.into())).map_err(|CoreGone| {
                        gone = true;
                        io::Error::other("Core's inbox has gone")
                    })
                });
                if gone {
                    return Err(CoreGone);
                }
                match reading {
                    Reading::Waiting | Reading::Yielded => Ok(()),
                    Reading::Ended(ended) => {
                        if let Err(error) = ended {
                            tracing::warn!(?generation, %error, "a peer's pipe ended with a fault");
                        }
                        self.pipes.remove(&completion.key);
                        self.hand_on(Arrived::Ended(generation))
                    }
                }
            }
        }
    }

    fn hand_on(&self, arrived: Arrived<M>) -> Result<(), CoreGone> {
        handed(self.out.send(arrived.into()))
    }
}

/// What a send to Core's inbox says of Core: gone only when its thread has
/// dropped the port. A refused wake leaves the item on the channel, for
/// Core's next wake to drain, and is logged as a fault.
fn handed<T>(sent: Result<(), Unposted<T>>) -> Result<(), CoreGone> {
    match sent {
        Ok(()) => Ok(()),
        Err(Unposted::Gone(_)) => Err(CoreGone),
        Err(Unposted::Wake(error)) => {
            tracing::error!(%error, "Core's port refused a wake; the item waits for its next");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;
