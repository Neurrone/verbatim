//! The instance pipe (ADR 0010, "The guardian"): the one named
//! pipe whose first instance is the session's Verbatim, and the one channel
//! of a launch's request. One byte each way: a launch's request, the
//! guardian's answer.
//!
//! The guardian's end, [`InstancePipe`], is message-type and overlapped,
//! with one instance, created with `FILE_FLAG_FIRST_PIPE_INSTANCE`, open to
//! its own user alone, labelled at its own integrity level with no write
//! up and no read up, and closed to remote clients. Its one operation in
//! flight at a time is a [`Pending`], whose drop cancels it and waits for
//! its end, so no buffer is freed while the kernel may write it.
//!
//! A launch's end is a [`Client`].

use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use verbatim_recording::recorder::Recorder;
use verbatim_win32::signal::Signal;
use verbatim_win32::values::win32_error;
use verbatim_windows_calls::api::passed::InstancePipeApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING,
    ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED,
    ERROR_SEM_TIMEOUT, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree, WAIT_TIMEOUT,
    WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_MODE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeServerProcessId, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_MESSAGE, PIPE_WAIT, SetNamedPipeHandleState, WaitNamedPipeW,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, PWSTR};

use verbatim_win32::values::raw;

/// The session's instance pipe's name, `\\.\pipe\Verbatim-<session id>-<user
/// SID>`, one per user and session (ADR 0010, "The guardian").
///
/// # Errors
///
/// The error of a session or a user that cannot be read.
pub fn instance_name() -> io::Result<String> {
    let mut session = 0u32;
    // SAFETY: reads this process's session; `session` is a local.
    unsafe { ProcessIdToSessionId(std::process::id(), &raw mut session) }.map_err(win32_error)?;
    Ok(format!(r"\\.\pipe\Verbatim-{session}-{}", user_sid()?))
}

/// This process's user's SID, as a string.
fn user_sid() -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: this process's pseudo-handle; no precondition.
    let own = unsafe { GetCurrentProcess() };
    // SAFETY: this process's pseudo-handle; `token` is a local, closed
    // below.
    unsafe { OpenProcessToken(own, TOKEN_QUERY, &raw mut token) }.map_err(win32_error)?;
    let read = (|| {
        let mut needed = 0u32;
        // SAFETY: asks only for the size needed, an expected failure.
        let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &raw mut needed) };
        let mut buffer = vec![0u64; verbatim_win32::values::usize_from(needed.div_ceil(8))];
        // SAFETY: `buffer` holds `needed` bytes, aligned for `TOKEN_USER`.
        unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                needed,
                &raw mut needed,
            )
        }
        .map_err(win32_error)?;
        // SAFETY: the call filled `buffer` with a `TOKEN_USER`.
        let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
        let mut text = PWSTR::null();
        // SAFETY: a SID inside `buffer`, which outlives the call.
        unsafe { ConvertSidToStringSidW(user.User.Sid, &raw mut text) }.map_err(win32_error)?;
        // SAFETY: a NUL-terminated string the call allocated.
        let sid = unsafe { text.to_string() }.map_err(io::Error::other);
        // SAFETY: the string the call allocated, freed once.
        let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
        sid
    })();
    // SAFETY: the token opened above, closed once.
    let _ = unsafe { CloseHandle(token) };
    read
}

/// A security descriptor made from SDDL, freed at its drop.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    /// The instance pipe's: read and write for this user alone, and a
    /// mandatory label at this process's integrity level with no write up
    /// and no read up.
    fn instance() -> io::Result<Self> {
        let sid = user_sid()?;
        let level = verbatim_win32::integrity::own_integrity()
            .ok_or_else(|| io::Error::other("this process's integrity level cannot be read"))?;
        let sddl = format!("D:P(A;;GRGW;;;{sid})S:(ML;;NWNR;;;S-1-16-{level})");
        let wide = HSTRING::from(sddl);
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: a NUL-terminated string and a local out pointer.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &wide,
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
        }
        .map_err(win32_error)?;
        Ok(Self(descriptor))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the descriptor the conversion allocated, freed once.
        let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// What creating the instance pipe gave (ADR 0010, "The guardian").
