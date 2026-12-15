//! The server's pipe: one instance per client, its reads and writes overlapped.

use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;

use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, WAIT_EVENT, WAIT_OBJECT_0,
};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForMultipleObjects};
use windows::core::{HRESULT, PCWSTR};

use super::ShutdownEvent;
use super::security::SecurityDescriptor;

/// A raw named-pipe instance, closed and disconnected on drop.
///
/// Holds one overlapped handle to the pipe instance, shared by the
/// connection's reader and writer threads, plus one completion event per
/// direction; the module documentation explains why overlapped I/O, not a
/// duplicated handle, keeps a pending read from blocking a write.
pub(super) struct RawPipe {
    handle: OwnedHandle,
    /// Dedicated to `ConnectNamedPipe` (issued once, from the accept
    /// thread, before handoff, and waited on beside the server's
    /// [`ShutdownEvent`]) and every subsequent `ReadFile` (issued
    /// serially thereafter from the connection's reader thread). One event
    /// per direction is required: overlapped operations on the same handle
    /// in different directions can be genuinely concurrent, and each needs
    /// its own completion signal.
    read_event: OwnedHandle,
    /// Dedicated to every `WriteFile`, issued serially from the
    /// connection's writer thread.
    write_event: OwnedHandle,
}

// Each handle is an `OwnedHandle`, which the standard library makes `Send`
// and `Sync`, so `RawPipe` is too with no claim of its own. `handle` is
// used from two threads (the connection's reader and writer), each issuing
// only its own direction of I/O (`ReadFile`/`ConnectNamedPipe` versus
// `WriteFile`) with its own `OVERLAPPED` and event, Microsoft's documented
// pattern for one handle shared by threads that each perform a different
// kind of operation on it. `disconnect` (`DisconnectNamedPipe`) is also
// called from the writer thread and from `ControlServer`'s drop while a
// read is pending; the pending operations then complete with an error,
// each waited for before its stack `OVERLAPPED` goes away.

/// How [`RawPipe::connect`] ended without an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Connected {
    /// A client attached to the instance.
    Client,
    /// The server's [`ShutdownEvent`] was set first; the connect was
    /// cancelled, and any client that attached meanwhile is disconnected
    /// when the instance is dropped.
    Shutdown,
}

impl RawPipe {
    /// The pipe instance's handle, for a call; it stays owned here.
    fn handle(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }

    /// The event of `ConnectNamedPipe` and the reads.
    fn read_event(&self) -> HANDLE {
        HANDLE(self.read_event.as_raw_handle())
    }

    /// The event of the writes.
    fn write_event(&self) -> HANDLE {
        HANDLE(self.write_event.as_raw_handle())
    }

    /// Connects this instance, blocking the calling thread until a client
    /// attaches or `shutdown` is set. Uses `read_event` since it runs
    /// before handoff to the reader thread, which reuses the same event for
    /// its `ReadFile` calls.
    pub(super) fn connect(&self, shutdown: &ShutdownEvent) -> windows::core::Result<Connected> {
        let mut overlapped = OVERLAPPED {
            hEvent: self.read_event(),
            ..OVERLAPPED::default()
        };
        // SAFETY: `overlapped` stays valid until the connect has completed:
        // every path below that leaves it pending waits for it first.
        let result = unsafe { ConnectNamedPipe(self.handle(), Some(&raw mut overlapped)) };
        match result {
            Ok(()) => return Ok(Connected::Client),
            Err(error) if error.code() == HRESULT::from_win32(ERROR_PIPE_CONNECTED.0) => {
                return Ok(Connected::Client);
            }
            Err(error) if error.code() == HRESULT::from_win32(ERROR_IO_PENDING.0) => {}
            Err(error) => return Err(error),
        }
        // The connect is pending. When both events are signalled the wait
        // reports the connect, the lower index; the accept loop then sees
        // the shutdown and drops the client.
        // SAFETY: both handles are valid events: `read_event` is owned by
        // this instance, and `shutdown` is borrowed for the whole call.
        let woke = unsafe {
            WaitForMultipleObjects(&[self.read_event(), shutdown.raw()], false, INFINITE)
        };
        let mut transferred = 0u32;
        if woke == WAIT_OBJECT_0 {
            // SAFETY: `overlapped` is still valid, and the connect has
            // completed, so this does not wait.
            return unsafe {
                GetOverlappedResult(
                    self.handle(),
                    &raw const overlapped,
                    &raw mut transferred,
                    false,
                )
            }
            .map(|()| Connected::Client);
        }
        // Shutdown, or a failed wait, whose error is taken before the calls
        // below replace it: cancel the connect and wait for it to finish
        // before `overlapped` goes away. The cancel fails harmlessly when a
        // client attached in the meantime, and the wait then reports that
        // connect; either way this instance is not handed on.
        let wait_error =
            (woke != WAIT_EVENT(WAIT_OBJECT_0.0 + 1)).then(windows::core::Error::from_thread);
        // SAFETY: `overlapped` is the pending operation's own, still valid.
        let _ = unsafe { CancelIoEx(self.handle(), Some(&raw const overlapped)) };
        // SAFETY: as above; this blocks until the connect has completed or
        // been cancelled.
        let _ = unsafe {
            GetOverlappedResult(
                self.handle(),
                &raw const overlapped,
                &raw mut transferred,
                true,
            )
        };
        wait_error.map_or(Ok(Connected::Shutdown), Err)
    }

    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        let mut overlapped = OVERLAPPED {
            hEvent: self.read_event(),
            ..OVERLAPPED::default()
        };
        // SAFETY: `buf` and `overlapped` are valid, exclusively-borrowed
        // for the duration of this call (including the blocking wait
        // below); this thread is the only one that ever issues `ReadFile`
        // on this handle. The count comes from `GetOverlappedResult`, so
        // none is asked for here, as the documentation advises for an
        // overlapped read.
        let result = unsafe { ReadFile(self.handle(), Some(buf), None, Some(&raw mut overlapped)) };
        if let Err(error) = &result {
            if error.code() == HRESULT::from_win32(ERROR_BROKEN_PIPE.0) {
                return Ok(0);
            }
            if error.code() != HRESULT::from_win32(ERROR_IO_PENDING.0) {
                return Err(io::Error::other(error.clone()));
            }
        }
        let mut transferred = 0u32;
        // SAFETY: `overlapped` is still valid; blocks until the read (which
        // may have already completed above) finishes.
        match unsafe {
            GetOverlappedResult(
                self.handle(),
                &raw const overlapped,
                &raw mut transferred,
                true,
            )
        } {
            Ok(()) => usize::try_from(transferred).map_err(io::Error::other),
            Err(error) if error.code() == HRESULT::from_win32(ERROR_BROKEN_PIPE.0) => Ok(0),
            Err(error) => Err(io::Error::other(error)),
        }
    }

    fn write_all(&self, mut buf: &[u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let mut overlapped = OVERLAPPED {
                hEvent: self.write_event(),
                ..OVERLAPPED::default()
            };
            // SAFETY: `buf` and `overlapped` are valid for the duration of
            // this call (including the blocking wait below); this thread
            // is the only one that ever issues `WriteFile` on this handle.
            // The count comes from `GetOverlappedResult`, as for a read.
            let result =
                unsafe { WriteFile(self.handle(), Some(buf), None, Some(&raw mut overlapped)) };
            if let Err(error) = &result
                && error.code() != HRESULT::from_win32(ERROR_IO_PENDING.0)
            {
                return Err(io::Error::other(error.clone()));
            }
            let mut transferred = 0u32;
            // SAFETY: `overlapped` is still valid; blocks until the write
            // (which may have already completed above) finishes.
            unsafe {
                GetOverlappedResult(
                    self.handle(),
                    &raw const overlapped,
                    &raw mut transferred,
                    true,
                )
            }
            .map_err(io::Error::other)?;
            let written = usize::try_from(transferred).map_err(io::Error::other)?;
            buf = buf.get(written..).ok_or_else(|| {
                io::Error::other(format!("a write of {} bytes reported {written}", buf.len()))
            })?;
        }
        Ok(())
    }

    /// Forces any blocked `ReadFile`/`WriteFile` on this instance (on any
    /// thread) to fail, and disconnects the client.
    pub(super) fn disconnect(&self) {
        // SAFETY: `self.handle` is a valid named-pipe server handle.
        unsafe {
            let _ = DisconnectNamedPipe(self.handle());
        }
    }
}

