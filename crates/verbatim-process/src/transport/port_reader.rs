//! Reading a pipe's frames through a completion port.

use std::io;

use verbatim_log::{self as log, Category};

use super::blocking::read_size;
use super::frame::{HEADER_END, Lengths, MAX_HEADER_BYTES, Parts, invalid, parse_header};
use crate::overlapped::{Completion, InFlight, PipeIo, PortFile, Reads, Started, Wakes};
use crate::port_queue::PortQueue;

/// How many reads that complete at once a [`PortReader`] makes in one turn
/// before it lets the rest of its port have one.
const READS_PER_TURN: usize = 16;

/// An overlapped end read through a completion port by the thread serving
/// the port, one read in flight, each frame's parts handed out whole and in
/// order.
/// [`take`](Self::take) reads on by itself while reads complete at once;
/// [`take_one`](Self::take_one) and [`read_on`](Self::read_on), for a
/// [`PortQueue`]'s file, part one read's frames from the next read. A read
/// asks for the pipe's buffer while the next frame's length is unknown, and
/// for the whole rest of a frame once it is known, so a large frame is read
/// in one read into a buffer of its size, however the pipe driver splits
/// it. The end of the pipe between frames ends the reading; inside a frame
/// it is an error, never a message.
pub struct PortReader {
    file: PortFile,
    slot: ReadSlot,
    /// Bytes read and not yet handed out: the start of a frame whose rest
    /// has not arrived.
    pending: Vec<u8>,
}

/// A [`PortReader`]'s one slot, by what it is doing.
enum ReadSlot {
    /// No read in flight.
    Idle(PipeIo),
    /// A read in flight.
    Reading(InFlight<PortFile, Reads>),
    /// A read [`PortReader::read_on`] started completed at once, and went as
    /// it says: what it brought is in the slot, handed on once the wake
    /// posted for it is taken.
    Kept(PipeIo, io::Result<usize>),
    /// The reading ended: the slot is dropped, and nothing more is read.
    Ended,
}

/// What a completion means to a [`PortReader`] ([`PortReader::over`]).
enum Turn {
    /// No read is in flight: the slot, and how the read that ended went,
    /// if one did.
    Over(PipeIo, Option<io::Result<usize>>),
    /// It ends nothing of this reader's, which is left as it was.
    NotOurs,
    /// The reading had already ended.
    Ended,
}

/// The error of a reader asked to read after its reading ended.
pub(super) fn reading_ended() -> io::Error {
    io::Error::other("the reading had already ended")
}

/// What became of a [`PortReader`] in a turn.
#[derive(Debug)]
pub enum Reading {
    /// A read is in flight; its completion will come through the port.
    Waiting,
    /// Reads kept completing at once, or the one [`PortReader::read_on`]
    /// started did, so the reader posted its key to its port, to go on after
    /// whatever else waits there.
    Yielded,
    /// The reading ended, with nothing in flight: `Ok` when the writer
    /// closed its end between frames; the error when the pipe failed, ended
    /// inside a frame, or brought something that is not a frame, or when
    /// the caller refused a frame.
    Ended(io::Result<()>),
}

/// What became of a [`PortReader`] in [`PortReader::take_one`].
#[derive(Debug)]
pub enum Took {
    /// The pipe is open: [`PortReader::read_on`] starts its next read, if
    /// none is in flight.
    Open,
    /// The reading ended, as [`Reading::Ended`] says.
    Ended(io::Result<()>),
}

impl PortReader {
    /// Reads `file`, a pipe end associated with a port. Nothing is read
    /// until the first [`take`](Self::take) or
    /// [`read_on`](Self::read_on).
    #[must_use]
    pub fn new(file: PortFile) -> Self {
        Self {
            file,
            slot: ReadSlot::Idle(PipeIo::new(read_size())),
            pending: Vec::new(),
        }
    }

    /// The file it reads, for a wake posted under its key ([`Wakes::wake`]).
    #[must_use]
    pub const fn file(&self) -> &PortFile {
        &self.file
    }