#[derive(Debug)]
pub enum Created {
    /// This process holds the instance: it is the guardian.
    Instance(InstancePipe),
    /// Another process holds it.
    Held,
    /// The creation failed otherwise.
    Failed(io::Error),
}

/// The guardian's end of the instance pipe, held until its process ends.
#[derive(Debug)]
pub struct InstancePipe {
    file: Arc<OwnedHandle>,
    /// The event every operation on it sets as it ends.
    signal: Arc<Signal>,
}

/// Creates the instance pipe `name` as its first and only instance.
#[must_use]
pub fn create(name: &str) -> Created {
    let descriptor = match Descriptor::instance() {
        Ok(descriptor) => descriptor,
        Err(error) => return Created::Failed(error),
    };
    let signal = match Signal::new() {
        Ok(signal) => signal,
        Err(error) => return Created::Failed(error),
    };
    let Ok(size) = u32::try_from(size_of::<SECURITY_ATTRIBUTES>()) else {
        return Created::Failed(io::Error::other("no size"));
    };
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size,
        lpSecurityDescriptor: descriptor.0.0,
        bInheritHandle: false.into(),
    };
    let mut mode = PIPE_ACCESS_DUPLEX;
    mode.0 |= FILE_FLAG_OVERLAPPED.0 | FILE_FLAG_FIRST_PIPE_INSTANCE.0;
    // SAFETY: a NUL-terminated name, and attributes whose descriptor lives
    // past the call.
    let handle = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(name),
            mode,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            16,
            16,
            0,
            Some(&raw const attributes),
        )
    };
    if handle.is_invalid() {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(code) if code == i32::try_from(ERROR_ACCESS_DENIED.0).unwrap_or(-1) => {
                Created::Held
            }
            _ => Created::Failed(error),
        };
    }
    // SAFETY: a valid handle just made, owned by nothing else.
    let file = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    Created::Instance(InstancePipe {
        file: Arc::new(file),
        signal: Arc::new(signal),
    })
}

/// The memory of one operation in flight: its `OVERLAPPED` and its byte,
/// at an address that stays put while the kernel may use it.
#[repr(C)]
struct Operation {
    overlapped: OVERLAPPED,
    byte: u8,
}

/// What an operation on the instance pipe is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    /// Waiting for a launch to connect.
    Connecting,
    /// Reading a launch's request, or its close.
    Reading,
}

/// How an operation ended.
#[derive(Debug)]
pub enum Finished {
    /// A launch connected.
    Connected,
    /// A launch's one-byte message.
    Read(u8),
    /// The launch closed its end.
    Closed,
    /// It failed.
    Failed(io::Error),
}

/// One operation on the instance pipe in flight. Its drop cancels it and
/// waits for its end, so its memory is never freed while the kernel may
/// write it.
pub struct Pending {
    operation: Option<Box<Operation>>,
    doing: Doing,
    file: Arc<OwnedHandle>,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Pending")
            .field("doing", &self.doing)
            .finish_non_exhaustive()
    }
}

/// What starting an operation gave.
#[derive(Debug)]
pub enum Begun {
    /// It ended at once.
    Done(Finished),
    /// It waits; its end sets the pipe's signal.
    Waiting(Pending),
}

/// Whether `error` is the Win32 error `code`.
fn is(error: &windows::core::Error, code: WIN32_ERROR) -> bool {
    error.code() == code.to_hresult()
}

/// `GetOverlappedResultEx`'s error when its wait ran out: `WAIT_TIMEOUT`'s
/// value, as an error.
const TIMED_OUT: WIN32_ERROR = WIN32_ERROR(WAIT_TIMEOUT.0);

impl Pending {
    /// Its end, if it has ended: `Err` gives it back while it is in flight.
    ///
    /// # Errors
    ///
    /// `self`, still in flight.
    pub fn poll(mut self) -> Result<Finished, Self> {
        let Some(operation) = self.operation.as_ref() else {
            return Ok(Finished::Failed(io::Error::other("an ended operation")));
        };
        let mut moved = 0u32;
        // SAFETY: the operation's own `OVERLAPPED`, on the handle it was
        // started on; no wait.
        let result = unsafe {
            GetOverlappedResult(
                raw(&self.file),
                &raw const operation.overlapped,
                &raw mut moved,
                false,
            )
        };
        match result {
            Err(error) if is(&error, windows::Win32::Foundation::ERROR_IO_INCOMPLETE) => Err(self),
            result => {
                let finished = finish(self.doing, result, moved, operation.byte);
                // Ended: nothing holds its memory now.
                self.operation = None;
                Ok(finished)
            }
        }
    }

