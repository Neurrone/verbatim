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

use std::io;
use std::marker::PhantomData;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_NON_DIRECTORY_FILE, FILE_SYNCHRONOUS_IO_NONALERT, NtOpenFile,
};
use windows::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING,
    ERROR_PIPE_CONNECTED, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE, NTSTATUS, UNICODE_STRING,
    WAIT_TIMEOUT, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_ATTRIBUTES, ReadFile, SYNCHRONIZE, SetFileCompletionNotificationModes, WriteFile,
};
use windows::Win32::System::IO::{
    CancelIoEx, CreateIoCompletionPort, GetOverlappedResult, GetQueuedCompletionStatusEx,
    IO_STATUS_BLOCK, OVERLAPPED, OVERLAPPED_ENTRY, PostQueuedCompletionStatus,
};
use windows::Win32::System::Pipes::ConnectNamedPipe;
use windows::Win32::System::Threading::GetCurrentProcess;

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

/// One completion or wake-up taken from a [`Port`]. Neither `Copy` nor
/// `Clone`, so no copy of one is kept past its turn to name a later
/// operation on the same slot:
///
/// ```compile_fail
/// use verbatim_process::overlapped::Completion;
///
/// fn kept(completion: Completion) -> (Completion, Completion) {
///     (completion, completion)
/// }
/// ```
#[derive(Debug)]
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

    /// A second handle to the same file, for a second owner of its other
    /// direction: the control plane's connection reads through one and
    /// writes through the other, each slot's owner holding its own. The
    /// file is associated once, so the duplicate's operations complete
    /// through the same port under the same key, and its notification
    /// modes are the file's.
    ///
    /// # Errors
    ///
    /// Returns the error if the handle cannot be duplicated.
    pub fn duplicate(&self) -> io::Result<Self> {
        let mut duplicate = HANDLE::default();
        // SAFETY: the calling process's pseudo-handle, which needs no closing.
        let this_process = unsafe { GetCurrentProcess() };
        let source = OverlappedFile::raw(self);
        // SAFETY: the source is open while `self` lives, and the duplicate
        // written is owned below.
        unsafe {
            DuplicateHandle(
                this_process,
                source,
                this_process,
                &raw mut duplicate,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
        }
        .map_err(win32_error)?;
        Ok(Self {
            // SAFETY: a valid handle just returned, owned by nothing else.
            file: unsafe { OwnedHandle::from_raw_handle(duplicate.0) },
            key: self.key,
        })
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
        let Started::Pending(reading) = PipeIo::new(64).read(&theirs) else {
            panic!("the read waits");
        };
        assert!(matches!(
            PipeIo::new(0).write(&ours, b"three\n"),
            Started::Done(_, 6)
        ));
        let mut completions = Completions::with_capacity(4);
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let completion = completions.iter().next().expect("one completion");
        assert_eq!(completion.key, 2);
        let (slot, read) = reading.complete(&theirs, &completion).expect("its own");
        assert_eq!(read.expect("read"), 6);
        assert_eq!(slot.data().expect("finished"), b"three\n");
    }

    #[test]
    fn an_overlapped_write_reaches_a_synchronous_end() {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Outbound, 0, End::Synchronous).expect("a pipe");
        let ours = port.associate(ours, 7).expect("associated");
        assert!(matches!(
            PipeIo::new(0).write(&ours, b"one\n"),
            Started::Done(_, 4)
        ));
        let mut read = [0u8; 4];
        File::from(theirs).read_exact(&mut read).expect("read");
        assert_eq!(&read, b"one\n");
    }

    #[test]
    fn a_read_that_waits_completes_through_the_port_when_a_synchronous_end_writes() {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
        let ours = port.associate(ours, 9).expect("associated");
        let Started::Pending(reading) = PipeIo::new(64).read(&ours) else {
            panic!("the read waits");
        };
        File::from(theirs).write_all(b"two\n").expect("written");
        let mut completions = Completions::with_capacity(4);
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let completion = completions.iter().next().expect("one completion");
        assert_eq!(completion.key, 9);
        assert!(reading.owns(&completion));
        let (slot, read) = reading.complete(&ours, &completion).expect("its own");
        assert_eq!(read.expect("read"), 4);
        assert_eq!(slot.data().expect("finished"), b"two\n");
    }

    /// A completion of an earlier operation on the same slot, which names
    /// its `OVERLAPPED` too, does not end a later operation still in
    /// flight: the slot stays in flight until the kernel is done with it.
    #[test]
    fn a_stale_completion_does_not_end_the_slots_next_operation() {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
        let ours = port.associate(ours, 9).expect("associated");
        let mut theirs = File::from(theirs);
        let Started::Pending(reading) = PipeIo::new(64).read(&ours) else {
            panic!("the read waits");
        };
        theirs.write_all(b"one\n").expect("written");
        let mut completions = Completions::with_capacity(4);
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let first = completions.iter().next().expect("one completion");
        // What a kept copy of the first completion would be.
        let stale = Completion {
            key: first.key,
            overlapped: first.overlapped,
        };
        let (slot, read) = reading.complete(&ours, &first).expect("its own");
        assert_eq!(read.expect("read"), 4);
        let Started::Pending(reading) = slot.read(&ours) else {
            panic!("the second read waits");
        };
        assert!(reading.owns(&stale), "the same slot, so the same address");
        let Err(reading) = reading.complete(&ours, &stale) else {
            panic!("a stale completion ended a read still in flight");
        };
        theirs.write_all(b"two\n").expect("written");
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let second = completions.iter().next().expect("one completion");
        let (slot, read) = reading.complete(&ours, &second).expect("its own");
        assert_eq!(read.expect("read"), 4);
        assert_eq!(slot.data().expect("finished"), b"two\n");
    }

    /// A write far larger than its pipe's buffer, which waits until the
    /// other end reads it.
    const LARGE: usize = 64 * 1024;

    /// A completion that is not the operation's is refused, and the
    /// operation stays in flight, then completes with its own.
    #[test]
    fn a_completion_not_of_the_operation_in_flight_is_refused() {
        let port = Port::new().expect("a port");
        let (ours, theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
        let ours = port.associate(ours, 4).expect("associated");
        port.post(4).expect("posted");
        let mut completions = Completions::with_capacity(4);
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let posted = completions.iter().next().expect("one completion");
        let Started::Pending(reading) = PipeIo::new(64).read(&ours) else {
            panic!("the read waits");
        };
        assert!(!reading.owns(&posted));
        let Err(reading) = reading.complete(&ours, &posted) else {
            panic!("the completion is not the read's");
        };
        File::from(theirs).write_all(b"five!").expect("written");
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let completion = completions.iter().next().expect("one completion");
        let (slot, read) = reading.complete(&ours, &completion).expect("its own");
        assert_eq!(read.expect("read"), 5);
        assert_eq!(slot.data().expect("finished"), b"five!");
    }

    /// A write on an event's file that waits ends by polling once the
    /// other end has read it all, and a poll before then gives the write
    /// back, still in flight.
    #[test]
    fn a_write_on_an_events_file_ends_when_polled_after_it_finishes() {
        let (ours, theirs) = pipe(Flow::Outbound, 0, End::Synchronous).expect("a pipe");
        let file = EventFile::new(ours).expect("an event file");
        let bytes = vec![7u8; LARGE];
        let Started::Pending(writing) = PipeIo::new(0).write(&file, &bytes) else {
            panic!("the write waits");
        };
        let Err(writing) = writing.poll(&file) else {
            panic!("the write has not finished");
        };
        let mut read = vec![0u8; LARGE];
        File::from(theirs).read_exact(&mut read).expect("read");
        assert_eq!(read, bytes);
        let (_, written) = writing.wait(&file).expect("the wait");
        assert_eq!(written.expect("written"), LARGE);
    }

    /// A cancelled read on a port ends through the port, aborted.
    #[test]
    fn a_cancelled_read_on_a_port_ends_aborted_through_the_port() {
        let port = Port::new().expect("a port");
        let (ours, _theirs) = pipe(Flow::Inbound, 0, End::Synchronous).expect("a pipe");
        let ours = port.associate(ours, 6).expect("associated");
        let Started::Pending(reading) = PipeIo::new(64).read(&ours) else {
            panic!("the read waits");
        };
        reading.cancel(&ours);
        let mut completions = Completions::with_capacity(4);
        assert_eq!(port.wait(&mut completions, None).expect("waited"), 1);
        let completion = completions.iter().next().expect("one completion");
        let (_, read) = reading.complete(&ours, &completion).expect("its own");
        assert_eq!(
            read.expect_err("cancelled").raw_os_error(),
            Some(
                windows::Win32::Foundation::ERROR_OPERATION_ABORTED
                    .0
                    .cast_signed()
            )
        );
    }
}
