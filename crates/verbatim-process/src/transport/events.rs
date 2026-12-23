//! Reading and writing a pipe by waiting on its event with others.

use std::io;
use std::os::windows::io::OwnedHandle;
use std::sync::Arc;

use verbatim_log::{self as log, Category};

use super::frame::Parts;
use super::port_reader::{frame_bounds, reading_ended, take_whole_frames};
use crate::event::Event;
use crate::overlapped::{EventFile, InFlight, PipeIo, Reads, Started, Writes};

/// An overlapped end read by a thread that waits on its event together
/// with other events ([`crate::event::wait_any`]), one read in flight, each
/// frame's parts handed out whole and in order: how the synth thread reads
/// its host's frames, and a synthesizer host Core's commands.
/// As a
/// [`PortReader`](super::port_reader::PortReader) does, a read asks for `read_size` bytes while the next
/// frame's length is unknown and for the whole rest of a frame once it is
/// known; the end of the pipe between frames ends the reading, and inside a
/// frame it is an error.
///
/// It reads only when asked to and nothing whole is left:
/// [`take`](Self::take) hands out the frames a read brought and starts no
/// other read until it is called again, so a reader that handles each
/// frame before it takes more reads no faster than it handles, which is
/// what lets a small pipe pace its writer.
pub struct EventReader {
    file: EventFile,
    slot: ReadSlot,
    read_size: usize,
    /// Bytes read and not yet handed out: the start of a frame whose rest
    /// has not arrived.
    pending: Vec<u8>,
}

/// An [`EventReader`]'s one slot, by what it is doing.
enum ReadSlot {
    /// No read in flight.
    Idle(PipeIo),
    /// A read in flight.
    Reading(InFlight<EventFile, Reads>),
    /// The reading ended: the slot is dropped, and nothing more is read.
    Ended,
}

/// What became of an [`EventReader`] in a call to
/// [`take`](EventReader::take).
#[derive(Debug)]
pub enum Taken {
    /// Whole frames were handed out, and no read is in flight: the reader
    /// is called again before its event is waited on.
    Frames,
    /// A read is in flight; the reader's event is set when it finishes.
    Waiting,
    /// The reading ended, with nothing in flight: `Ok` when the writer
    /// closed its end between frames; the error when the pipe failed, ended
    /// inside a frame, or brought something that is not a frame, or when
    /// the caller refused a frame. The reader is not called again.
    Ended(io::Result<()>),
}

impl EventReader {
    /// Reads `pipe`, an end opened for overlapped I/O and associated with
    /// no port, asking for `read_size` bytes while a frame's length is
    /// unknown. Nothing is read until the first [`take`](Self::take).
    ///
    /// # Errors
    ///
    /// Returns the error if the event its reads signal cannot be created.
    pub fn new(pipe: OwnedHandle, read_size: usize) -> io::Result<Self> {
        Ok(Self {
            file: EventFile::new(pipe)?,
            slot: ReadSlot::Idle(PipeIo::new(read_size)),
            read_size,
            pending: Vec::new(),
        })
    }

    /// The event the read in flight sets when it finishes.
    #[must_use]
    pub fn event(&self) -> &Arc<Event> {
        self.file.event()
    }