    /// What it is doing.
    #[must_use]
    pub const fn doing(&self) -> Doing {
        self.doing
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let Some(operation) = self.operation.take() else {
            return;
        };
        // SAFETY: cancels this operation alone, on the handle it was
        // started on.
        let _ = unsafe { CancelIoEx(raw(&self.file), Some(&raw const operation.overlapped)) };
        let mut moved = 0u32;
        // SAFETY: waits for the cancelled operation's end, after which the
        // kernel holds no pointer into `operation`, freed below.
        let _ = unsafe {
            GetOverlappedResult(
                raw(&self.file),
                &raw const operation.overlapped,
                &raw mut moved,
                true,
            )
        };
        drop(operation);
    }
}

/// The end of an operation, from its result.
fn finish(doing: Doing, result: windows::core::Result<()>, moved: u32, byte: u8) -> Finished {
    match (doing, result) {
        (Doing::Connecting, Ok(())) => Finished::Connected,
        (Doing::Connecting, Err(error)) if is(&error, ERROR_PIPE_CONNECTED) => Finished::Connected,
        (Doing::Reading, Ok(())) if moved == 1 => Finished::Read(byte),
        (Doing::Reading, Ok(())) => Finished::Failed(io::Error::other(format!(
            "a message of {moved} bytes, not one"
        ))),
        (Doing::Reading, Err(error)) if is(&error, ERROR_BROKEN_PIPE) => Finished::Closed,
        (_, Err(error)) => Finished::Failed(win32_error(error)),
    }
}

impl InstancePipe {
    /// Starts an operation: `start` makes the call with the boxed
    /// operation, whose address stays put while it is in flight.
    fn begin(
        &self,
        doing: Doing,
        start: impl FnOnce(HANDLE, *mut Operation) -> windows::core::Result<()>,
    ) -> Begun {
        let mut operation = Box::new(Operation {
            overlapped: OVERLAPPED {
                hEvent: raw(self.signal.handle()),
                ..OVERLAPPED::default()
            },
            byte: 0,
        });
        let result = start(raw(&self.file), &raw mut *operation);
        match result {
            Err(error) if is(&error, ERROR_IO_PENDING) => Begun::Waiting(Pending {
                operation: Some(operation),
                doing,
                file: Arc::clone(&self.file),
            }),
            result => {
                let mut moved = 0u32;
                let result = result.and_then(|()| {
                    // SAFETY: the operation just ended at once, on this
                    // handle; no wait.
                    unsafe {
                        GetOverlappedResult(
                            raw(&self.file),
                            &raw const operation.overlapped,
                            &raw mut moved,
                            false,
                        )
                    }
                });
                Begun::Done(finish(doing, result, moved, operation.byte))
            }
        }
    }

    /// Waits for a launch to connect.
    #[must_use]
    pub fn listen(&self) -> Begun {
        self.begin(Doing::Connecting, |file, operation| {
            // SAFETY: the boxed operation `begin` passes, alive here.
            let overlapped = unsafe { &raw mut (*operation).overlapped };
            // SAFETY: an overlapped connect on the pipe, whose
            // `OVERLAPPED` is in a box the result keeps while it waits.
            unsafe { ConnectNamedPipe(file, Some(overlapped)) }
        })
    }

    /// Reads a connected launch's one-byte request, or its close.
    #[must_use]
    pub fn read(&self) -> Begun {
        self.begin(Doing::Reading, |file, operation| {
            // SAFETY: reads into the boxed operation's byte, which stays put,
            // with its `OVERLAPPED`, while the read is in flight.
            let byte = unsafe { &raw mut (*operation).byte };
            // SAFETY: as above: one byte, which stays put.
            let byte = unsafe { std::slice::from_raw_parts_mut(byte, 1) };
            // SAFETY: the boxed operation `begin` passes, alive here.
            let overlapped = unsafe { &raw mut (*operation).overlapped };
            // SAFETY: as above.
            unsafe { ReadFile(file, Some(byte), None, Some(overlapped)) }
        })
    }

