//! The pipe's instances, and who may open them: the user that runs
//! Verbatim, on this machine, from a process at the user's ordinary
//! (Medium) integrity level or above.

use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};

use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::passed::ControlPipeApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{PCWSTR, PWSTR};

/// Owns a security descriptor allocated by
/// `ConvertStringSecurityDescriptorToSecurityDescriptorW`, freed with
/// `LocalFree` on drop.
pub(super) struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the underlying block is heap memory with no thread affinity; it
// is only ever read by `CreateNamedPipeW`.
unsafe impl Send for SecurityDescriptor {}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was allocated by
            // `ConvertStringSecurityDescriptorToSecurityDescriptorW`, which
            // documents `LocalFree` as the correct release call.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }
}

/// Renders the current process token's user SID as a string, for building
/// the owner-only SDDL security descriptor below.
fn current_user_sid_string() -> io::Result<String> {
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle valid for the
    // lifetime of the process; no cleanup is required for it.
    let process = unsafe { GetCurrentProcess() };
    let mut token = HANDLE::default();
    // SAFETY: `token` is a valid out-pointer for the duration of the call.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) }.map_err(io::Error::other)?;

    let result = (|| {
        let mut needed = 0u32;
        // SAFETY: a null buffer with `needed` as the size out-pointer is
        // the documented way to ask `GetTokenInformation` for the required
        // buffer size; it is expected to report `ERROR_INSUFFICIENT_BUFFER`.
        let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &raw mut needed) };
        // `Vec<u64>`, not `Vec<u8>`, so the buffer is 8-byte aligned: it is
        // read back below as a `TOKEN_USER`, which contains a pointer-sized
        // field and would otherwise be under-aligned.
        let mut buffer = vec![0u64; usize::try_from(needed.div_ceil(8)).map_err(io::Error::other)?];
        // SAFETY: `buffer` is sized to `needed` (rounded up) as reported
        // above, and valid for writes of that length.
        unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                needed,
                &raw mut needed,
            )
        }
        .map_err(io::Error::other)?;

        // SAFETY: `buffer` was filled by `GetTokenInformation` above with a
        // `TOKEN_USER` (guaranteed by the `TokenUser` information class),
        // is large enough because we sized it from that same call, and is
        // suitably aligned because it is backed by a `Vec<u64>`.
        let token_user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
        let mut sid_string = PWSTR::null();
        // SAFETY: `token_user.User.Sid` is a valid SID for as long as
        // `buffer` is alive, which outlives this call.
        unsafe { ConvertSidToStringSidW(token_user.User.Sid, &raw mut sid_string) }
            .map_err(io::Error::other)?;
        // SAFETY: `sid_string` was just allocated by the call above and is
        // a valid, null-terminated wide string.
        let rendered = unsafe { sid_string.to_string() }.map_err(io::Error::other);
        // SAFETY: `sid_string` was allocated by `ConvertSidToStringSidW`,
        // which documents `LocalFree` as the correct release call.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(sid_string.0.cast())));
        }
        rendered
    })();

    // SAFETY: `token` was opened by `OpenProcessToken` above and is not
    // used again after this point.
    unsafe {
        let _ = CloseHandle(token);
    }
    result
}

/// Builds the pipe's security descriptor, via SDDL
/// (`ConvertStringSecurityDescriptorToSecurityDescriptorW` with
/// `D:P(A;;GA;;;<sid>)S:(ML;;NWNR;;;ME)`): a protected DACL whose one ACE
/// grants `GENERIC_ALL` to the owning user's SID and nobody else, and a
/// mandatory label at the user's ordinary level, Medium, with no write up
/// and no read up, so a process below it, a Low-integrity or an app
/// container one, can open the pipe neither to write nor to read, while an
/// ordinary client of the user's reaches a Core that runs higher, elevated
/// or with `UIAccess` (`docs/design/security-model.md`, C9 and C1).
///
/// # Errors
///
/// Returns the error if the user's SID cannot be read, or the descriptor
/// cannot be made.
pub(super) fn build_owner_only_security_descriptor() -> io::Result<SecurityDescriptor> {
    let sid = current_user_sid_string()?;
    let sddl = format!("D:P(A;;GA;;;{sid})S:(ML;;NWNR;;;ME)");
    let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `wide` is a valid, null-terminated wide string for the
    // duration of this call; `descriptor` is a valid out-pointer.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(wide.as_ptr()),
            SDDL_REVISION_1,
            &raw mut descriptor,
            None,
        )
    }
    .map_err(io::Error::other)?;
    Ok(SecurityDescriptor(descriptor))
}

/// The first instance of the pipe `name` ([`pipe_handle`]), its making written by
/// `recorder`.
///
/// # Errors
///
/// Another process holds the name, or the pipe could not be made.
pub(super) fn first_instance(
    name: &str,
    security: &SecurityDescriptor,
    recorder: &'static Recorder,
) -> io::Result<OwnedHandle> {
    let first = Recorded::new(Raw(security), recorder).create(name.to_owned())?;
    Ok(first.0)
}

/// The live call, which makes the pipe with a security descriptor.
struct Raw<'a>(&'a SecurityDescriptor);

impl Misses for Raw<'_> {
    type Miss = std::convert::Infallible;
}

impl Live for Raw<'_> {}

/// The pipe's first instance, which its name alone tells from another.
struct First(OwnedHandle);

impl Told for First {
    fn told(&self) -> serde_json::Value {
        ().told()
    }
}

impl ControlPipeApi for Raw<'_> {
    type Pipe = First;

    fn create(&mut self, name: String) -> io::Result<First> {
        pipe_handle(&name, self.0, true).map(First)
    }
}

/// One overlapped, duplex, byte-mode instance of the pipe `pipe_name`,
/// open to its owner alone and to no remote client; the first instance
/// when `first`, which fails when another process holds the name.
pub(super) fn pipe_handle(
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
    // Overlapped, since a synchronous handle serializes its reads and writes
    // at the driver level, even across duplicated handles: a read waiting
    // for a client's next request would hold up every write to it.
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