    /// The key its completions carry.
    #[must_use]
    pub fn key(&self) -> usize {
        self.file.key()
    }

    /// Cancels the read in flight, if one is, and returns whether one was:
    /// its completion then still comes through the port, and the reader is
    /// kept until [`settle`](Self::settle) takes it. A reader with no read
    /// in flight may be dropped at once, and a wake it posted then comes for
    /// no reader.
    pub fn cancel(&mut self) -> bool {
        match &self.slot {
            ReadSlot::Reading(reading) => {
                reading.cancel(&self.file);
                true
            }
            ReadSlot::Idle(_) | ReadSlot::Kept(..) | ReadSlot::Ended => false,
        }
    }

    /// Takes `completion`, the cancelled read's, dropping whatever it read:
    /// whether it was this reader's read, after which nothing is in flight,
    /// the reading has ended, and the reader may be dropped.
    pub fn settle(&mut self, completion: &Completion) -> bool {
        match std::mem::replace(&mut self.slot, ReadSlot::Ended) {
            // Cancelled or completed first, the read is over either way,
            // and what it brought belongs to a pipe no longer read.
            ReadSlot::Reading(reading) => match reading.complete(&self.file, completion) {
                Ok(_) => true,
                Err(reading) => {
                    self.slot = ReadSlot::Reading(reading);
                    false
                }
            },
            other @ (ReadSlot::Idle(_) | ReadSlot::Kept(..) | ReadSlot::Ended) => {
                self.slot = other;
                false
            }
        }
    }

