//! Overlapped pipes and an I/O completion port, for a thread that reads and
//! writes many pipes without blocking on any of them
//! (`books/dev/src/reference/crates/verbatim-process.md`, "Why the transport is built this way").
//!
//! [`pipe`] makes a pipe as the standard library makes its child pipes:
//! with `NtCreateNamedPipeFile` on the named pipe file system's root and an
//! empty name, so the pipe has no name at any moment and no other process
//! can open it, and its other end opened relative to the first handle with
//! `NtOpenFile`. Verbatim's end is overlapped; the other end is overlapped
//! too, or synchronous, as the caller asks ([`End`]). Neither end is
//! inheritable until a launch makes the child's so.
//!
//! [`Port`] is the completion port. A handle joins it through
//! [`Port::associate`], which also asks the system to skip the port when an
//! operation completes at once (`FILE_SKIP_COMPLETION_PORT_ON_SUCCESS`),
//! so an operation that finishes at once is handled where it was started
//! and only one that waits comes back through the port. [`PipeIo`] is one
//! operation slot with nothing in flight: an `OVERLAPPED` and its buffer,
//! at an address that stays put. Starting an operation consumes it, and an
//! operation that waits is an [`InFlight`], which holds only the slot's
//! address and gives the slot back when the operation ends.
//!
//! The module's rule for its `unsafe` code: the memory an operation uses is
//! never freed or touched while the operation is in flight. Which state a
//! slot is in is its type, so no code can touch the buffer of an operation
//! in flight or start a second one. An operation's end is learned only from
//! the operation itself, by completing at once or by its completion
//! arriving through the port ([`InFlight::complete`]) or its event being
//! set ([`InFlight::poll`]); an [`InFlight`] dropped leaks that memory
//! rather than free it under the kernel.

mod new_pipe;
mod port;

use std::io;
use std::marker::PhantomData;
use std::ptr::NonNull;

use windows::Win32::Foundation::{
    ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE,
};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::ConnectNamedPipe;

pub use new_pipe::{End, Flow, pipe};
pub(crate) use port::wait_milliseconds;
pub use port::{Completion, Completions, EventFile, OverlappedFile, Port, PortFile};

/// How an operation a [`PipeIo`] started went: the slot back, or the
/// operation in flight, which holds the slot's memory until it ends.
#[derive(Debug)]
pub enum Started<F, W> {
    /// It completed at once, moving this many bytes; no completion will
    /// come through the port.
    Done(PipeIo, usize),
    /// It is in flight; its completion will come through the port, or its
    /// file's event will be set.
    Pending(InFlight<F, W>),
    /// It failed at once; it is not in flight.
    Failed(PipeIo, io::Error),
}

/// How an operation that was in flight ended: the slot back, and how many
/// bytes it moved, or its error.
pub type Ended = (PipeIo, io::Result<usize>);

/// The most bytes a slot's buffer keeps once a write is done: a large
/// write, such as a terminal's whole document of about 1 MB, gives the rest
/// back, while every ordinary message, a few kilobytes at most, reuses the
/// buffer it was written from.
pub const WRITE_KEPT_BYTES: usize = 64 * 1024;

/// An operation's `OVERLAPPED` and buffer, at one fixed address for as long
/// as the slot lives. `repr(C)` with the `OVERLAPPED` first, so a
/// completion's `OVERLAPPED` pointer is the operation's address.
#[repr(C)]
struct Operation {
    overlapped: OVERLAPPED,
    /// Always initialized: a read is given the whole of it, a write its
    /// bytes.
    buffer: Vec<u8>,
    /// How many bytes of `buffer` the last finished read brought.
    filled: usize,
    /// How many bytes a read asks for unless told otherwise.
    read_size: usize,
}

/// One overlapped operation slot with nothing in flight: its buffer and
/// `OVERLAPPED` are its own, at an address that stays put. Starting an
/// operation consumes it; an operation that waits is an [`InFlight`],
/// which has no buffer to read and starts nothing, so a second operation,
/// or a look at the buffer, while one is in flight does not compile:
///
/// ```compile_fail,E0599
/// use verbatim_process::overlapped::{InFlight, PortFile, Reads};
///
/// fn data(read: &InFlight<PortFile, Reads>) {
///     let _ = read.data();
/// }
/// ```
///
/// ```compile_fail,E0599
/// use verbatim_process::overlapped::{InFlight, PortFile, Writes};
///
/// fn again(write: InFlight<PortFile, Writes>, file: &PortFile) {
///     let _ = write.write(file, b"again");
/// }
/// ```
pub struct PipeIo {
    operation: NonNull<Operation>,
}

