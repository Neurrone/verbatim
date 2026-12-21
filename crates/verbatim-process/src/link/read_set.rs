//! The set of message pipes Core's I/O thread reads.

use std::collections::BTreeMap;
use std::io;
use std::os::windows::io::OwnedHandle;

use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::{PeerGeneration, UndecodedFrame};
use verbatim_recording::ids::Places;
use verbatim_recording::recorder::HandOff;
use verbatim_recording::recorder::{Carrier, Hands as _, Recorder, Stamped, carrier};

use super::root_port::{Inbox, RootPort, Unposted, Woke};
use super::{Decode, Undecoded};
use crate::overlapped::Completion;
use crate::transport::{PortReader, Reading};

/// An item of Core's I/O thread's inbox: what has it read a peer's message
/// pipe, or stop.
#[derive(Debug)]
pub enum ReadControl<M> {
    /// Read this peer's message pipe, Core's end, opened for overlapped
    /// I/O, decoding each frame by its peer's pair, where it is read, and
    /// writing each message's `receive` line at its place while Core
    /// records.
    Open(PeerGeneration, OwnedHandle, Decode<M>, Option<Places>),
    /// Stop reading this peer's pipe: its read in flight is cancelled and
    /// its handle dropped.
    Close(PeerGeneration),
}

/// What Core's I/O thread read from a peer, sent to Core's inbox in the
/// order read. `E` is the form its end has, an item of Core's inbox, so
/// that the end's `send` line is read back as any other item's.
#[derive(Debug, PartialEq, Eq)]
pub enum Arrived<M, E> {
    /// A message, stamped by its `receive` line.
    Message(PeerGeneration, Stamped<M>),
    /// A frame that did not decode as a message, stamped by its `receive`
    /// line.
    Undecoded(Stamped<UndecodedFrame>),
    /// The pipe ended, after every frame the peer wrote before its end,
    /// stamped by its `send` line.
    Ended(Stamped<E>),
}

/// Core's inbox has gone, so nothing read can be handed on.
#[derive(Debug)]
pub struct CoreGone;

/// The message pipes Core's I/O thread reads, by generation: its own
/// record, written only by it, from its inbox's [`ReadControl`] items and
/// each pipe's end. Every frame read is decoded once, by its pipe's
/// [`Decode`], and sent to Core's inbox as an [`Arrived`] in the order
/// read, a pipe's end after its last frame.
pub struct ReadSet<M, E, T> {
    /// By port key, which is never used twice.
    pub(super) pipes: BTreeMap<usize, Pipe<M>>,
    out: Inbox<T>,
    /// What writes each message's `receive` line.
    messages: Carrier<carrier::Pipe>,
    /// What writes each end's `send` line.
    ends: Carrier<carrier::Inbox>,
    /// The item that says a peer's pipe ended.
    ended: fn(PeerGeneration) -> E,
}

/// A pipe of a [`ReadSet`].
pub(super) enum Pipe<M> {
    /// Read, its frames decoded by `decode` and handed on.
    Reading {
        generation: PeerGeneration,
        reader: PortReader,
        decode: Decode<M>,
        /// The pipe's places, while Core records.
        places: Option<Places>,
    },
    /// Closed with a read in flight, kept until the read's completion
    /// comes; nothing it brings is handed on.
    Cancelled { reader: PortReader },
}

impl<M: HandOff, E: HandOff, T: From<Arrived<M, E>>> ReadSet<M, E, T> {
    /// An empty set, handing what it reads to `out`, Core's inbox, a
    /// pipe's end as the item `ended` makes, and recording to `recorder`.
    #[must_use]
    pub const fn new(
        out: Inbox<T>,
        recorder: &'static Recorder,
        ended: fn(PeerGeneration) -> E,
    ) -> Self {
        Self {
            pipes: BTreeMap::new(),
            out,
            messages: Carrier::of(recorder),
            ends: Carrier::of(recorder),
            ended,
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
            ReadControl::Open(generation, pipe, decode, places) => match port.associate(pipe) {
                Ok(file) => {
                    let key = file.key();
                    self.pipes.insert(
                        key,
                        Pipe::Reading {
                            generation,
                            reader: PortReader::new(file),
                            decode,
                            places,
                        },
                    );
                    if let Err(error) = port.port().post(key) {
                        log::warning!(
                            Category::Processes,
                            ?generation, %error, "a peer's pipe could not start reading"
                        );
                        self.pipes.remove(&key);
                        return self.hand_on_end(generation);
                    }
                    Ok(())
                }
                Err(error) => {
                    log::warning!(
                        Category::Processes,
                        ?generation, %error, "a peer's pipe could not join the port"
                    );
                    self.hand_on_end(generation)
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
                log::defect!(
                    Category::Processes,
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
                places,
            } => {
                let (generation, decode) = (*generation, *decode);
                let out = &self.out;
                let mut gone = false;
                let (messages, ends) = (self.messages, self.ends);
                let reading = reader.take(completion, port.port(), |parts| {
                    let body = parts.body;
                    let arrived = match decode(parts) {
                        // A pipe with no places is read while Core does not
                        // record, so the send writes nothing.
                        Ok(message) => Arrived::Message(
                            generation,
                            match places.as_mut() {
                                Some(places) => messages.receive(places.next_place(), message),
                                None => ends.send(message),
                            },
                        ),
                        Err(Undecoded(error)) => {
                            log::warning!(
                                Category::Processes,
                                ?generation, %error, "a peer's frame did not decode"
                            );
                            // Its place is counted, so that the sender's
                            // `send` is matched; its body kept as text.
                            let frame = UndecodedFrame {
                                generation,
                                undecoded: String::from_utf8_lossy(body).into_owned(),
                            };
                            Arrived::Undecoded(match places.as_mut() {
                                Some(places) => messages.receive(places.next_place(), frame),
                                None => ends.send(frame),
                            })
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
                            log::warning!(
                                Category::Processes,
                                ?generation, %error, "a peer's pipe ended with a fault"
                            );
                        }
                        self.pipes.remove(&completion.key);
                        self.hand_on_end(generation)
                    }
                }
            }
        }
    }

    fn hand_on_end(&self, generation: PeerGeneration) -> Result<(), CoreGone> {
        let ended = self.ends.send((self.ended)(generation));
        handed(self.out.send(Arrived::Ended(ended).into()))
    }
}

/// What a send to Core's inbox says of Core: gone only when its thread has
/// dropped the port. A refused wake leaves the item on the channel, for
/// Core's next wake to drain, and is logged as a fault.
pub(super) fn handed<T>(sent: Result<(), Unposted<T>>) -> Result<(), CoreGone> {
    match sent {
        Ok(()) => Ok(()),
        Err(Unposted::Gone(_)) => Err(CoreGone),
        Err(Unposted::Wake(error)) => {
            log::error!(
                Category::Processes,
                %error, "Core's port refused a wake; the item waits for its next"
            );
            Ok(())
        }
    }
}