    /// Hands `frame` the parts of every whole frame the reads so far
    /// brought, in order, reading first, never waiting, while a read in
    /// flight has finished or a new one finishes at once and nothing whole
    /// has come yet. A frame `frame` refuses ends the reading with its
    /// error.
    pub fn take(&mut self, mut frame: impl FnMut(Parts<'_>) -> io::Result<()>) -> Taken {
        loop {
            let (slot, done) = match std::mem::replace(&mut self.slot, ReadSlot::Ended) {
                ReadSlot::Reading(reading) => match reading.poll(&self.file) {
                    Err(reading) => {
                        self.slot = ReadSlot::Reading(reading);
                        return Taken::Waiting;
                    }
                    Ok(ended) => ended,
                },
                ReadSlot::Idle(slot) => match slot.read_up_to(&self.file, self.wanted()) {
                    Started::Pending(reading) => {
                        self.slot = ReadSlot::Reading(reading);
                        return Taken::Waiting;
                    }
                    Started::Done(slot, moved) => (slot, Ok(moved)),
                    Started::Failed(slot, error) => (slot, Err(error)),
                },
                ReadSlot::Ended => return Taken::Ended(Err(reading_ended())),
            };
            match done {
                Ok(0) => return Taken::Ended(self.end()),
                Ok(_) => match slot.data() {
                    Ok(data) => {
                        self.pending.extend_from_slice(data);
                        self.slot = ReadSlot::Idle(slot);
                    }
                    Err(error) => return Taken::Ended(Err(error)),
                },
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
                    return Taken::Ended(self.end());
                }
                Err(error) => return Taken::Ended(Err(error)),
            }
            match take_whole_frames(&mut self.pending, &mut frame) {
                Ok(false) => {}
                Ok(true) => {
                    if self.pending.is_empty() && self.pending.capacity() > self.read_size {
                        // A large frame's memory, given back.
                        self.pending = Vec::new();
                    }
                    return Taken::Frames;
                }
                Err(error) => return Taken::Ended(Err(error)),
            }
        }
    }

    /// How much the next read asks for: the rest of the frame begun, when
    /// its length is known and more than `read_size`.
    fn wanted(&self) -> usize {
        match frame_bounds(&self.pending) {
            Ok(Some((header, lengths))) => header
                .saturating_add(lengths.whole())
                .saturating_sub(self.pending.len())
                .max(self.read_size),
            _ => self.read_size,
        }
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

impl Drop for EventReader {
    fn drop(&mut self) {
        // A read loses nothing by being cancelled; waiting for it to end
        // lets the slot's memory be freed. A wait that fails leaves the
        // read in flight, whose memory is leaked rather than freed under
        // the kernel.
        if let ReadSlot::Reading(reading) = std::mem::replace(&mut self.slot, ReadSlot::Ended) {
            reading.cancel(&self.file);
            if let Err((_, error)) = reading.wait(&self.file) {
                log::warning!(
                    Category::Processes,
                    %error, "a cancelled read could not be waited for; its slot is leaked"
                );
            }
        }
    }
}

/// An overlapped end written one write at a time by a thread that waits
/// for each write's completion, or on its event together with other
/// events ([`crate::event::wait_any`]): a synthesizer host's paced writes
/// to Core, and the synth thread's commands to its host.
/// A write once
/// started is always finished: nothing here cancels one, and a writer
/// dropped with a write in flight leaves its memory to the kernel rather
/// than free it, as [`PipeIo`] does.
pub struct EventWriter {
    file: EventFile,
    slot: WriteSlot,
}

/// An [`EventWriter`]'s one slot, by what it is doing.
enum WriteSlot {
    /// No write in flight.
    Idle(PipeIo),
    /// A write of `length` bytes in flight.
    Writing {
        writing: InFlight<EventFile, Writes>,
        length: usize,
    },
    /// A write failed: the slot is dropped, and nothing more is written.
    Failed,
}

/// The error of a writer asked to write after a write failed.
fn writer_failed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "an earlier write failed")
}

/// The error of a writer asked to start a write while one is in flight.
fn write_in_flight() -> io::Error {
    io::Error::new(
        io::ErrorKind::ResourceBusy,
        "a write is in flight: one write at a time",
    )
}

/// A finished write of `length` bytes moved every byte: a write to a
/// byte-mode pipe that waits finishes only once the pipe has taken all of
/// it.
fn check_moved(length: usize, moved: usize) -> io::Result<()> {
    if moved == length {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::WriteZero,
            format!("a write of {length} bytes moved {moved}"),
        ))
    }
}

impl EventWriter {
    /// Writes `pipe`, an end opened for overlapped I/O and associated with
    /// no port.
    ///
    /// # Errors
    ///
    /// Returns the error if the event its writes signal cannot be created.
    pub fn new(pipe: OwnedHandle) -> io::Result<Self> {
        Ok(Self {
            file: EventFile::new(pipe)?,
            slot: WriteSlot::Idle(PipeIo::new(0)),
        })
    }

    /// The event the write in flight sets when it finishes.
    #[must_use]
    pub fn event(&self) -> &Arc<Event> {
        self.file.event()
    }