/// An operation in flight on a file `F`, moving bytes the way `W` says
/// ([`Reads`] or [`Writes`]): the kernel owns the slot's memory, and this
/// holds only its address. It ends by its completion ([`complete`] on a
/// port's file, [`poll`] or [`wait`] on an event's), which gives the slot
/// back. Dropped in flight, it leaks the slot's memory rather than free it
/// under the kernel. Only a read is ever cancelled: a write, once started,
/// is always finished, so a write has no cancel:
///
/// ```compile_fail,E0599
/// use verbatim_process::overlapped::{InFlight, PortFile, Writes};
///
/// fn cancel(write: &InFlight<PortFile, Writes>, file: &PortFile) {
///     write.cancel(file);
/// }
/// ```
///
/// [`complete`]: InFlight::complete
/// [`poll`]: InFlight::poll
/// [`wait`]: InFlight::wait
pub struct InFlight<F, W> {
    operation: NonNull<Operation>,
    _kind: PhantomData<fn() -> (F, W)>,
}

/// An operation that reads into the slot's buffer.
#[derive(Debug)]
pub enum Reads {}

/// An operation that writes from the slot's buffer.
#[derive(Debug)]
pub enum Writes {}

/// A named pipe's server end waiting for its client
/// ([`PipeIo::connect`]), which moves no bytes.
#[derive(Debug)]
pub enum Connects {}

/// Which way an operation moves bytes: [`Reads`] or [`Writes`].
pub trait Way: way::Sealed {}

impl Way for Reads {}
impl Way for Writes {}
impl Way for Connects {}

mod way {
    pub trait Sealed {
        /// Whether the operation reads.
        const READS: bool;
    }
    impl Sealed for super::Reads {
        const READS: bool = true;
    }
    impl Sealed for super::Writes {
        const READS: bool = false;
    }
    impl Sealed for super::Connects {
        const READS: bool = false;
    }
}

// SAFETY: the slot owns its operation's memory outright, with nothing in
// flight; the raw pointer is only an allocation it moves with, never
// shared, so moving the slot to another thread moves sole ownership.
unsafe impl Send for PipeIo {}

// SAFETY: the operation's memory is owned by the kernel's operation and by
// this value alone, which only compares its address and, once the
// operation has ended, reads its outcome; finishing it on another thread
// than the one that started it is what a port's serving thread does.
unsafe impl<F, W> Send for InFlight<F, W> {}

impl std::fmt::Debug for PipeIo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("PipeIo").finish_non_exhaustive()
    }
}

impl<F, W> std::fmt::Debug for InFlight<F, W> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("InFlight").finish_non_exhaustive()
    }
}

impl PipeIo {
    /// A slot whose reads ask for up to `read_size` bytes; a slot used only
    /// for writes passes 0, and its buffer grows to the largest write.
    #[must_use]
    pub fn new(read_size: usize) -> Self {
        let operation = Box::new(Operation {
            overlapped: OVERLAPPED::default(),
            buffer: Vec::new(),
            filled: 0,
            read_size,
        });
        Self {
            operation: NonNull::from(Box::leak(operation)),
        }
    }

    /// Its operation, which nothing else uses: nothing is in flight.
    fn operation(&mut self) -> &mut Operation {
        // SAFETY: a `PipeIo` exists only with nothing in flight, so the
        // operation's memory is only this slot's.
        unsafe { self.operation.as_mut() }
    }

    /// Starts a read from `file` into the buffer.
    pub fn read<F: OverlappedFile>(mut self, file: &F) -> Started<F, Reads> {
        let size = self.operation().read_size;
        self.read_up_to(file, size)
    }