    /// Takes a turn on `completion`, carrying this reader's key: its read's
    /// completion, or a wake posted with its key, which starts the reading
    /// (or goes on with it after [`Reading::Yielded`]) unless a read is
    /// already in flight. Hands `frame` the parts of each whole frame read,
    /// in order, and reads on while reads complete at once, until one
    /// waits, `READS_PER_TURN` have been made, or the reading ends. A
    /// frame `frame` refuses ends the reading with its error. `port` is the
    /// port, or the queue on it, its file joined.
    pub fn take(
        &mut self,
        completion: &Completion,
        port: &impl Wakes,
        mut frame: impl FnMut(Parts<'_>) -> io::Result<()>,
    ) -> Reading {
        let (mut slot, mut done) = match self.over(completion) {
            Turn::Over(slot, done) => (slot, done),
            Turn::NotOurs => return Reading::Waiting,
            Turn::Ended => return Reading::Ended(Err(reading_ended())),
        };
        let mut reads = 0;
        loop {
            if let Some(done) = done.take()
                && let Some(ended) = self.hand_on(&slot, done, &mut frame)
            {
                return Reading::Ended(ended);
            }
            if reads == READS_PER_TURN {
                return match port.wake(&self.file) {
                    Ok(()) => {
                        self.slot = ReadSlot::Idle(slot);
                        Reading::Yielded
                    }
                    Err(error) => Reading::Ended(Err(error)),
                };
            }
            reads = reads.saturating_add(1);
            let wanted = self.wanted();
            match slot.read_up_to(&self.file, wanted) {
                Started::Pending(reading) => {
                    self.slot = ReadSlot::Reading(reading);
                    return Reading::Waiting;
                }
                Started::Done(idle, moved) => {
                    slot = idle;
                    done = Some(Ok(moved));
                }
                Started::Failed(idle, error) => {
                    slot = idle;
                    done = Some(Err(error));
                }
            }
        }
    }

    /// Takes one read's turn on `completion`, carrying this reader's key:
    /// its read's completion, or the wake [`read_on`](Self::read_on) posted
    /// for a read that completed at once. Hands `frame` the parts of each
    /// whole frame that read completed, in order, and starts no other read:
    /// the caller reads on when it is ready to. A frame `frame` refuses ends
    /// the reading with its error.
    pub fn take_one(
        &mut self,
        completion: &Completion,
        mut frame: impl FnMut(Parts<'_>) -> io::Result<()>,
    ) -> Took {
        let (slot, done) = match self.over(completion) {
            Turn::Over(slot, done) => (slot, done),
            Turn::NotOurs => return Took::Open,
            Turn::Ended => return Took::Ended(Err(reading_ended())),
        };
        if let Some(done) = done
            && let Some(ended) = self.hand_on(&slot, done, &mut frame)
        {
            return Took::Ended(ended);
        }
        self.slot = ReadSlot::Idle(slot);
        Took::Open
    }

    /// Starts the next read, the first included, of a reader whose file is
    /// one of `queue`'s, handing nothing on: what the read brings comes at a
    /// later wait on `queue`, for [`take_one`](Self::take_one). A read that
    /// completes at once, whose completion skips the port, is kept with what
    /// it brought, an end or an error too, and the reader's key is posted
    /// ([`Reading::Yielded`]). So whatever was posted to `queue` before is
    /// taken first, and an item is never behind more than one read a file.
    /// While a read is in flight or kept it starts none.
    pub fn read_on<T: Send>(&mut self, queue: &PortQueue<T>) -> Reading {
        let slot = match std::mem::replace(&mut self.slot, ReadSlot::Ended) {
            ReadSlot::Idle(slot) => slot,
            ReadSlot::Reading(reading) => {
                self.slot = ReadSlot::Reading(reading);
                return Reading::Waiting;
            }
            ReadSlot::Kept(slot, done) => {
                self.slot = ReadSlot::Kept(slot, done);
                return Reading::Yielded;
            }
            ReadSlot::Ended => return Reading::Ended(Err(reading_ended())),
        };
        let wanted = self.wanted();
        let (slot, done) = match slot.read_up_to(&self.file, wanted) {
            Started::Pending(reading) => {
                self.slot = ReadSlot::Reading(reading);
                return Reading::Waiting;
            }
            Started::Done(slot, moved) => (slot, Ok(moved)),
            Started::Failed(slot, error) => (slot, Err(error)),
        };
        match queue.wake(&self.file) {
            Ok(()) => {
                self.slot = ReadSlot::Kept(slot, done);
                Reading::Yielded
            }
            Err(error) => Reading::Ended(Err(error)),
        }
    }

    /// The slot of the read `completion` says is over, with its outcome,
    /// taken out of the reader, which is left ended until the caller puts it
    /// back.
    fn over(&mut self, completion: &Completion) -> Turn {
        match std::mem::replace(&mut self.slot, ReadSlot::Ended) {
            ReadSlot::Reading(reading) if completion.is_posted() => {
                self.slot = ReadSlot::Reading(reading);
                Turn::NotOurs
            }
            ReadSlot::Reading(reading) => match reading.complete(&self.file, completion) {
                Ok((slot, done)) => Turn::Over(slot, Some(done)),
                Err(reading) => {
                    self.slot = ReadSlot::Reading(reading);
                    Self::foreign(completion);
                    Turn::NotOurs
                }
            },
            ReadSlot::Kept(slot, done) if completion.is_posted() => Turn::Over(slot, Some(done)),
            ReadSlot::Idle(slot) if completion.is_posted() => Turn::Over(slot, None),
            other @ (ReadSlot::Idle(_) | ReadSlot::Kept(..)) => {
                self.slot = other;
                Self::foreign(completion);
                Turn::NotOurs
            }
            ReadSlot::Ended => Turn::Ended,
        }
    }

    /// Hands `frame` what a read into `slot` that went as `done` completed;
    /// how the reading ended, if it did.
    fn hand_on(
        &mut self,
        slot: &PipeIo,
        done: io::Result<usize>,
        frame: &mut impl FnMut(Parts<'_>) -> io::Result<()>,
    ) -> Option<io::Result<()>> {
        match done {
            Ok(0) => Some(self.end()),
            Ok(_) => self.hand_out(slot, frame).err().map(Err),
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Some(self.end()),
            Err(error) => Some(Err(error)),
        }
    }

    /// A completion that is not this reader's read's, logged as a defect;
    /// the reader is left as it was.
    fn foreign(completion: &Completion) {
        log::defect!(
            Category::Processes,
            key = completion.key,
            "a completion that is not this reader's"
        );
    }

    /// How much the next read asks for: the rest of the frame begun, when
    /// its length is known and more than the pipe's buffer.
    fn wanted(&self) -> usize {
        match frame_bounds(&self.pending) {
            Ok(Some((header, lengths))) => header
                .saturating_add(lengths.whole())
                .saturating_sub(self.pending.len())
                .max(read_size()),
            _ => read_size(),
        }
    }

    /// Hands out every frame the last read completed, each lent, keeping
    /// the start of the next.
    fn hand_out(
        &mut self,
        slot: &PipeIo,
        frame: &mut impl FnMut(Parts<'_>) -> io::Result<()>,
    ) -> io::Result<()> {
        let data = slot.data()?;
        if self.pending.is_empty() {
            let rest = whole_frames(data, frame)?;
            self.pending.extend_from_slice(rest);
        } else {
            self.pending.extend_from_slice(data);
            take_whole_frames(&mut self.pending, frame)?;
        }
        if self.pending.is_empty() && self.pending.capacity() > read_size() {
            // A large frame's memory, given back.
            self.pending = Vec::new();
        }
        Ok(())
    }

    /// The writer closed its end: a clean end between frames, an error
    /// inside one.
    fn end(&self) -> io::Result<()> {
        if self.pending.is_empty() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the pipe ended inside a frame",
            ))
        }
    }
}

/// Hands `frame` the parts of every whole frame at the start of `bytes`, in
/// order, and returns the bytes after them.
fn whole_frames<'b>(
    bytes: &'b [u8],
    frame: &mut impl FnMut(Parts<'_>) -> io::Result<()>,
) -> io::Result<&'b [u8]> {
    let mut rest = bytes;
    while let Some((header, lengths)) = frame_bounds(rest)? {
        let Some((framed, after)) = header
            .checked_add(lengths.whole())
            .and_then(|whole| rest.split_at_checked(whole))
        else {
            break;
        };
        let (body, raw) = framed
            .get(header..)
            .and_then(|contents| contents.split_at_checked(lengths.body))
            .ok_or_else(|| invalid("a frame shorter than its header says"))?;
        frame(Parts {
            body,
            raw: lengths.raw.map(|_| raw),
        })?;
        rest = after;
    }
    Ok(rest)
}

