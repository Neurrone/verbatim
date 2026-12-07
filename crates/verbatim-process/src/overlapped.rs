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
//! operation slot: an `OVERLAPPED` and its buffer, which stay where they
//! are, owned by the slot, for as long as an operation is in flight.
//!
//! The module's rule for its `unsafe` code: the memory an operation uses is
//! never freed or touched while the operation is in flight. A slot learns
//! that its operation ended only from the operation itself, by completing
//! at once or by its completion arriving through the port
//! ([`PipeIo::complete`]); a slot dropped with its operation still in
//! flight leaks that memory rather than free it under the kernel.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_NON_DIRECTORY_FILE, FILE_SYNCHRONOUS_IO_NONALERT, NtOpenFile,
};
use windows::Win32::Foundation::{
    ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE, NTSTATUS,
    UNICODE_STRING, WAIT_TIMEOUT, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_ATTRIBUTES, ReadFile, SYNCHRONIZE, SetFileCompletionNotificationModes, WriteFile,
};
use windows::Win32::System::IO::{
    CancelIoEx, CreateIoCompletionPort, GetOverlappedResult, GetQueuedCompletionStatusEx,
    IO_STATUS_BLOCK, OVERLAPPED, OVERLAPPED_ENTRY, PostQueuedCompletionStatus,
};

use crate::event::Event;

/// `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS` (`winbase.h`): an operation that
/// completes at once queues no completion to the port.
const FILE_SKIP_COMPLETION_PORT_ON_SUCCESS: u8 = 1;

/// `FILE_SKIP_SET_EVENT_ON_HANDLE` (`winbase.h`): the handle's own event is
/// not signaled when an operation completes, since nothing waits on it.
const FILE_SKIP_SET_EVENT_ON_HANDLE: u8 = 2;

/// The pipe buffer [`pipe`] asks for when given 0, as `CreatePipe` does.
const DEFAULT_BUFFER: u32 = 4096;

/// A byte-stream pipe read in byte mode, whose calls wait
/// (`FILE_PIPE_BYTE_STREAM_TYPE`, `FILE_PIPE_BYTE_STREAM_MODE` and
/// `FILE_PIPE_QUEUE_OPERATION`, all 0, `ntifs.h`).
const FILE_PIPE_BYTE_STREAM: u32 = 0;

/// How long a client may wait for the pipe, which nothing does: the other
/// end is opened at once. Negative is relative, in 100-nanosecond units,
/// as the standard library passes it.
const DEFAULT_TIMEOUT: i64 = -50 * 10_000_000;

#[link(name = "ntdll")]
unsafe extern "system" {
    /// `NtCreateNamedPipeFile` (`ntifs.h`), which the `windows` crate does
    /// not bind; the standard library declares it the same way for its own
    /// child pipes.
    fn NtCreateNamedPipeFile(
        file: *mut HANDLE,
        access: u32,
        attributes: *const OBJECT_ATTRIBUTES,
        status: *mut IO_STATUS_BLOCK,
        share: u32,
        disposition: u32,
        options: u32,
        pipe_type: u32,
        read_mode: u32,
        completion_mode: u32,
        instances: u32,
        inbound_quota: u32,
        outbound_quota: u32,
        timeout: *const i64,
    ) -> NTSTATUS;
}

/// Which way data flows on a pipe, seen from Verbatim's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// Verbatim's end reads; the other end writes.
    Inbound,
    /// Verbatim's end writes; the other end reads.
    Outbound,
}

/// How a pipe's other end is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// For overlapped I/O, through a completion port.
    Overlapped,
    /// For synchronous reads and writes, as a child given an ordinary pipe
    /// uses it.
    Synchronous,
}