    /// Starts a read from `file` of up to `size` bytes into the buffer,
    /// which takes that size; memory it holds far beyond it, after a
    /// larger read, is given back.
    pub fn read_up_to<F: OverlappedFile>(mut self, file: &F, size: usize) -> Started<F, Reads> {
        let operation = self.operation();
        operation.overlapped = OVERLAPPED {
            hEvent: file.signals(),
            ..OVERLAPPED::default()
        };
        operation.filled = 0;
        // Only bytes the buffer has never held are zeroed.
        operation.buffer.resize(size, 0);
        if operation.buffer.capacity() > size.saturating_mul(4) {
            operation.buffer.shrink_to_fit();
        }
        let overlapped = &raw mut operation.overlapped;
        let buffer = operation.buffer.as_mut_slice();
        // SAFETY: the buffer and the OVERLAPPED are in the slot's own
        // allocation, which stays put and is neither touched nor freed until
        // the read completes: at once (handled here), or later, which only
        // the `InFlight` this returns can learn. No reference to them is
        // used again before then.
        let result = unsafe { ReadFile(file.raw(), Some(buffer), None, Some(overlapped)) };
        self.started(file, result)
    }

    /// Starts a write of `bytes` to `file`, copying them into the slot,
    /// where they stay until the write completes; the slot's allocation is
    /// reused from one write to the next.
    pub fn write<F: OverlappedFile>(self, file: &F, bytes: &[u8]) -> Started<F, Writes> {
        match self.write_with(file, |buffer| {
            buffer.extend_from_slice(bytes);
            Ok::<(), std::convert::Infallible>(())
        }) {
            Ok(started) => started,
            Err((_, never)) => match never {},
        }
    }

    /// Starts a write to `file` of the bytes `put` puts in the slot's
    /// emptied buffer, where they stay until the write completes, so
    /// nothing is copied. When `put` fails, nothing is written and its
    /// error is returned with the slot; when it puts nothing, nothing is
    /// written either, and the write is done at once, having moved nothing.
    ///
    /// # Errors
    ///
    /// Returns `put`'s error, with the slot.
    pub fn write_with<F: OverlappedFile, E>(
        mut self,
        file: &F,
        put: impl FnOnce(&mut Vec<u8>) -> Result<(), E>,
    ) -> Result<Started<F, Writes>, (Self, E)> {
        let operation = self.operation();
        operation.overlapped = OVERLAPPED {
            hEvent: file.signals(),
            ..OVERLAPPED::default()
        };
        operation.filled = 0;
        operation.buffer.clear();
        if let Err(error) = put(&mut operation.buffer) {
            return Err((self, error));
        }
        if operation.buffer.is_empty() {
            return Ok(Started::Done(self, 0));
        }
        let overlapped = &raw mut operation.overlapped;
        let buffer = operation.buffer.as_slice();
        // SAFETY: as for `read_up_to`: the bytes and the OVERLAPPED stay in
        // the slot's allocation, untouched and not freed, until the write
        // completes.
        let result = unsafe { WriteFile(file.raw(), Some(buffer), None, Some(overlapped)) };
        Ok(self.started(file, result))
    }

    /// Starts waiting for a client of `file`, a named pipe's server end
    /// opened for overlapped I/O: done at once when a client connected
    /// between the end's creation and this call, as `ConnectNamedPipe`
    /// says with `ERROR_PIPE_CONNECTED`, and then no completion comes.
    pub fn connect<F: OverlappedFile>(mut self, file: &F) -> Started<F, Connects> {
        let operation = self.operation();
        operation.overlapped = OVERLAPPED {
            hEvent: file.signals(),
            ..OVERLAPPED::default()
        };
        operation.filled = 0;
        let overlapped = &raw mut operation.overlapped;
        // SAFETY: the OVERLAPPED is in the slot's own allocation, which
        // stays put and is neither touched nor freed until the wait ends: at
        // once (handled here), or later, which only the `InFlight` this
        // returns can learn.
        let result = unsafe { ConnectNamedPipe(file.raw(), Some(overlapped)) };
        match result {
            Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => {
                Started::Done(self, 0)
            }
            result => self.started(file, result),
        }
    }