impl Drop for RawPipe {
    fn drop(&mut self) {
        // Disconnected first; its handles then close as its fields drop.
        self.disconnect();
    }
}

/// A `Read` view of one end of a [`RawPipe`], for wrapping in `BufReader`.
pub(super) struct PipeReader(pub(super) Arc<RawPipe>);

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

/// A `Write` view of one end of a [`RawPipe`], owned by the writer thread.
pub(super) struct PipeWriter(pub(super) Arc<RawPipe>);

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Creates one named-pipe server instance, ready to accept a connection.
/// The `first` instance insists on being the pipe's first: if the name
/// already exists, it was created by someone else, whose server clients
/// would otherwise reach, so the call fails instead.
pub(super) fn create_pipe_instance(
    pipe_name: &str,
    security: &SecurityDescriptor,
    first: bool,
) -> io::Result<RawPipe> {
    let handle = pipe_handle(pipe_name, security, first)?;
    let create_event = || -> io::Result<OwnedHandle> {
        // SAFETY: manual-reset, initially-unsignaled, unnamed event; no
        // preconditions.
        let event =
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(io::Error::other)?;
        // SAFETY: the event was just created, and nothing else owns it.
        Ok(unsafe { OwnedHandle::from_raw_handle(event.0) })
    };
    let read_event = create_event()?;
    let write_event = create_event()?;

    Ok(RawPipe {
        handle,
        read_event,
        write_event,
    })
}

/// One overlapped, duplex, byte-mode instance of the pipe `pipe_name`,
/// open to its owner alone and to no remote client; the first instance
/// when `first`, which fails when another process holds the name.
pub(crate) fn pipe_handle(
    pipe_name: &str,
    security: &SecurityDescriptor,
    first: bool,
) -> io::Result<OwnedHandle> {
    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>())
            .map_err(io::Error::other)?,
        lpSecurityDescriptor: security.0.0,
        bInheritHandle: false.into(),
    };
    // `FILE_FLAG_OVERLAPPED` is set (see this module's doc comment for why:
    // a synchronous handle serializes reads and writes at the driver level
    // even across independent handles to the same instance).
    let mut open_mode = PIPE_ACCESS_DUPLEX;
    open_mode.0 |= FILE_FLAG_OVERLAPPED.0;
    if first {
        open_mode.0 |= FILE_FLAG_FIRST_PIPE_INSTANCE.0;
    }
    // SAFETY: `wide` is a valid, null-terminated wide string; `attributes`
    // is valid for the duration of this call and points at a security
    // descriptor kept alive by the caller.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            4096,
            4096,
            0,
            Some(&raw const attributes),
        )
    };
    if handle.is_invalid() {
        // The thread's last error, which `CreateNamedPipeW` set: a pipe held
        // by another process is `ERROR_ACCESS_DENIED`.
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle was just created, and nothing else owns it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}
