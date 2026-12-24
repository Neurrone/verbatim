//! The completion port, what arrives through it, and the files that join it or
//! signal an event.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::time::Duration;

use windows::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::SetFileCompletionNotificationModes;
use windows::Win32::System::IO::{
    CreateIoCompletionPort, GetQueuedCompletionStatusEx, OVERLAPPED, OVERLAPPED_ENTRY,
    PostQueuedCompletionStatus,
};
use windows::Win32::System::Threading::GetCurrentProcess;

use super::win32_error;
use crate::event::Event;

/// `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS` (`winbase.h`): an operation that
/// completes at once queues no completion to the port.
const FILE_SKIP_COMPLETION_PORT_ON_SUCCESS: u8 = 1;

/// `FILE_SKIP_SET_EVENT_ON_HANDLE` (`winbase.h`): the handle's own event is
/// not signaled when an operation completes, since nothing waits on it.
const FILE_SKIP_SET_EVENT_ON_HANDLE: u8 = 2;

/// An I/O completion port: where the overlapped operations of every file
/// associated with it complete, and where other threads post wake-ups, all
/// taken by one thread waiting in [`Port::wait`].
#[derive(Debug)]
pub struct Port {
    handle: OwnedHandle,
}

/// What wakes the thread waiting on a file's port, for the file's reader to
/// go on at a later turn.
pub trait Wakes {
    /// Posts a wake under `file`'s key, behind everything posted before it.
    ///
    /// # Errors
    ///
    /// The port refused it, or `file` is known not to be the port's.
    fn wake(&self, file: &PortFile) -> io::Result<()>;
}

impl Wakes for Port {
    fn wake(&self, file: &PortFile) -> io::Result<()> {
        self.post(file.key())
    }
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

    /// A port whose every wait fails: an event's handle, which is no port.
    #[cfg(test)]
    pub(crate) fn unwaitable() -> Self {
        // SAFETY: an unnamed, unsecured event; the handle returned is owned
        // below.
        let event =
            unsafe { windows::Win32::System::Threading::CreateEventW(None, false, false, None) }
                .expect("an event");
        Self {
            // SAFETY: a valid handle just returned, owned by nothing else.
            handle: unsafe { OwnedHandle::from_raw_handle(event.0) },
        }
    }

    pub(crate) fn raw(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }

    /// Associates `file`, opened for overlapped I/O, with the port under
    /// `key`, which every completion of its operations carries, and asks
    /// the system to queue no completion for an operation that finishes at
    /// once. Only a file associated this way can be used with a
    /// [`PipeIo`](super::PipeIo).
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

/// `timeout` in the whole milliseconds a system wait takes, rounded up:
/// rounded down, a wait of less than a millisecond would be none, and a
/// caller looping to a deadline would spin. The system may still end a wait
/// up to a clock tick early, which [`crate::event::wait_any`] waits out.
/// Capped below `INFINITE`, which would wait for ever.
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
    pub(super) overlapped: *mut OVERLAPPED,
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
/// ([`crate::event::wait_any`]) rather than on a port: a synthesizer
/// host reading Core's commands and writing its audio. The event is reset as each operation starts and set when it finishes, at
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

/// A file a [`PipeIo`](super::PipeIo) can run operations on: a [`PortFile`], whose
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
