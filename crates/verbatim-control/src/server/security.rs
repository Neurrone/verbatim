//! Who may open the pipe: the user that runs Verbatim.

use std::io;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{PCWSTR, PWSTR};

/// Owns a security descriptor allocated by
/// `ConvertStringSecurityDescriptorToSecurityDescriptorW`, freed with
/// `LocalFree` on drop.
pub(crate) struct SecurityDescriptor(pub(super) PSECURITY_DESCRIPTOR);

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

/// Builds a security descriptor granting full access only to the current
/// interactive user, via SDDL (`ConvertStringSecurityDescriptorToSecurityDescriptorW`
/// with `D:P(A;;GA;;;<sid>)`): a protected DACL containing one ACE that
/// grants `GENERIC_ALL` to the owning user's SID and nobody else. This is
/// documented as equivalent to, and simpler than, building the ACL by hand
/// with `InitializeSecurityDescriptor`/`SetSecurityDescriptorDacl`.
pub(crate) fn build_owner_only_security_descriptor() -> io::Result<SecurityDescriptor> {
    let sid = current_user_sid_string()?;
    let sddl = format!("D:P(A;;GA;;;{sid})");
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