/// Makes one pipe with no name: Verbatim's end, overlapped, returned first,
/// and the other end, opened on it at once as `other` says, returned
/// second; neither inheritable. `buffer` is the pipe's buffer in the
/// direction data flows, `0` for 4 KiB, `CreatePipe`'s default.
///
/// # Errors
///
/// Returns the error of the step that failed: opening the named pipe file
/// system's root, creating the pipe, or opening its other end.
pub fn pipe(flow: Flow, buffer: u32, other: End) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let buffer = if buffer == 0 { DEFAULT_BUFFER } else { buffer };
    let (ours_access, theirs_access) = match flow {
        Flow::Inbound => (
            FILE_GENERIC_READ.0 | FILE_WRITE_ATTRIBUTES.0,
            FILE_GENERIC_WRITE.0 | FILE_READ_ATTRIBUTES.0,
        ),
        Flow::Outbound => (
            FILE_GENERIC_WRITE.0 | FILE_READ_ATTRIBUTES.0,
            FILE_GENERIC_READ.0 | FILE_WRITE_ATTRIBUTES.0,
        ),
    };
    let empty = UNICODE_STRING::default();
    let mut status = IO_STATUS_BLOCK::default();
    let attributes = OBJECT_ATTRIBUTES {
        Length: u32::try_from(size_of::<OBJECT_ATTRIBUTES>()).unwrap_or(0),
        RootDirectory: pipe_root()?,
        ObjectName: &raw const empty,
        ..OBJECT_ATTRIBUTES::default()
    };
    let timeout = DEFAULT_TIMEOUT;
    let mut ours = HANDLE::default();
    // SAFETY: every pointer is to a local alive across the call; the empty
    // name relative to the root makes an unnamed pipe; options 0 make the
    // handle asynchronous; the handle returned is checked and then owned.
    let created = unsafe {
        NtCreateNamedPipeFile(
            &raw mut ours,
            ours_access | SYNCHRONIZE.0,
            &raw const attributes,
            &raw mut status,
            FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0,
            FILE_CREATE.0,
            0,
            FILE_PIPE_BYTE_STREAM,
            FILE_PIPE_BYTE_STREAM,
            FILE_PIPE_BYTE_STREAM,
            1,
            buffer,
            buffer,
            &raw const timeout,
        )
    };
    created.ok().map_err(io::Error::other)?;
    // SAFETY: a valid handle the call just returned, owned by nothing else.
    let ours = unsafe { OwnedHandle::from_raw_handle(ours.0) };
    let relative = OBJECT_ATTRIBUTES {
        Length: u32::try_from(size_of::<OBJECT_ATTRIBUTES>()).unwrap_or(0),
        RootDirectory: HANDLE(ours.as_raw_handle()),
        ObjectName: &raw const empty,
        ..OBJECT_ATTRIBUTES::default()
    };
    let options = match other {
        End::Overlapped => FILE_NON_DIRECTORY_FILE.0,
        End::Synchronous => FILE_NON_DIRECTORY_FILE.0 | FILE_SYNCHRONOUS_IO_NONALERT.0,
    };
    let mut theirs = HANDLE::default();
    // SAFETY: as above; the other end is opened relative to our handle,
    // which stays open across the call.
    let opened = unsafe {
        NtOpenFile(
            &raw mut theirs,
            theirs_access | SYNCHRONIZE.0,
            &raw const relative,
            &raw mut status,
            FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0,
            options,
        )
    };
    opened.ok().map_err(io::Error::other)?;
    // SAFETY: a valid handle the call just returned, owned by nothing else.
    let theirs = unsafe { OwnedHandle::from_raw_handle(theirs.0) };
    Ok((ours, theirs))
}

/// The named pipe file system's root, `\Device\NamedPipe\`, opened once for
/// the process's life: unnamed pipes are made relative to it. A failure to
/// open it is not kept, so the next pipe tries again.
fn pipe_root() -> io::Result<HANDLE> {
    static ROOT: Mutex<Option<usize>> = Mutex::new(None);
    let root = opened_once(&ROOT, || {
        let path: Vec<u16> = r"\Device\NamedPipe\".encode_utf16().collect();
        let bytes = u16::try_from(size_of_val(path.as_slice())).unwrap_or(0);
        let name = UNICODE_STRING {
            Length: bytes,
            MaximumLength: bytes,
            Buffer: windows::core::PWSTR(path.as_ptr().cast_mut()),
        };
        let attributes = OBJECT_ATTRIBUTES {
            Length: u32::try_from(size_of::<OBJECT_ATTRIBUTES>()).unwrap_or(0),
            ObjectName: &raw const name,
            ..OBJECT_ATTRIBUTES::default()
        };
        let mut status = IO_STATUS_BLOCK::default();
        let mut handle = HANDLE::default();
        // SAFETY: every pointer is to a local alive across the call; the
        // handle is kept for the process's life.
        let opened = unsafe {
            NtOpenFile(
                &raw mut handle,
                GENERIC_READ.0 | SYNCHRONIZE.0,
                &raw const attributes,
                &raw mut status,
                FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0,
                FILE_SYNCHRONOUS_IO_NONALERT.0,
            )
        };
        opened
            .ok()
            .map(|()| handle.0.expose_provenance())
            .map_err(|error| error.code().0)
    });
    match root {
        Ok(handle) => Ok(HANDLE(std::ptr::with_exposed_provenance_mut(handle))),
        Err(code) => Err(io::Error::other(format!(
            "the named pipe file system could not be opened: {code:#x}"
        ))),
    }
}

/// The value in `slot`, or, while it has none, what `open` gives, kept
/// only when it succeeded: a failure is answered and forgotten, so one
/// transient failure does not fail every later call.
fn opened_once<T: Copy, E>(
    slot: &Mutex<Option<T>>,
    open: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(value) = *slot {
        return Ok(value);
    }
    let value = open()?;
    *slot = Some(value);
    Ok(value)
}

/// An I/O completion port: where the overlapped operations of every file
/// associated with it complete, and where other threads post wake-ups, all
/// taken by one thread waiting in [`Port::wait`].
#[derive(Debug)]
pub struct Port {
    handle: OwnedHandle,
}

