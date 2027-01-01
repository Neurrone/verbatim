//! What the tests of a denied access share: a process that denies it, and the
//! right that they must give up first.

/// Turns off this process's right to open any process, which it and the
/// processes it starts may have from an elevated shell or on GitHub's runners,
/// and which no access list stops.
///
/// # Panics
///
/// When Windows refuses to change this process's token, which fails the test.
pub fn give_up_debugging() {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_DEBUG_NAME,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut off = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES::default()],
    };
    let mut token = HANDLE::default();
    // SAFETY: a local for the privilege's id.
    unsafe { LookupPrivilegeValueW(None, SE_DEBUG_NAME, &raw mut off.Privileges[0].Luid) }
        .expect("the privilege is known");
    // SAFETY: this process's pseudo handle.
    let this = unsafe { GetCurrentProcess() };
    // SAFETY: a local for the token, closed below.
    unsafe { OpenProcessToken(this, TOKEN_ADJUST_PRIVILEGES, &raw mut token) }
        .expect("its token opens");
    // SAFETY: the token opened to adjust, and one privilege with no
    // attributes, which turns it off; a token without it is left alone.
    unsafe { AdjustTokenPrivileges(token, false, Some(&raw const off), 0, None, None) }
        .expect("it is turned off");
    // SAFETY: the token opened above, closed once.
    unsafe { CloseHandle(token) }.expect("it closes");
}

/// Has `child` deny every access asked for from now on, by an empty access
/// list; the handle `child` holds still waits on it and ends it. A test calls
/// [`give_up_debugging`] too, as that right passes over the list.
///
/// # Panics
///
/// When Windows refuses to replace the list, which fails the test.
pub fn deny_all_access(child: &std::process::Child) {
    use std::os::windows::io::AsRawHandle as _;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::{
        ACL, ACL_REVISION, DACL_SECURITY_INFORMATION, InitializeAcl, InitializeSecurityDescriptor,
        PSECURITY_DESCRIPTOR, SECURITY_DESCRIPTOR, SetKernelObjectSecurity,
        SetSecurityDescriptorDacl,
    };

    /// `winnt.h`'s, the only one there is.
    const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

    let mut list = ACL::default();
    let size = u32::try_from(size_of::<ACL>()).expect("a list's size");
    let mut descriptor = SECURITY_DESCRIPTOR::default();
    let described = PSECURITY_DESCRIPTOR((&raw mut descriptor).cast());
    let process = HANDLE(child.as_raw_handle());
    // SAFETY: a local list, as long as it is said to be.
    unsafe { InitializeAcl(&raw mut list, size, ACL_REVISION) }.expect("an empty list");
    // SAFETY: a local descriptor.
    unsafe { InitializeSecurityDescriptor(described, SECURITY_DESCRIPTOR_REVISION) }
        .expect("a descriptor");
    // SAFETY: the two made above, the list outliving the descriptor's use.
    unsafe { SetSecurityDescriptorDacl(described, true, Some(&raw const list), false) }
        .expect("the list is the descriptor's");
    // SAFETY: the child's own handle, and the descriptor made above.
    unsafe { SetKernelObjectSecurity(process, DACL_SECURITY_INFORMATION, described) }
        .expect("the child's list is replaced");
}