/// Hands `frame` the parts of every whole frame at the start of `pending`,
/// in order, and drops them from it; returns whether there were any.
pub(super) fn take_whole_frames(
    pending: &mut Vec<u8>,
    frame: &mut impl FnMut(Parts<'_>) -> io::Result<()>,
) -> io::Result<bool> {
    let kept = whole_frames(pending, frame)?.len();
    // `kept` is the length of a tail of `pending`, so never more.
    let used = pending
        .len()
        .checked_sub(kept)
        .ok_or_else(|| io::Error::other("the bytes after whole frames outran their buffer"))?;
    pending.drain(..used);
    Ok(used > 0)
}

/// The length of the header of the frame `bytes` starts with, and the
/// lengths it gives, once the header is whole; `None` before.
pub(super) fn frame_bounds(bytes: &[u8]) -> io::Result<Option<(usize, Lengths)>> {
    let window = bytes.get(..MAX_HEADER_BYTES).unwrap_or(bytes);
    let header = (HEADER_END.len()..=window.len()).find_map(|end| {
        window
            .get(..end)
            .filter(|header| header.ends_with(HEADER_END))
    });
    match header {
        Some(header) => parse_header(header).map(|length| Some((header.len(), length))),
        None if bytes.len() >= MAX_HEADER_BYTES => Err(invalid("a frame's header is too long")),
        None => Ok(None),
    }
}
