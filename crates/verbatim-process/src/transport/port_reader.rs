//! Reading a pipe's frames through a completion port.

use std::io;

use verbatim_log::{self as log, Category};

use super::blocking::read_size;
use super::frame::{HEADER_END, Lengths, MAX_HEADER_BYTES, Parts, invalid, parse_header};
use crate::overlapped::{Completion, InFlight, PipeIo, Port, PortFile, Reads, Started};

/// How many reads that complete at once a [`PortReader`] makes in one turn
/// before it lets the rest of its port have one.
const READS_PER_TURN: usize = 16;

/// An overlapped end read through a completion port by the thread serving
/// the port, one read in flight, each frame's parts handed out whole and in
/// order (`books/dev/src/reference/crates/verbatim-process.md`, "Why the transport is built this way"). A read
/// asks for the pipe's buffer while the next frame's length is unknown, and
/// for the whole rest of a frame once it is known, so a large frame is read
/// in one read into a buffer of its size, however the pipe driver splits
/// it. The end of the pipe between frames ends the reading; inside a frame
/// it is an error, never a message.
pub struct PortReader {
    file: PortFile,
    slot: ReadSlot<PortFile>,
    /// Bytes read and not yet handed out: the start of a frame whose rest
    /// has not arrived.
    pending: Vec<u8>,
}

/// A reader's one slot, by what it is doing.
pub(super) enum ReadSlot<F> {
    /// No read in flight.
    Idle(PipeIo),
    /// A read in flight.
    Reading(InFlight<F, Reads>),
    /// The reading ended: the slot is dropped, and nothing more is read.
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
    /// Reads kept completing at once, so the reader posted its key to its
    /// port, to go on after whatever else waits there.
    Yielded,
    /// The reading ended, with nothing in flight: `Ok` when the writer
    /// closed its end between frames; the error when the pipe failed, ended
    /// inside a frame, or brought something that is not a frame, or when
    /// the caller refused a frame.
    Ended(io::Result<()>),
}

impl PortReader {
    /// Reads `file`, a pipe end associated with a port. Nothing is read
    /// until the first [`take`](Self::take).
    #[must_use]
    pub fn new(file: PortFile) -> Self {
        Self {
            file,
            slot: ReadSlot::Idle(PipeIo::new(read_size())),
            pending: Vec::new(),
        }
    }

    /// The key its completions carry.
    #[must_use]
    pub fn key(&self) -> usize {
        self.file.key()
    }

    /// Cancels the read in flight, if one is, and returns whether one was:
    /// its completion then still comes through the port, and the reader is
    /// kept until [`settle`](Self::settle) takes it. A reader with no read
    /// in flight may be dropped at once.
    pub fn cancel(&mut self) -> bool {
        match &self.slot {
            ReadSlot::Reading(reading) => {
                reading.cancel(&self.file);
                true
            }
            ReadSlot::Idle(_) | ReadSlot::Ended => false,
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
            other @ (ReadSlot::Idle(_) | ReadSlot::Ended) => {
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
    /// frame `frame` refuses ends the reading with its error.
    pub fn take(
        &mut self,
        completion: &Completion,
        port: &Port,
        mut frame: impl FnMut(Parts<'_>) -> io::Result<()>,
    ) -> Reading {
        let (mut slot, mut done) = match std::mem::replace(&mut self.slot, ReadSlot::Ended) {
            ReadSlot::Reading(reading) if completion.is_posted() => {
                self.slot = ReadSlot::Reading(reading);
                return Reading::Waiting;
            }
            ReadSlot::Reading(reading) => match reading.complete(&self.file, completion) {
                Ok((slot, done)) => (slot, Some(done)),
                Err(reading) => {
                    self.slot = ReadSlot::Reading(reading);
                    return Self::foreign(completion);
                }
            },
            ReadSlot::Idle(slot) if completion.is_posted() => (slot, None),
            ReadSlot::Idle(slot) => {
                self.slot = ReadSlot::Idle(slot);
                return Self::foreign(completion);
            }
            ReadSlot::Ended => return Reading::Ended(Err(reading_ended())),
        };
        let mut reads = 0;
        loop {
            if let Some(done) = done.take() {
                let handed = match done {
                    Ok(0) => return Reading::Ended(self.end()),
                    Ok(_) => self.hand_out(&slot, &mut frame),
                    Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
                        return Reading::Ended(self.end());
                    }
                    Err(error) => Err(error),
                };
                if let Err(error) = handed {
                    return Reading::Ended(Err(error));
                }
            }
            if reads == READS_PER_TURN {
                return match port.post(self.file.key()) {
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

    /// A completion that is not this reader's read's, logged as a defect;
    /// the reader is left as it was.
    fn foreign(completion: &Completion) -> Reading {
        log::defect!(
            Category::Processes,
            key = completion.key,
            "a completion that is not this reader's"
        );
        Reading::Waiting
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
