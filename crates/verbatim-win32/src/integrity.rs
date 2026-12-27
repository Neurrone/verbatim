//! The integrity level of a process: Core's shell reads a program's as it
//! opens the program's outpost, and Core's own once at its start, so that
//! Core can decide whether the keyboard hook may hold keys back for the
//! window in front (`books/dev/src/explanation/design/key-holding.md`,
//! "Elevated windows").
//!
//! Windows drops input Verbatim sends to a window of higher integrity, an
//! elevated application's, without an error, since Verbatim runs without
//! the uiAccess privilege; a caret key held back there and sent again
//! would be lost. This guard is temporary, removed when Verbatim gains
//! uiAccess.
//!
//! Verbatim's processes take a mandatory label at their own level with no
//! read, write or execute up ([`ProcessLabel`]), so a process below them, a
//! Low-integrity one, can neither terminate, wait on nor query them
//! (`docs/design/security-model.md`, "Another signed-in user, or a
//! lower-trust process").
//!
//! Every read is a local call into the kernel (opening the process and its
//! token, and reading the token's label), which never waits on another
//! process, so the listener's callback may make it.

use std::sync::OnceLock;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_KERNEL_OBJECT,
    SetSecurityInfo,
};
use windows::Win32::Security::{
    ACL, GetSecurityDescriptorSacl, GetSidSubAuthority, GetSidSubAuthorityCount,
    GetTokenInformation, LABEL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::core::PCWSTR;

/// The integrity level of the process `pid` (its mandatory label's
/// relative identifier, such as `0x2000` for medium and `0x3000` for
/// high), or `None` when it cannot be read.
#[must_use]
pub fn process_integrity(pid: u32) -> Option<u32> {
    if pid == 0 {
        return None;
    }
    // SAFETY: opens a handle this function closes below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let level = process_level(process);
    // SAFETY: `process` was opened above and is closed once.
    unsafe {
        let _ = CloseHandle(process);
    }
    level
}

/// This process's own integrity level, read once, or `None` when it cannot
/// be read.
#[must_use]
pub fn own_integrity() -> Option<u32> {
    static OWN: OnceLock<Option<u32>> = OnceLock::new();
    // SAFETY: the pseudo-handle needs no closing.
    *OWN.get_or_init(|| process_level(unsafe { GetCurrentProcess() }))
}

/// The integrity level of `process`'s token, a handle with
/// `PROCESS_QUERY_LIMITED_INFORMATION` access.
pub(crate) fn process_level(process: HANDLE) -> Option<u32> {
    let mut token = HANDLE::default();
    // SAFETY: `token` is a local the call fills; it is closed below.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) }.ok()?;
    let level = token_level(token);
    // SAFETY: opened above, closed once.
    unsafe {
        let _ = CloseHandle(token);
    }
    level
}

/// The integrity level in `token`'s mandatory label.
fn token_level(token: HANDLE) -> Option<u32> {
    let mut size = 0u32;
    // SAFETY: a size query with no buffer; it fails, filling `size`.
    let _ = unsafe { GetTokenInformation(token, TokenIntegrityLevel, None, 0, &raw mut size) };
    if size == 0 {
        return None;
    }
    // A buffer of u64s, so the label's pointer within it is aligned.
    let mut buffer = vec![0u64; usize::try_from(size).ok()?.div_ceil(8)];
    // SAFETY: the buffer holds at least `size` bytes.
    unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast()),
            size,
            &raw mut size,
        )
    }
    .ok()?;
    // SAFETY: the call wrote a TOKEN_MANDATORY_LABEL at the buffer's start,
    // whose SID points into the same buffer, alive until this returns.
    let sid = unsafe { &*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>() }
        .Label
        .Sid;
    // SAFETY: `sid` is the valid SID above.
    let count = unsafe { GetSidSubAuthorityCount(sid) };
    // SAFETY: the count lives in the SID, in the buffer.
    let last = u32::from(unsafe { *count }.checked_sub(1)?);
    // SAFETY: `last` is below the SID's sub-authority count.
    let level = unsafe { GetSidSubAuthority(sid, last) };
    // SAFETY: the sub-authority lives in the SID, in the buffer.
    Some(unsafe { *level })
}

/// A security descriptor holding only a mandatory label at this process's
/// own level with no read up, no write up and no execute up
/// (`S:(ML;;NWNRNX;;;S-1-16-<level>)`): given to a child as it is created,
/// or set on this process, a process below that level can open it for no
/// right, not even to terminate it, wait on it (`SYNCHRONIZE`) or query it
/// (`PROCESS_QUERY_LIMITED_INFORMATION`), which a process's default label,
/// with no read and no write up, lets through. A child is created with the
/// token of its creator, so at the same level. Its DACL is the creator's
/// default, as with no descriptor.
#[derive(Debug)]
pub struct ProcessLabel(PSECURITY_DESCRIPTOR);

impl ProcessLabel {
    /// The label at this process's own level.
    ///
    /// # Errors
    ///
    /// When this process's level cannot be read or the descriptor made.
    pub fn own() -> std::io::Result<Self> {
        let level = own_integrity().ok_or_else(|| {
            std::io::Error::other("this process's integrity level cannot be read")
        })?;
        let sddl = format!("S:(ML;;NWNRNX;;;S-1-16-{level})");
        let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `wide` is a NUL-terminated wide string alive for the
        // call; `descriptor` a local out-pointer, freed by the drop.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide.as_ptr()),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
        }
        .map_err(std::io::Error::other)?;
        Ok(Self(descriptor))
    }

    /// The attributes that give a process created with them this label,
    /// not inheritable: valid while `self` lives.
    #[must_use]
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }

    /// Sets the label on this process, replacing its default one.
    ///
    /// # Errors
    ///
    /// When Windows refuses it.
    pub fn set_on_this_process(&self) -> std::io::Result<()> {
        let mut present = false.into();
        let mut defaulted = false.into();
        let mut sacl: *mut ACL = std::ptr::null_mut();
        // SAFETY: the descriptor this value owns; local out values, the
        // ACL's pointing into the descriptor, which outlives its use.
        unsafe {
            GetSecurityDescriptorSacl(self.0, &raw mut present, &raw mut sacl, &raw mut defaulted)
        }
        .map_err(std::io::Error::other)?;
        // SAFETY: the pseudo-handle needs no closing.
        let process = unsafe { GetCurrentProcess() };
        // SAFETY: the current process's pseudo-handle, which has every
        // right; the label's ACL, alive for the call.
        unsafe {
            SetSecurityInfo(
                process,
                SE_KERNEL_OBJECT,
                LABEL_SECURITY_INFORMATION,
                None,
                None,
                None,
                Some(sacl),
            )
        }
        .ok()
        .map_err(std::io::Error::other)
    }
}

impl Drop for ProcessLabel {
    fn drop(&mut self) {
        // SAFETY: allocated by the conversion, whose documented release is
        // `LocalFree`; freed once.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.0)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test process's own level reads, through its id as through its
    /// pseudo-handle, and a process that does not exist has none.
    #[test]
    fn the_system_reads_a_process_level() {
        let own = own_integrity();
        assert!(own.is_some());
        assert_eq!(process_integrity(std::process::id()), own);
        assert_eq!(process_integrity(0), None);
    }
}