    /// Whether a write is in flight.
    #[must_use]
    pub fn in_flight(&self) -> bool {
        matches!(self.slot, WriteSlot::Writing { .. })
    }

    /// Starts one write of the frames `put` appends ([`put_frame`](super::frame::put_frame)), with
    /// one `WriteFile`: `true` when it completed at once, `false` when it
    /// is in flight, to be finished by [`poll`](Self::poll) or
    /// [`finish`](Self::finish). A write that fails fails the writer, which
    /// writes nothing more.
    ///
    /// # Errors
    ///
    /// Returns `put`'s error, with nothing written, or the write's; an
    /// error when a write is in flight, or an earlier one failed.
    pub fn start(&mut self, put: impl FnOnce(&mut Vec<u8>) -> io::Result<()>) -> io::Result<bool> {
        let slot = match std::mem::replace(&mut self.slot, WriteSlot::Failed) {
            WriteSlot::Idle(slot) => slot,
            writing @ WriteSlot::Writing { .. } => {
                self.slot = writing;
                return Err(write_in_flight());
            }
            WriteSlot::Failed => return Err(writer_failed()),
        };
        let mut length = 0;
        let started = slot.write_with(&self.file, |buffer| {
            put(buffer)?;
            length = buffer.len();
            Ok::<(), io::Error>(())
        });
        match started {
            Err((slot, error)) => {
                self.slot = WriteSlot::Idle(slot);
                Err(error)
            }
            Ok(Started::Done(slot, moved)) => {
                check_moved(length, moved)?;
                self.slot = WriteSlot::Idle(slot);
                Ok(true)
            }
            Ok(Started::Pending(writing)) => {
                self.slot = WriteSlot::Writing { writing, length };
                Ok(false)
            }
            Ok(Started::Failed(_, error)) => Err(error),
        }
    }

    /// Whether the write in flight has finished, with a zero wait: `None`
    /// while it runs, and its outcome once it has.
    pub fn poll(&mut self) -> Option<io::Result<()>> {
        match std::mem::replace(&mut self.slot, WriteSlot::Failed) {
            WriteSlot::Writing { writing, length } => match writing.poll(&self.file) {
                Err(writing) => {
                    self.slot = WriteSlot::Writing { writing, length };
                    None
                }
                Ok((slot, moved)) => Some(self.ended(slot, length, moved)),
            },
            WriteSlot::Idle(slot) => {
                self.slot = WriteSlot::Idle(slot);
                Some(Err(io::Error::other("no write is in flight")))
            }
            WriteSlot::Failed => Some(Err(writer_failed())),
        }
    }

    /// Waits for the write in flight, if any, to finish.
    ///
    /// # Errors
    ///
    /// Returns the write's error, or the wait's, the write still in flight.
    pub fn finish(&mut self) -> io::Result<()> {
        match std::mem::replace(&mut self.slot, WriteSlot::Failed) {
            WriteSlot::Writing { writing, length } => match writing.wait(&self.file) {
                Err((writing, error)) => {
                    self.slot = WriteSlot::Writing { writing, length };
                    Err(error)
                }
                Ok((slot, moved)) => self.ended(slot, length, moved),
            },
            WriteSlot::Idle(slot) => {
                self.slot = WriteSlot::Idle(slot);
                Ok(())
            }
            WriteSlot::Failed => Err(writer_failed()),
        }
    }

    /// The end of a write of `length` bytes, which moved `moved`: the slot
    /// idle again, or the writer failed.
    fn ended(&mut self, slot: PipeIo, length: usize, moved: io::Result<usize>) -> io::Result<()> {
        check_moved(length, moved?)?;
        self.slot = WriteSlot::Idle(slot);
        Ok(())
    }

    /// Writes the frames `put` appends and waits until the write has
    /// finished.
    ///
    /// # Errors
    ///
    /// As [`start`](Self::start) and [`finish`](Self::finish).
    pub fn write(&mut self, put: impl FnOnce(&mut Vec<u8>) -> io::Result<()>) -> io::Result<()> {
        if self.start(put)? {
            Ok(())
        } else {
            self.finish()
        }
    }
}