    fn started<F: OverlappedFile, W: Way>(
        self,
        file: &F,
        result: windows::core::Result<()>,
    ) -> Started<F, W> {
        match result {
            // Completed at once, so no completion will come: the slot's
            // memory is free again, and the count is in the OVERLAPPED.
            Ok(()) => {
                // SAFETY: the operation completed at once, so nothing is in
                // flight on it.
                match unsafe { outcome::<W>(self.operation, file.raw()) } {
                    Ok(moved) => Started::Done(self, moved),
                    Err(error) => Started::Failed(self, error),
                }
            }
            Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {
                let operation = std::mem::ManuallyDrop::new(self).operation;
                Started::Pending(InFlight {
                    operation,
                    _kind: PhantomData,
                })
            }
            Err(error) => Started::Failed(self, win32_error(error)),
        }
    }

    /// The bytes the last read brought.
    ///
    /// # Errors
    ///
    /// Returns an error if the read's count is beyond its buffer, which
    /// the kernel never reports.
    pub fn data(&self) -> io::Result<&[u8]> {
        // SAFETY: nothing is in flight, so the buffer is only this slot's.
        let operation = unsafe { self.operation.as_ref() };
        // `filled` is set only from a finished read, capped at the buffer's
        // length then, and the buffer changes only as an operation starts,
        // which sets `filled` again.
        operation
            .buffer
            .get(..operation.filled)
            .ok_or_else(|| io::Error::other("a read's count beyond its buffer"))
    }
}

impl<F, W: Way> InFlight<F, W> {
    /// Whether `completion` is this operation's.
    #[must_use]
    pub fn owns(&self, completion: &Completion) -> bool {
        completion.overlapped == self.operation.as_ptr().cast::<OVERLAPPED>()
    }

    /// The slot back, once the operation has ended.
    fn ended(self) -> PipeIo {
        PipeIo {
            operation: self.operation,
        }
    }

    /// Whether the operation on `file` has ended, as the kernel says with a
    /// zero wait: itself while it runs, whatever told the caller it ended;
    /// the slot back once it has, with how many bytes it moved, or its
    /// error.
    fn asked(self, file: HANDLE) -> Result<Ended, Self> {
        let mut moved = 0u32;
        // SAFETY: the operation was started on `file` with this
        // OVERLAPPED; the call only asks whether it has finished, and
        // reads what the kernel finished writing if it has.
        let overlapped = unsafe { &raw const (*self.operation.as_ptr()).overlapped };
        // SAFETY: as above; `bwait` is false, so nothing waits.
        let result = unsafe { GetOverlappedResult(file, overlapped, &raw mut moved, false) };
        match result {
            Err(error) if error.code() == ERROR_IO_INCOMPLETE.to_hresult() => Err(self),
            result => {
                // SAFETY: finished, well or not: the kernel is done with
                // the slot's memory.
                let moved = unsafe { finished::<W>(self.operation, result.map(|()| moved)) };
                Ok((self.ended(), moved))
            }
        }
    }
}

impl<F: OverlappedFile> InFlight<F, Reads> {
    /// Asks the read to end, without waiting: it ends cancelled, or
    /// having completed first, and its end comes as any other's does.
    /// It loses nothing the writer wrote, which stays in the pipe.
    pub fn cancel(&self, file: &F) {
        // SAFETY: the read in flight was started on `file` with this
        // OVERLAPPED, which stays put until its end is taken; the call
        // only reads its address.
        let overlapped = unsafe { &raw const (*self.operation.as_ptr()).overlapped };
        // SAFETY: as above; cancelling only asks the read to end. A read
        // that completed first is not found, which its end shows.
        let _ = unsafe { CancelIoEx(file.raw(), Some(overlapped)) };
    }
}

impl<F: OverlappedFile> InFlight<F, Connects> {
    /// Asks the wait for a client to end, without waiting: it ends
    /// cancelled, or having connected first, and its end comes as any
    /// other's does.
    pub fn cancel(&self, file: &F) {
        // SAFETY: as for a read's cancel: the OVERLAPPED stays put until
        // the wait's end is taken, and the call only reads its address.
        let overlapped = unsafe { &raw const (*self.operation.as_ptr()).overlapped };
        // SAFETY: as above.
        let _ = unsafe { CancelIoEx(file.raw(), Some(overlapped)) };
    }
}