    /// Writes the one-byte `answer` to the connected launch, waiting up to
    /// `within` for it to be taken.
    ///
    /// # Errors
    ///
    /// The write's error, or a timeout.
    pub fn answer(&self, answer: u8, within: Duration) -> io::Result<()> {
        let mut operation = Box::new(Operation {
            overlapped: OVERLAPPED {
                hEvent: raw(self.signal.handle()),
                ..OVERLAPPED::default()
            },
            byte: answer,
        });
        write_one(&self.file, &mut operation, within)
    }

    /// Ends the connection, after which the pipe may be listened on again.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn disconnect(&self) -> io::Result<()> {
        // SAFETY: the pipe this value holds, with no operation in flight:
        // its one `Pending` is dropped before a disconnect.
        unsafe { DisconnectNamedPipe(raw(&self.file)) }.map_err(win32_error)
    }

    /// The connected launch's process id: a line of `recorder`.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn client_pid(&self, recorder: &'static Recorder) -> io::Result<u32> {
        Recorded::new(RawPipe(self), recorder).client_pid()
    }

    /// The event every operation on it sets as it ends, for the
    /// guardian's wait.
    #[must_use]
    pub fn signal(&self) -> &Signal {
        &self.signal
    }
}

/// The live calls on the guardian's end that something outside answers.
struct RawPipe<'a>(&'a InstancePipe);

impl Misses for RawPipe<'_> {
    type Miss = std::convert::Infallible;
}

impl Live for RawPipe<'_> {}

impl InstancePipeApi for RawPipe<'_> {
    fn client_pid(&mut self) -> io::Result<u32> {
        let mut pid = 0u32;
        // SAFETY: a handle `CreateNamedPipe` made; `pid` is a local.
        unsafe { GetNamedPipeClientProcessId(raw(&self.0.file), &raw mut pid) }
            .map_err(win32_error)?;
        Ok(pid)
    }
}

/// Writes `operation`'s byte to `file`, waiting up to `within`, cancelling
/// and waiting out a write not taken in time.
fn write_one(file: &OwnedHandle, operation: &mut Operation, within: Duration) -> io::Result<()> {
    let bytes = [operation.byte];
    let overlapped = &raw mut operation.overlapped;
    // SAFETY: an overlapped write of a byte in `bytes`, which outlives the
    // operation: it is waited for, or cancelled and waited out, below.
    let started = unsafe { WriteFile(raw(file), Some(&bytes), None, Some(overlapped)) };
    match started {
        Ok(()) => {}
        Err(error) if is(&error, ERROR_IO_PENDING) => {}
        Err(error) => return Err(win32_error(error)),
    }
    let mut moved = 0u32;
    let limit = u32::try_from(within.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the write's own `OVERLAPPED`, waited for up to `limit`.
    let waited =
        unsafe { GetOverlappedResultEx(raw(file), overlapped, &raw mut moved, limit, false) };
    match waited {
        Ok(()) if moved == 1 => Ok(()),
        Ok(()) => Err(io::Error::other("the answer was not written")),
        Err(error) if is(&error, TIMED_OUT) => {
            // SAFETY: cancels this write alone, then waits for its end, so
            // nothing of it is in flight after.
            let _ = unsafe { CancelIoEx(raw(file), Some(overlapped)) };
            // SAFETY: as above.
            let _ = unsafe { GetOverlappedResult(raw(file), overlapped, &raw mut moved, true) };
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the answer was not taken",
            ))
        }
        Err(error) => Err(win32_error(error)),
    }
}

/// What opening the instance pipe as a launch gave.
#[derive(Debug)]
pub enum Opened {
    /// Connected.
    Connected(Client),
    /// `ERROR_ACCESS_DENIED`: the holder is at a higher integrity level, or
    /// under another account.
    HeldHigher(io::Error),
    /// `ERROR_PIPE_BUSY`: another launch's request is being answered.
    Busy,
    /// `ERROR_FILE_NOT_FOUND`: the holder has ended.
    Gone,
    /// Any other failure.
    Failed(io::Error),
}

/// A launch's end of the instance pipe; its drop closes it.
#[derive(Debug)]
pub struct Client {
    file: OwnedHandle,
    signal: Signal,
}

