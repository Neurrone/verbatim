//! What a test of a denied access must give up first.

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
