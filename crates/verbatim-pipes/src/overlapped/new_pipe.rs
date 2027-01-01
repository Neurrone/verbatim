//! Making a pipe with no name, its ends overlapped or synchronous as asked.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Mutex, PoisonError};

use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_NON_DIRECTORY_FILE, FILE_SYNCHRONOUS_IO_NONALERT, NtOpenFile,
};
use windows::Win32::Foundation::{GENERIC_READ, HANDLE, NTSTATUS, UNICODE_STRING};
use windows::Win32::Storage::FileSystem::{
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_ATTRIBUTES, SYNCHRONIZE,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;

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
pub(super) fn opened_once<T: Copy, E>(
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