impl Port {
    /// A new port, run by one thread at a time.
    ///
    /// # Errors
    ///
    /// Returns the error if the port cannot be created.
    pub fn new() -> io::Result<Self> {
        // SAFETY: creating a port with no file; the handle returned is
        // owned below.
        let handle = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }
            .map_err(win32_error)?;
        Ok(Self {
            // SAFETY: a valid handle just returned, owned by nothing else.
            handle: unsafe { OwnedHandle::from_raw_handle(handle.0) },
        })
    }

    pub(crate) fn raw(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }

    /// Associates `file`, opened for overlapped I/O, with the port under
    /// `key`, which every completion of its operations carries, and asks
    /// the system to queue no completion for an operation that finishes at
    /// once. Only a file associated this way can be used with a
    /// [`PipeIo`].
    ///
    /// # Errors
    ///
    /// Returns the error if either step fails; the file is then dropped.
    pub fn associate(&self, file: OwnedHandle, key: usize) -> io::Result<PortFile> {
        let handle = HANDLE(file.as_raw_handle());
        // SAFETY: both handles are open; the association lasts as long as
        // the file's handle.
        unsafe { CreateIoCompletionPort(handle, Some(self.raw()), key, 0) }.map_err(win32_error)?;
        // SAFETY: an open handle; the call only changes how its
        // completions are reported.
        unsafe {
            SetFileCompletionNotificationModes(
                handle,
                FILE_SKIP_COMPLETION_PORT_ON_SUCCESS | FILE_SKIP_SET_EVENT_ON_HANDLE,
            )
        }
        .map_err(win32_error)?;
        Ok(PortFile { file, key })
    }

    /// Posts a wake-up carrying `key` and no operation
    /// ([`Completion::is_posted`]). Any thread may post.
    ///
    /// # Errors
    ///
    /// Returns the error if the port refuses it.
    pub fn post(&self, key: usize) -> io::Result<()> {
        // SAFETY: the port is open; no OVERLAPPED is passed.
        unsafe { PostQueuedCompletionStatus(self.raw(), 0, key, None) }.map_err(win32_error)
    }

    /// Waits up to `timeout`, or for ever when `None`, for completions and
    /// wake-ups, and takes as many as are queued, up to the room in
    /// `completions`. Returns how many it took; 0 when the time ran out.
    ///
    /// # Errors
    ///
    /// Returns the error if the wait fails.
    pub fn wait(
        &self,
        completions: &mut Completions,
        timeout: Option<Duration>,
    ) -> io::Result<usize> {
        let milliseconds = timeout.map_or(u32::MAX, wait_milliseconds);
        let mut taken = 0u32;
        // SAFETY: the port is open; the entries are written by the call,
        // up to their number, and `taken` says how many.
        let waited = unsafe {
            GetQueuedCompletionStatusEx(
                self.raw(),
                &mut completions.entries,
                &raw mut taken,
                milliseconds,
                false,
            )
        };
        match waited {
            Ok(()) => {
                completions.taken = crate::usize_from(taken);
                Ok(completions.taken)
            }
            Err(error) if error.code() == WIN32_ERROR(WAIT_TIMEOUT.0).to_hresult() => {
                completions.taken = 0;
                Ok(0)
            }
            Err(error) => {
                completions.taken = 0;
                Err(win32_error(error))
            }
        }
    }
}

/// `timeout` in the whole milliseconds a system wait takes, rounded up, so
/// a wait for a deadline never ends before it: rounded down, a wait of
/// less than a millisecond would be none, and a caller looping to a
/// deadline would spin. Capped below `INFINITE`, which would wait for ever.
pub(crate) fn wait_milliseconds(timeout: Duration) -> u32 {
    u32::try_from(timeout.as_micros().div_ceil(1_000)).unwrap_or(u32::MAX - 1)
}

/// Room for the completions one [`Port::wait`] takes.
pub struct Completions {
    entries: Vec<OVERLAPPED_ENTRY>,
    taken: usize,
}

impl Completions {
    /// Room for `capacity` completions per wait.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: vec![OVERLAPPED_ENTRY::default(); capacity.max(1)],
            taken: 0,
        }
    }

    /// The completions the last wait took, in the order the port gave
    /// them.
    pub fn iter(&self) -> impl Iterator<Item = Completion> + '_ {
        // `taken` is at most the entries' number: the wait wrote no more.
        self.entries
            .iter()
            .take(self.taken)
            .map(|entry| Completion {
                key: entry.lpCompletionKey,
                overlapped: entry.lpOverlapped,
            })
    }
}

/// One completion or wake-up taken from a [`Port`].
#[derive(Clone, Copy, Debug)]
pub struct Completion {
    /// The key the file was associated with, or the wake-up was posted
    /// with.
    pub key: usize,
    /// The operation that completed; null for a wake-up.
    overlapped: *mut OVERLAPPED,
}

impl Completion {
    /// Whether this is a wake-up [`Port::post`] posted rather than an
    /// operation's completion.
    #[must_use]
    pub fn is_posted(&self) -> bool {
        self.overlapped.is_null()
    }