/// Opens the instance pipe `name` as a launch.
#[must_use]
pub fn open(name: &str) -> Opened {
    // SAFETY: a NUL-terminated name; the handle is owned below.
    let opened = unsafe {
        CreateFileW(
            &HSTRING::from(name),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_MODE(0),
            None,
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            None,
        )
    };
    let handle = match opened {
        Ok(handle) => handle,
        Err(error) if is(&error, ERROR_ACCESS_DENIED) => {
            return Opened::HeldHigher(win32_error(error));
        }
        Err(error) if is(&error, ERROR_PIPE_BUSY) => return Opened::Busy,
        Err(error) if is(&error, ERROR_FILE_NOT_FOUND) => return Opened::Gone,
        Err(error) => return Opened::Failed(win32_error(error)),
    };
    // SAFETY: a valid handle just opened, owned by nothing else.
    let file = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    let mode = PIPE_READMODE_MESSAGE;
    // SAFETY: the pipe just opened; `mode` is a local.
    let set = unsafe { SetNamedPipeHandleState(raw(&file), Some(&raw const mode), None, None) };
    if let Err(error) = set {
        return Opened::Failed(win32_error(error));
    }
    match Signal::new() {
        Ok(signal) => Opened::Connected(Client { file, signal }),
        Err(error) => Opened::Failed(error),
    }
}

/// What waiting for the instance pipe to be free gave.
#[derive(Debug)]
pub enum InstanceWait {
    /// An instance is free.
    Free,
    /// None became free in time.
    TimedOut,
    /// The pipe is gone.
    Gone,
    /// The wait failed.
    Failed(io::Error),
}

