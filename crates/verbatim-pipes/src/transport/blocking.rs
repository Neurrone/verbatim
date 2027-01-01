//! An overlapped end read or written by a thread that blocks on it.

use std::io::{self, Read};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use verbatim_win32::values::win32_error;
use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, HANDLE, WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::PeekNamedPipe;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use super::frame::EVENT_PIPE_BUFFER;

/// An overlapped pipe end read by a thread that blocks until each read
/// completes, as a [`Read`]: what a test's harness or a stand-in child
/// reads a pipe through. The end of the pipe, its writer having closed
/// it, reads as the end of the stream.
pub struct BlockingReader {
    pipe: OwnedHandle,
    /// The event each read's completion signals.
    event: OwnedHandle,
}

impl BlockingReader {
    /// Reads `pipe`, an end opened for overlapped I/O and not associated
    /// with a completion port.
    ///
    /// # Errors
    ///
    /// Returns the error if the event a read waits on cannot be created.
    pub fn new(pipe: OwnedHandle) -> io::Result<Self> {
        Ok(Self {
            pipe,
            event: manual_reset_event()?,
        })
    }
}

impl BlockingReader {
    /// How many bytes wait in the pipe, read by nobody yet: what a test
    /// that has had the writer's word that everything is written checks to
    /// know nothing more was said.
    ///
    /// # Errors
    ///
    /// Returns the error of the peek; a broken pipe, the writer gone with
    /// nothing left, is [`io::ErrorKind::BrokenPipe`].
    pub fn available(&self) -> io::Result<usize> {
        let mut available = 0u32;
        // SAFETY: an open pipe handle; only the count is written.
        unsafe {
            PeekNamedPipe(
                HANDLE(self.pipe.as_raw_handle()),
                None,
                0,
                None,
                Some(&raw mut available),
                None,
            )
        }
        .map_err(win32_error)?;
        Ok(verbatim_win32::values::usize_from(available))
    }
}

impl Read for BlockingReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        blocking_io(&self.pipe, &self.event, Io::Read(buffer), None).map(Option::unwrap_or_default)
    }
}

/// An overlapped pipe end written by a thread that blocks until each write
/// completes, as a [`std::io::Write`]: for a child that writes one message
/// at a time and has no completion port, such as the stand-in children of
/// the tests.
pub struct BlockingWriter {
    pipe: OwnedHandle,
    /// The event each write's completion signals.
    event: OwnedHandle,
}

impl BlockingWriter {
    /// Writes `pipe`, an end opened for overlapped I/O and not associated
    /// with a completion port.
    ///
    /// # Errors
    ///
    /// Returns the error if the event a write waits on cannot be created.
    pub fn new(pipe: OwnedHandle) -> io::Result<Self> {
        Ok(Self {
            pipe,
            event: manual_reset_event()?,
        })
    }
}

impl std::io::Write for BlockingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        blocking_io(&self.pipe, &self.event, Io::Write(bytes), None).map(Option::unwrap_or_default)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// An unnamed manual-reset event, owned.
fn manual_reset_event() -> io::Result<OwnedHandle> {
    // SAFETY: a manual-reset event, unnamed, with default security; the
    // handle returned is owned below.
    let event = unsafe { CreateEventW(None, true, false, None) }.map_err(win32_error)?;
    // SAFETY: a valid handle just returned, owned by nothing else.
    Ok(unsafe { OwnedHandle::from_raw_handle(event.0) })
}

/// One blocking operation on an overlapped end.
enum Io<'a> {
    Read(&'a mut [u8]),
    Write(&'a [u8]),
}

/// Runs `io` on `pipe` and waits for it, at most `timeout` for a read:
/// how many bytes it moved, `None` for a read that timed out and was
/// cancelled. A broken pipe moves nothing.
fn blocking_io(
    pipe: &OwnedHandle,
    event: &OwnedHandle,
    io: Io<'_>,
    timeout: Option<std::time::Duration>,
) -> io::Result<Option<usize>> {
    let pipe = HANDLE(pipe.as_raw_handle());
    let mut overlapped = OVERLAPPED {
        hEvent: HANDLE(event.as_raw_handle()),
        ..OVERLAPPED::default()
    };
    // The buffer and the OVERLAPPED outlive the operation: whether it
    // completes at once or pends, this function returns only once
    // GetOverlappedResult, told to wait, has seen it finish, after
    // cancelling a read that timed out.
    let started = match io {
        // SAFETY: as above.
        Io::Read(buffer) => unsafe {
            ReadFile(pipe, Some(buffer), None, Some(&raw mut overlapped))
        },
        // SAFETY: as above.
        Io::Write(bytes) => unsafe {
            WriteFile(pipe, Some(bytes), None, Some(&raw mut overlapped))
        },
    };
    match started {
        Ok(()) => {}
        Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {
            if let Some(timeout) = timeout {
                let milliseconds = verbatim_win32::values::wait_milliseconds(timeout);
                // SAFETY: the event is open; the wait only reads it.
                let waited =
                    unsafe { WaitForSingleObject(HANDLE(event.as_raw_handle()), milliseconds) };
                if waited == WAIT_TIMEOUT {
                    // SAFETY: the operation started above on this handle
                    // with this OVERLAPPED; cancelling a read loses no
                    // data, and the wait below sees it finish.
                    let _ = unsafe { CancelIoEx(pipe, Some(&raw const overlapped)) };
                }
            }
        }
        Err(error) if error.code() == ERROR_BROKEN_PIPE.to_hresult() => return Ok(Some(0)),
        Err(error) => return Err(win32_error(error)),
    }
    let mut moved = 0u32;
    // SAFETY: the operation started above on this handle with this
    // OVERLAPPED; the call waits for it to finish.
    match unsafe { GetOverlappedResult(pipe, &raw const overlapped, &raw mut moved, true) } {
        Ok(()) => Ok(Some(verbatim_win32::values::usize_from(moved))),
        Err(error) if error.code() == ERROR_BROKEN_PIPE.to_hresult() => Ok(Some(0)),
        Err(error) if error.code() == ERROR_OPERATION_ABORTED.to_hresult() => Ok(None),
        Err(error) => Err(win32_error(error)),
    }
}

/// How many bytes a [`PortReader`](super::port_reader::PortReader) asks for when it does not know how long
/// the frame it is reading is: the event pipes' buffer.
pub(super) fn read_size() -> usize {
    verbatim_win32::values::usize_from(EVENT_PIPE_BUFFER)
}