    /// The pointer the completion carries: an operation's `OVERLAPPED`,
    /// or whatever a packet posted with one carried ([`crate::port_queue`]).
    pub(crate) fn pointer(&self) -> *mut OVERLAPPED {
        self.overlapped
    }
}

/// A file associated with a [`Port`] ([`Port::associate`]).
#[derive(Debug)]
pub struct PortFile {
    file: OwnedHandle,
    key: usize,
}

impl PortFile {
    /// The key its completions carry.
    #[must_use]
    pub fn key(&self) -> usize {
        self.key
    }
}

/// A pipe end whose operations signal an [`Event`] as they finish, for a
/// thread that waits on it together with other events
/// ([`crate::event::wait_any`]) rather than on a port: the synth thread
/// reading its host, and a synthesizer host reading Core's commands and
/// writing its audio (`books/dev/src/reference/crates/verbatim-synth-host.md`). The
/// event is reset as each operation starts and set when it finishes, at
/// once or later.
#[derive(Debug)]
pub struct EventFile {
    file: OwnedHandle,
    event: Arc<Event>,
}

impl EventFile {
    /// `file`, an end opened for overlapped I/O and associated with no
    /// port, with a new event of its own.
    ///
    /// # Errors
    ///
    /// Returns the error if the event cannot be created.
    pub fn new(file: OwnedHandle) -> io::Result<Self> {
        Ok(Self {
            file,
            event: Arc::new(Event::new()?),
        })
    }

    /// The event its operations signal.
    #[must_use]
    pub fn event(&self) -> &Arc<Event> {
        &self.event
    }
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::PortFile {}
    impl Sealed for super::EventFile {}
}

/// A file a [`PipeIo`] can run operations on: a [`PortFile`], whose
/// operations that wait finish through its port, or an [`EventFile`],
/// whose operations signal its event.
pub trait OverlappedFile: sealed::Sealed {
    /// The file's handle.
    #[doc(hidden)]
    fn raw(&self) -> HANDLE;

    /// The event an operation on it signals, or none.
    #[doc(hidden)]
    fn signals(&self) -> HANDLE;
}

impl OverlappedFile for PortFile {
    fn raw(&self) -> HANDLE {
        HANDLE(self.file.as_raw_handle())
    }

    fn signals(&self) -> HANDLE {
        HANDLE::default()
    }
}

impl OverlappedFile for EventFile {
    fn raw(&self) -> HANDLE {
        HANDLE(self.file.as_raw_handle())
    }

    fn signals(&self) -> HANDLE {
        self.event.raw()
    }
}

/// How an operation [`PipeIo`] started went.
#[derive(Debug)]
pub enum Started {
    /// It completed at once, moving this many bytes; no completion will
    /// come through the port.
    Done(usize),
    /// It is in flight; its completion will come through the port.
    Pending,
    /// It failed at once, or did not start because an operation was
    /// already in flight; it is not in flight.
    Failed(io::Error),
}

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
}

/// One overlapped operation slot: a read or a write at a time, never two.
/// Its memory stays put, and is neither touched nor freed, while its
/// operation is in flight.
pub struct PipeIo {
    operation: NonNull<Operation>,
    /// How many bytes a read asks for unless told otherwise.
    read_size: usize,
    /// The operation in flight, `None` while none is.
    flight: Option<Direction>,
}

/// Which way an operation moves bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    /// A read into the slot's buffer.
    Read,
    /// A write from it.
    Write,
}

// SAFETY: the slot owns its operation's memory outright; the raw pointer is
// only an allocation it moves with, never shared, so moving the slot to
// another thread moves sole ownership.
unsafe impl Send for PipeIo {}