/// Waits up to `within` for the instance pipe `name` to be free, the
/// documented client's way to wait (`WaitNamedPipeW`).
#[must_use]
pub fn wait_free(name: &str, within: Duration) -> InstanceWait {
    let limit = u32::try_from(within.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: a NUL-terminated name.
    match unsafe { WaitNamedPipeW(&HSTRING::from(name), limit) }.ok() {
        Ok(()) => InstanceWait::Free,
        Err(error) if is(&error, ERROR_SEM_TIMEOUT) => InstanceWait::TimedOut,
        Err(error) if is(&error, ERROR_FILE_NOT_FOUND) => InstanceWait::Gone,
        Err(error) => InstanceWait::Failed(win32_error(error)),
    }
}

/// What a launch's request came to.
#[derive(Debug)]
pub enum Reply {
    /// The holder's one-byte answer.
    Answered(u8),
    /// The connection closed with no answer.
    Closed,
    /// No answer within the limit.
    TimedOut,
    /// The write or the read failed.
    Failed(io::Error),
}

impl Client {
    /// The process id of the pipe's server, the holder.
    ///
    /// # Errors
    ///
    /// The read's error.
    pub fn server_pid(&self) -> io::Result<u32> {
        let mut pid = 0u32;
        // SAFETY: a client's handle of the pipe; `pid` is a local.
        unsafe { GetNamedPipeServerProcessId(raw(&self.file), &raw mut pid) }
            .map_err(win32_error)?;
        Ok(pid)
    }

    /// Writes `request` and reads the one-byte answer, waiting up to
    /// `within` for each.
    #[must_use]
    pub fn ask(&self, request: u8, within: Duration) -> Reply {
        let mut operation = Operation {
            overlapped: OVERLAPPED {
                hEvent: raw(self.signal.handle()),
                ..OVERLAPPED::default()
            },
            byte: request,
        };
        match write_one(&self.file, &mut operation, within) {
            Ok(()) => {}
            Err(error)
                // `ERROR_NO_DATA` is a write's error once the server has ended.
                if [ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_NOT_CONNECTED]
                    .into_iter()
                    .any(|code| error.raw_os_error() == i32::try_from(code.0).ok()) =>
            {
                return Reply::Closed;
            }
            Err(error) if error.kind() == io::ErrorKind::TimedOut => return Reply::TimedOut,
            Err(error) => return Reply::Failed(error),
        }
        let mut read = Operation {
            overlapped: OVERLAPPED {
                hEvent: raw(self.signal.handle()),
                ..OVERLAPPED::default()
            },
            byte: 0,
        };
        let mut buffer = [0u8; 1];
        let overlapped = &raw mut read.overlapped;
        // SAFETY: an overlapped read into `buffer`, which outlives it: it
        // is waited for, or cancelled and waited out, below.
        let started =
            unsafe { ReadFile(raw(&self.file), Some(&mut buffer), None, Some(overlapped)) };
        match started {
            Ok(()) => {}
            Err(error) if is(&error, ERROR_IO_PENDING) => {}
            Err(error) if is(&error, ERROR_BROKEN_PIPE) || is(&error, ERROR_PIPE_NOT_CONNECTED) => {
                return Reply::Closed;
            }
            Err(error) => return Reply::Failed(win32_error(error)),
        }
        let mut moved = 0u32;
        let limit = u32::try_from(within.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: the read's own `OVERLAPPED`, waited for up to `limit`.
        let waited = unsafe {
            GetOverlappedResultEx(raw(&self.file), overlapped, &raw mut moved, limit, false)
        };
        match waited {
            Ok(()) if moved == 1 => Reply::Answered(buffer[0]),
            Ok(()) => Reply::Failed(io::Error::other(format!("an answer of {moved} bytes"))),
            Err(error) if is(&error, ERROR_BROKEN_PIPE) || is(&error, ERROR_PIPE_NOT_CONNECTED) => {
                Reply::Closed
            }
            Err(error) if is(&error, TIMED_OUT) => {
                // SAFETY: cancels this read alone, then waits for its end,
                // so `buffer` is not written after.
                let _ = unsafe { CancelIoEx(raw(&self.file), Some(overlapped)) };
                // SAFETY: as above.
                let _ = unsafe {
                    GetOverlappedResult(raw(&self.file), overlapped, &raw mut moved, true)
                };
                Reply::TimedOut
            }
            Err(error) => Reply::Failed(win32_error(error)),
        }
    }
}

/// Whether `image`, that of the instance pipe's holder, and `own`, the
/// launch's, are one file, by where Windows says each path leads: a program
/// started through a junction has the junction's path as its own and the real
/// one as its image, and one started by a short path has the short one as both.
/// Where either cannot be asked, the paths are compared as they are.
#[must_use]
pub fn same_file(image: &Path, own: &Path) -> bool {
    let leads = std::fs::canonicalize;
    if let (Ok(image), Ok(own)) = (leads(image), leads(own)) {
        same_path(&image, &own)
    } else {
        same_path(image, own)
    }
}

/// Whether two paths are written alike, without regard to the case of ASCII
/// letters.
fn same_path(one: &Path, other: &Path) -> bool {
    one.as_os_str().eq_ignore_ascii_case(other.as_os_str())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use verbatim_test_temp::{TempFolder, junction};

    use super::{Begun, Created, Finished, Opened, Reply, create, instance_name, open, same_file};

    /// The pipe's name, unique to this test.
    fn name(test: &str) -> String {
        let base = instance_name().expect("the instance name");
        format!("{base}-pipe-test-{}-{test}", std::process::id())
    }

    /// The name is one per user and session, so it names both.
    #[test]
    fn the_instance_name_names_the_session_and_the_user() {
        let name = instance_name().expect("the instance name");
        let session = verbatim_win32::session::token_session_id();
        let start = format!(r"\\.\pipe\Verbatim-{session}-S-1-5-");
        assert!(name.starts_with(&start), "{name}");
    }

    /// The first create holds the name; a second is told it is held.
    #[test]
    fn a_second_create_finds_the_instance_held() {
        let name = name("held");
        let Created::Instance(_first) = create(&name) else {
            panic!("the first create holds the instance");
        };
        assert!(matches!(create(&name), Created::Held));
    }

    /// `GetNamedPipeServerProcessId` on a client's handle names the pipe's
    /// server, the call a launch's check of the holder rests on
    /// (ADR 0010, "The guardian").
    #[test]
    fn a_client_reads_its_servers_pid() {
        let name = name("server");
        let Created::Instance(_instance) = create(&name) else {
            panic!("the create holds the instance");
        };
        let Opened::Connected(client) = open(&name) else {
            panic!("the client connects");
        };
        assert_eq!(client.server_pid().expect("the pid"), std::process::id());
        // One instance: a second client finds it busy.
        assert!(matches!(open(&name), Opened::Busy));
    }

    /// A program is the same file by its real path, in other capitals and
    /// through a junction, and a copy of it in another folder is not. One that is not
    /// there is known by its path alone.
    #[test]
    fn two_paths_to_one_file_are_the_same_file() {
        let temp = TempFolder::new("same-file");
        let [real, copies, link] = ["real", "copies", "link"].map(|name| temp.join(name));
        for folder in [&real, &copies] {
            std::fs::create_dir(folder).unwrap();
            std::fs::write(folder.join("program.exe"), "a program").unwrap();
        }
        junction(&link, &real);
        let program = real.join("program.exe");
        assert!(same_file(&program, &real.join("PROGRAM.exe")));
        assert!(same_file(&program, &link.join("program.exe")));
        assert!(!same_file(&program, &copies.join("program.exe")));
        let gone = real.join("gone.exe");
        assert!(same_file(&gone, &real.join("GONE.exe")));
        assert!(!same_file(&gone, &program));
        std::fs::remove_dir(&link).unwrap();
    }

    /// The process id of the launch that is connected, by which the guardian decides
    /// whether to take it, is a line, and so is that there is none to read.
    #[test]
    fn a_launchs_pid_is_a_line() {
        let log = verbatim_recording::ids::LogId::Guardian;
        let memory = verbatim_recording::memory::Memory::start(log).expect("a log");
        let name = name("client");
        let Created::Instance(instance) = create(&name) else {
            panic!("the create holds the instance");
        };
        assert!(instance.client_pid(memory.recorder).is_err());
        let Opened::Connected(_client) = open(&name) else {
            panic!("the client connects");
        };
        let pid = instance.client_pid(memory.recorder).expect("the pid");
        assert_eq!(pid, std::process::id());

        let lines = memory.written().expect("its lines");
        let of = |kind: &str| -> Vec<&str> {
            let lines = lines.iter().filter(|(of, _)| *of == kind);
            lines.map(|(_, line)| line.as_str()).collect()
        };
        let calls = of("typed");
        assert_eq!(calls.len(), 2, "{calls:?}");
        let named = |line: &&str| line.contains("outside instance_pipe client_pid");
        assert!(calls.iter().all(named), "{calls:?}");
        let answers = of("returned");
        assert!(answers[0].contains("\"Err\""), "{answers:?}");
        let answer = format!("\"Ok\":{pid}");
        assert!(answers[1].contains(&answer), "{answers:?}");
    }

    /// An answer the launch has not read yet is read while the connection
    /// is kept, and lost at a disconnect, so the guardian keeps the
    /// connection after it answers `Replacing`.
    #[test]
    fn an_unread_answer_is_kept_by_the_connection_and_lost_at_a_disconnect() {
        let within = Duration::from_secs(1);
        let name = name("answer");
        let Created::Instance(instance) = create(&name) else {
            panic!("the create holds the instance");
        };
        let Opened::Connected(client) = open(&name) else {
            panic!("the client connects");
        };
        instance.answer(3, within).expect("the answer");
        assert!(matches!(client.ask(1, within), Reply::Answered(3)));
        drop(client);
        instance.disconnect().expect("the disconnect");

        let listening = instance.listen();
        let Opened::Connected(client) = open(&name) else {
            panic!("the client connects again");
        };
        match listening {
            Begun::Done(Finished::Connected) => {}
            Begun::Waiting(pending) => {
                assert!(matches!(pending.poll(), Ok(Finished::Connected)));
            }
            Begun::Done(other) => panic!("the listen: {other:?}"),
        }
        instance.answer(3, within).expect("the answer");
        instance.disconnect().expect("the disconnect");
        assert!(
            matches!(client.ask(1, within), Reply::Closed),
            "the answer was lost"
        );
    }

    /// A holder that ended before it was asked has closed the connection.
    #[test]
    fn a_pipe_whose_server_has_gone_is_closed() {
        let name = name("ended");
        let Created::Instance(instance) = create(&name) else {
            panic!("the create holds the instance");
        };
        let Opened::Connected(client) = open(&name) else {
            panic!("the client connects");
        };
        drop(instance);
        let reply = client.ask(1, Duration::from_secs(1));
        assert!(matches!(reply, Reply::Closed), "{reply:?}");
    }

    /// A name no one holds is gone.
    #[test]
    fn an_unheld_name_is_gone() {
        assert!(matches!(open(&name("none")), Opened::Gone));
    }
}