impl<W: Way> InFlight<PortFile, W> {
    /// Takes `completion`, which ended the operation, and gives the slot
    /// back with how many bytes it moved, or its error. A cancelled read's
    /// error is `ERROR_OPERATION_ABORTED`.
    ///
    /// # Errors
    ///
    /// Gives itself back, still in flight, when `completion` is not its
    /// ([`owns`](Self::owns)), or when the kernel says the operation still
    /// runs, as for a stale completion of an earlier operation on the same
    /// slot, which names the same `OVERLAPPED`.
    pub fn complete(self, file: &PortFile, completion: &Completion) -> Result<Ended, Self> {
        if !self.owns(completion) {
            return Err(self);
        }
        self.asked(OverlappedFile::raw(file))
    }
}

impl<W: Way> InFlight<EventFile, W> {
    /// Whether the operation has ended, with a zero wait: itself while it
    /// runs; the slot back once it has, with how many bytes it moved, or
    /// its error. A thread waiting on `file`'s event calls it when the
    /// event is set.
    ///
    /// # Errors
    ///
    /// Gives itself back while the operation runs.
    pub fn poll(self, file: &EventFile) -> Result<Ended, Self> {
        self.asked(file.raw())
    }

    /// Waits for the operation to end, and gives the slot back with how
    /// many bytes it moved, or its error.
    ///
    /// # Errors
    ///
    /// Gives itself back, still in flight, with the error, if the wait on
    /// the event fails.
    pub fn wait(self, file: &EventFile) -> Result<Ended, (Self, io::Error)> {
        let mut flight = self;
        loop {
            flight = match flight.poll(file) {
                Ok(ended) => return Ok(ended),
                Err(flight) => flight,
            };
            if let Err(error) = crate::event::wait_any(&[file.event()], None) {
                return Err((flight, error));
            }
        }
    }
}

/// The outcome of the operation `operation` on `file`, which has finished,
/// read from its OVERLAPPED.
///
/// # Safety
///
/// The operation has finished: completed at once, or its completion taken.
unsafe fn outcome<W: Way>(operation: NonNull<Operation>, file: HANDLE) -> io::Result<usize> {
    let mut moved = 0u32;
    // SAFETY: the operation has finished, by the caller's promise, so the
    // OVERLAPPED is only read, by the call below.
    let overlapped = unsafe { &raw const (*operation.as_ptr()).overlapped };
    // SAFETY: as above; `bwait` is false, so nothing waits.
    let result = unsafe { GetOverlappedResult(file, overlapped, &raw mut moved, false) };
    // SAFETY: finished, by the caller's promise.
    unsafe { finished::<W>(operation, result.map(|()| moved)) }
}

/// Records a finished operation's `result` in its slot: a read's count, or
/// a large write's memory given back.
///
/// # Safety
///
/// The operation has finished, so its memory is only its slot's.
unsafe fn finished<W: Way>(
    mut operation: NonNull<Operation>,
    result: windows::core::Result<u32>,
) -> io::Result<usize> {
    let moved = crate::usize_from(result.map_err(win32_error)?);
    // SAFETY: finished, by the caller's promise.
    let operation = unsafe { operation.as_mut() };
    if W::READS {
        operation.filled = moved.min(operation.buffer.len());
    } else if operation.buffer.capacity() > WRITE_KEPT_BYTES {
        // A large write's bytes are not kept once it is done.
        operation.buffer.clear();
        operation.buffer.shrink_to(WRITE_KEPT_BYTES);
    }
    Ok(moved)
}

impl Drop for PipeIo {
    fn drop(&mut self) {
        // SAFETY: allocated by `Box::leak` in `new` and freed once, here,
        // with nothing in flight: an operation in flight holds the memory
        // as an `InFlight`, which has no drop and leaks it.
        drop(unsafe { Box::from_raw(self.operation.as_ptr()) });
    }
}

/// A Windows error as an I/O error with its Win32 code, so its kind (a
/// broken pipe, say) is known.
pub(crate) fn win32_error(error: windows::core::Error) -> io::Error {
    let code = error.code().0.cast_unsigned();
    // HRESULT_FROM_WIN32: facility 7, the Win32 code in the low 16 bits.
    if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error(i32::try_from(code & 0xFFFF).unwrap_or(0))
    } else {
        io::Error::other(error)
    }
}

#[cfg(test)]
mod tests;