impl std::fmt::Debug for PipeIo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PipeIo")
            .field("flight", &self.flight)
            .finish_non_exhaustive()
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
        });
        Self {
            operation: NonNull::from(Box::leak(operation)),
            read_size,
            flight: None,
        }
    }

    /// Whether an operation is in flight.
    #[must_use]
    pub fn in_flight(&self) -> bool {
        self.flight.is_some()
    }

    /// Whether `completion` is this slot's operation's.
    #[must_use]
    pub fn owns(&self, completion: &Completion) -> bool {
        completion.overlapped == self.operation.as_ptr().cast::<OVERLAPPED>()
    }

    /// Starts a read from `file` into the buffer. An operation already in
    /// flight fails it ([`Started::Failed`]).
    pub fn read(&mut self, file: &impl OverlappedFile) -> Started {
        self.read_up_to(file, self.read_size)
    }

    /// Starts a read from `file` of up to `size` bytes into the buffer,
    /// which takes that size; memory it holds far beyond it, after a
    /// larger read, is given back. An operation already in flight fails
    /// it ([`Started::Failed`]), leaving that one alone.
    pub fn read_up_to(&mut self, file: &impl OverlappedFile, size: usize) -> Started {
        if self.flight.is_some() {
            return Started::Failed(busy());
        }
        // SAFETY: nothing is in flight, so nothing but this slot uses the
        // operation's memory now.
        let operation = unsafe { self.operation.as_mut() };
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
        // the read completes: at once (handled here), or by its completion
        // through the port, which `complete` alone accepts. No reference to
        // them is used again before then.
        let result = unsafe { ReadFile(file.raw(), Some(buffer), None, Some(overlapped)) };
        self.started(file, result, Direction::Read)
    }

    /// Starts a write of `bytes` to `file`, copying them into the slot,
    /// where they stay until the write completes; the slot's allocation is
    /// reused from one write to the next. An operation already in flight
    /// fails it ([`Started::Failed`]).
    pub fn write(&mut self, file: &impl OverlappedFile, bytes: &[u8]) -> Started {
        self.write_with(file, |buffer| {
            buffer.extend_from_slice(bytes);
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap_or_else(|never| match never {})
    }

    /// Starts a write to `file` of the bytes `put` puts in the slot's
    /// emptied buffer, where they stay until the write completes, so
    /// nothing is copied. When `put` fails, nothing is written and its
    /// error is returned; when it puts nothing, nothing is written either,
    /// and the write is done at once, having moved nothing.
    ///
    /// An operation already in flight fails it ([`Started::Failed`]),
    /// leaving that one alone, and `put` is not called.
    ///
    /// # Errors
    ///
    /// Returns `put`'s error.
    pub fn write_with<E>(
        &mut self,
        file: &impl OverlappedFile,
        put: impl FnOnce(&mut Vec<u8>) -> Result<(), E>,
    ) -> Result<Started, E> {
        if self.flight.is_some() {
            return Ok(Started::Failed(busy()));
        }
        // SAFETY: nothing is in flight, so nothing but this slot uses the
        // operation's memory now.
        let operation = unsafe { self.operation.as_mut() };
        operation.overlapped = OVERLAPPED {
            hEvent: file.signals(),
            ..OVERLAPPED::default()
        };
        operation.filled = 0;
        operation.buffer.clear();
        put(&mut operation.buffer)?;
        if operation.buffer.is_empty() {
            return Ok(Started::Done(0));
        }
        let overlapped = &raw mut operation.overlapped;
        let buffer = operation.buffer.as_slice();
        // SAFETY: as for `read`: the bytes and the OVERLAPPED stay in the
        // slot's allocation, untouched and not freed, until the write
        // completes.
        let result = unsafe { WriteFile(file.raw(), Some(buffer), None, Some(overlapped)) };
        Ok(self.started(file, result, Direction::Write))
    }

    fn started(
        &mut self,
        file: &impl OverlappedFile,
        result: windows::core::Result<()>,
        direction: Direction,
    ) -> Started {
        match result {
            // Completed at once, so no completion will come: the slot's
            // memory is free again, and the count is in the OVERLAPPED.
            Ok(()) => match self.result(file.raw(), direction) {
                Ok(moved) => Started::Done(moved),
                Err(error) => Started::Failed(error),
            },
            Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {
                self.flight = Some(direction);
                Started::Pending
            }
            Err(error) => Started::Failed(win32_error(error)),
        }
    }

    /// Takes `completion`, this slot's operation's, which ended it, and
    /// returns how many bytes it moved, or its error. A cancelled
    /// operation's error is `ERROR_OPERATION_ABORTED`.
    ///
    /// # Errors
    ///
    /// Returns the operation's error, or an error, leaving the slot as it
    /// was, if `completion` is not this slot's ([`owns`](Self::owns)) or
    /// nothing is in flight.
    pub fn complete(&mut self, file: &PortFile, completion: &Completion) -> io::Result<usize> {
        let direction = self
            .flight
            .filter(|_| self.owns(completion))
            .ok_or_else(|| {
                io::Error::other("a completion for no operation of this slot's in flight")
            })?;
        // Its completion came through the port: the kernel is done with
        // the slot's memory.
        self.flight = None;
        self.result(file.raw(), direction)
    }

    /// Whether the operation in flight on `file` has finished, with a zero
    /// wait: `None` while it runs; how many bytes it moved, or its error,
    /// once it has, after which nothing is in flight. A thread waiting on
    /// `file`'s event calls it when the event is set. With nothing in
    /// flight, it is an error.
    pub fn poll(&mut self, file: &EventFile) -> Option<io::Result<usize>> {
        let Some(direction) = self.flight else {
            return Some(Err(idle()));
        };
        match self.result(file.raw(), direction) {
            Err(error) if error.raw_os_error() == Some(ERROR_IO_INCOMPLETE.0.cast_signed()) => None,
            done => {
                // Finished, well or not: the kernel is done with the
                // slot's memory.
                self.flight = None;
                Some(done)
            }
        }
    }

    /// Waits for the operation in flight on `file` to finish, and returns
    /// how many bytes it moved, or its error.
    ///
    /// # Errors
    ///
    /// Returns the operation's error, or an error if nothing is in flight.
    pub fn wait(&mut self, file: &EventFile) -> io::Result<usize> {
        loop {
            if let Some(done) = self.poll(file) {
                return done;
            }
            crate::event::wait_any(&[file.event()], None)?;
        }
    }

    /// Cancels the read in flight on `file`, if one is, and waits until it
    /// has ended, so the slot can be dropped. Only a read is ever
    /// cancelled: it loses nothing the writer wrote, which stays in the
    /// pipe. A write, once started, is always finished.
    ///
    /// # Errors
    ///
    /// Returns an error, cancelling and waiting for nothing, if the
    /// operation in flight is a write.
    pub fn cancel_read(&mut self, file: &EventFile) -> io::Result<()> {
        match self.flight {
            None => return Ok(()),
            Some(Direction::Write) => return Err(write_in_flight()),
            Some(Direction::Read) => {}
        }
        // SAFETY: the read in flight was started on `file` with this
        // OVERLAPPED, which stays put until the wait below sees it end.
        let overlapped = unsafe { &raw const (*self.operation.as_ptr()).overlapped };
        // SAFETY: as above; cancelling only asks the read to end.
        let _ = unsafe { CancelIoEx(file.raw(), Some(overlapped)) };
        // The read ends, cancelled or having completed first, and the
        // event is set either way.
        let _ = self.wait(file);
        Ok(())
    }

    /// Asks the read in flight on `file`, a port's, to end, without
    /// waiting: its completion still comes through the port, cancelled or
    /// having completed first, and the slot is kept until
    /// [`complete`](Self::complete) takes it. Returns whether a read was in
    /// flight. Only a read is ever cancelled, as in
    /// [`cancel_read`](Self::cancel_read).
    ///
    /// # Errors
    ///
    /// Returns an error, cancelling nothing, if the operation in flight is
    /// a write.
    pub fn cancel_read_on_port(&mut self, file: &PortFile) -> io::Result<bool> {
        match self.flight {
            None => return Ok(false),
            Some(Direction::Write) => return Err(write_in_flight()),
            Some(Direction::Read) => {}
        }
        // SAFETY: the read in flight was started on `file` with this
        // OVERLAPPED, which stays put until its completion is taken.
        let overlapped = unsafe { &raw const (*self.operation.as_ptr()).overlapped };
        // SAFETY: as above; cancelling only asks the read to end. A read
        // that completed first is not found, which the completion shows.
        let _ = unsafe { CancelIoEx(OverlappedFile::raw(file), Some(overlapped)) };
        Ok(true)
    }

    /// The finished operation's outcome, from its OVERLAPPED.
    fn result(&mut self, file: HANDLE, direction: Direction) -> io::Result<usize> {
        let mut moved = 0u32;
        // SAFETY: the operation has finished, or `poll` asks whether it
        // has, so the OVERLAPPED is only read, by the call below, which
        // reads what the kernel finished writing.
        let overlapped = unsafe { &raw const (*self.operation.as_ptr()).overlapped };
        // SAFETY: as above; `bwait` is false, so nothing waits.
        let result = unsafe { GetOverlappedResult(file, overlapped, &raw mut moved, false) };
        result.map_err(win32_error)?;
        let moved = crate::usize_from(moved);
        // SAFETY: nothing is in flight, so the operation is only this
        // slot's.
        let operation = unsafe { self.operation.as_mut() };
        if direction == Direction::Read {
            operation.filled = moved.min(operation.buffer.len());
        } else if operation.buffer.capacity() > WRITE_KEPT_BYTES {
            // A large write's bytes are not kept once it is done.
            operation.buffer.clear();
            operation.buffer.shrink_to(WRITE_KEPT_BYTES);
        }
        Ok(moved)
    }

    /// The bytes the last read brought, once it has finished.
    ///
    /// # Errors
    ///
    /// Returns an error if an operation is in flight, whose buffer the
    /// kernel may still be writing.
    pub fn data(&self) -> io::Result<&[u8]> {
        if self.flight.is_some() {
            return Err(busy());
        }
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

/// The error of an operation asked of a slot that has one in flight: one
/// operation at a time.
fn busy() -> io::Error {
    io::Error::new(
        io::ErrorKind::ResourceBusy,
        "the slot has an operation in flight: one operation at a time",
    )
}

/// The error of asking a slot with nothing in flight for its operation.
fn idle() -> io::Error {
    io::Error::other("the slot has no operation in flight")
}

/// The error of cancelling a slot's write: only a read is ever cancelled.
fn write_in_flight() -> io::Error {
    io::Error::other("only a read is ever cancelled, and a write is in flight")
}

impl Drop for PipeIo {
    fn drop(&mut self) {
        if self.flight.is_some() {
            // The kernel may still write to the operation's memory: leak it
            // rather than free it under the kernel. Owners wait for the
            // completion first, which a closed pipe or an exited child
            // brings; this is the last line of defence.
            return;
        }
        // SAFETY: allocated by `Box::leak` in `new` and freed once, here,
        // with nothing in flight.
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
mod tests {
    use std::fs::File;
    use std::io::{Read, Write};

    use windows::Wdk::Storage::FileSystem::{
        FILE_MODE_INFORMATION, FILE_SYNCHRONOUS_IO_ALERT, FileModeInformation,
        NtQueryInformationFile,
    };

    use super::*;

    /// A failure to open the pipe file system's root is not kept: the
    /// next call opens it, and only a success is kept.
    #[test]
    fn a_failed_open_is_tried_again_and_only_a_success_is_kept() {
        let slot = Mutex::new(None);
        assert_eq!(opened_once(&slot, || Err::<isize, i32>(5)), Err(5));
        assert_eq!(opened_once(&slot, || Ok::<isize, i32>(7)), Ok(7));
        assert_eq!(
            opened_once(&slot, || -> Result<isize, i32> { panic!("opened again") }),
            Ok(7)
        );
    }

    /// Whether `handle` was opened for synchronous I/O.
    fn is_synchronous(handle: &OwnedHandle) -> bool {
        let mut mode = FILE_MODE_INFORMATION::default();
        let mut status = IO_STATUS_BLOCK::default();
        // SAFETY: an open handle; `mode` is the class's structure, written
        // by the call.
        unsafe {
            NtQueryInformationFile(
                HANDLE(handle.as_raw_handle()),
                &raw mut status,
                (&raw mut mode).cast(),
                u32::try_from(size_of::<FILE_MODE_INFORMATION>()).expect("small"),
                FileModeInformation,
            )
        }
        .ok()
        .expect("the mode is readable");
        mode.Mode & (FILE_SYNCHRONOUS_IO_NONALERT.0 | FILE_SYNCHRONOUS_IO_ALERT.0) != 0
    }

    #[test]
    fn the_other_end_is_overlapped_or_synchronous_as_asked() {
        let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        assert!(!is_synchronous(&ours), "Verbatim's end is overlapped");
        assert!(!is_synchronous(&theirs), "the other end is overlapped");
        let (_, theirs) = pipe(Flow::Outbound, 0, End::Synchronous).expect("a pipe");
        assert!(is_synchronous(&theirs), "the other end is synchronous");
    }

    #[test]
    fn a_read_on_an_overlapped_other_end_waits_and_completes_through_the_port() {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let ours = port.associate(ours, 1).expect("associated");
        let theirs = port.associate(theirs, 2).expect("associated");
        let mut reading = PipeIo::new(64);
        assert!(matches!(reading.read(&theirs), Started::Pending));
        let mut writing = PipeIo::new(0);
        assert!(matches!(writing.write(&ours, b"three\n"), Started::Done(6)));
        let mut completions = Completions::with_capacity(4);
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let completion = completions.iter().next().expect("one completion");
        assert_eq!(completion.key, 2);
        assert_eq!(reading.complete(&theirs, &completion).expect("read"), 6);
        assert_eq!(reading.data().expect("finished"), b"three\n");
    }

    #[test]
    fn an_overlapped_write_reaches_a_synchronous_end() {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Outbound, 0, End::Synchronous).expect("a pipe");
        let ours = port.associate(ours, 7).expect("associated");
        let mut slot = PipeIo::new(0);
        assert!(matches!(slot.write(&ours, b"one\n"), Started::Done(4)));
        let mut read = [0u8; 4];
        File::from(theirs).read_exact(&mut read).expect("read");
        assert_eq!(&read, b"one\n");
    }

    #[test]
    fn a_read_that_waits_completes_through_the_port_when_a_synchronous_end_writes() {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
        let ours = port.associate(ours, 9).expect("associated");
        let mut slot = PipeIo::new(64);
        assert!(matches!(slot.read(&ours), Started::Pending));
        File::from(theirs).write_all(b"two\n").expect("written");
        let mut completions = Completions::with_capacity(4);
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let completion = completions.iter().next().expect("one completion");
        assert_eq!(completion.key, 9);
        assert!(slot.owns(&completion));
        assert_eq!(slot.complete(&ours, &completion).expect("read"), 4);
        assert_eq!(slot.data().expect("finished"), b"two\n");
    }

    /// Asserts `error` is the one a slot with an operation in flight
    /// answers with.
    fn assert_busy(error: &io::Error) {
        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
        assert_eq!(
            error.to_string(),
            "the slot has an operation in flight: one operation at a time"
        );
    }

    /// Asserts `error` is the one cancelling a slot's write answers with.
    fn assert_write_in_flight(error: &io::Error) {
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert_eq!(
            error.to_string(),
            "only a read is ever cancelled, and a write is in flight"
        );
    }

    /// A write far larger than its pipe's buffer, which waits until the
    /// other end reads it.
    const LARGE: usize = 64 * 1024;

    /// A slot whose read is in flight refuses a read, a read of a given
    /// size, a write and its data, touching nothing, and its read then
    /// completes as if they had never been asked for.
    #[test]
    fn a_slot_with_a_read_in_flight_refuses_every_other_operation_and_keeps_its_read() {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
        let ours = port.associate(ours, 3).expect("associated");
        let mut slot = PipeIo::new(64);
        assert!(matches!(slot.read(&ours), Started::Pending));
        let Started::Failed(read) = slot.read(&ours) else {
            panic!("a second read is refused");
        };
        assert_busy(&read);
        let Started::Failed(sized) = slot.read_up_to(&ours, 8) else {
            panic!("a sized read is refused");
        };
        assert_busy(&sized);
        let Started::Failed(write) = slot.write(&ours, b"no") else {
            panic!("a write is refused");
        };
        assert_busy(&write);
        let mut put_called = false;
        let Ok(Started::Failed(put)) = slot.write_with(&ours, |_| {
            put_called = true;
            Ok::<(), io::Error>(())
        }) else {
            panic!("a write of put bytes is refused");
        };
        assert_busy(&put);
        assert!(
            !put_called,
            "nothing is put in the buffer of a read in flight"
        );
        assert_busy(&slot.data().expect_err("the read has not finished"));
        assert!(slot.in_flight(), "the read is still in flight");
        File::from(theirs).write_all(b"four").expect("written");
        let mut completions = Completions::with_capacity(4);
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let completion = completions.iter().next().expect("one completion");
        assert_eq!(slot.complete(&ours, &completion).expect("read"), 4);
        assert_eq!(slot.data().expect("finished"), b"four");
    }

    /// A completion that is not the slot's operation's, or comes with
    /// nothing in flight, is refused, and the slot is left as it was.
    #[test]
    fn a_completion_not_of_the_slots_operation_in_flight_is_refused() {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
        let ours = port.associate(ours, 4).expect("associated");
        let mut slot = PipeIo::new(64);
        port.post(4).expect("posted");
        let mut completions = Completions::with_capacity(4);
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let posted = completions.iter().next().expect("one completion");
        let idle = slot
            .complete(&ours, &posted)
            .expect_err("nothing is in flight");
        assert_eq!(idle.kind(), io::ErrorKind::Other);
        assert_eq!(
            idle.to_string(),
            "a completion for no operation of this slot's in flight"
        );
        assert!(!slot.in_flight());
        assert!(matches!(slot.read(&ours), Started::Pending));
        let foreign = slot
            .complete(&ours, &posted)
            .expect_err("the completion is not the read's");
        assert_eq!(foreign.kind(), io::ErrorKind::Other);
        assert!(slot.in_flight(), "the read is still in flight");
        File::from(theirs).write_all(b"five!").expect("written");
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let completion = completions.iter().next().expect("one completion");
        assert_eq!(slot.complete(&ours, &completion).expect("read"), 5);
        assert_eq!(slot.data().expect("finished"), b"five!");
    }

    /// Polling or waiting on a slot with nothing in flight is an error,
    /// and leaves nothing in flight.
    #[test]
    fn polling_a_slot_with_nothing_in_flight_is_an_error() {
        let (ours, _theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
        let file = EventFile::new(ours).expect("an event file");
        let mut slot = PipeIo::new(64);
        for error in [
            slot.poll(&file)
                .expect("an answer")
                .expect_err("nothing in flight"),
            slot.wait(&file).expect_err("nothing in flight"),
        ] {
            assert_eq!(error.kind(), io::ErrorKind::Other);
            assert_eq!(error.to_string(), "the slot has no operation in flight");
        }
        assert!(!slot.in_flight());
    }

    /// Cancelling a read on a slot whose write is in flight cancels
    /// nothing, and the write still finishes whole.
    #[test]
    fn a_write_in_flight_is_never_cancelled() {
        let (ours, theirs) = pipe(Flow::Outbound, 0, End::Synchronous).expect("a pipe");
        let file = EventFile::new(ours).expect("an event file");
        let mut slot = PipeIo::new(0);
        let bytes = vec![7u8; LARGE];
        assert!(matches!(slot.write(&file, &bytes), Started::Pending));
        assert_write_in_flight(&slot.cancel_read(&file).expect_err("a write is in flight"));
        assert!(slot.in_flight(), "the write is still in flight");
        let mut read = vec![0u8; LARGE];
        File::from(theirs).read_exact(&mut read).expect("read");
        assert_eq!(read, bytes);
        assert_eq!(slot.wait(&file).expect("written"), LARGE);
    }

    /// The same on a port: cancelling a read while a write is in flight
    /// cancels nothing, and the write completes through the port.
    #[test]
    fn a_write_in_flight_on_a_port_is_never_cancelled() {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Outbound, 0, End::Synchronous).expect("a pipe");
        let ours = port.associate(ours, 5).expect("associated");
        let mut slot = PipeIo::new(0);
        let bytes = vec![9u8; LARGE];
        assert!(matches!(slot.write(&ours, &bytes), Started::Pending));
        assert_write_in_flight(
            &slot
                .cancel_read_on_port(&ours)
                .expect_err("a write is in flight"),
        );
        assert!(slot.in_flight(), "the write is still in flight");
        let mut read = vec![0u8; LARGE];
        File::from(theirs).read_exact(&mut read).expect("read");
        assert_eq!(read, bytes);
        let mut completions = Completions::with_capacity(4);
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let completion = completions.iter().next().expect("one completion");
        assert_eq!(slot.complete(&ours, &completion).expect("written"), LARGE);
    }
}
