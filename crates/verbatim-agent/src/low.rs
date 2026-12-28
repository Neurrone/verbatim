//! A test's own executable, started again at Low integrity to run one of
//! its tests as a helper: a process below the test's own level, as Verbatim
//! is below an elevated program, with no consent prompt.

use std::ffi::OsString;
use std::io::{PipeReader, PipeWriter};
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::time::Duration;

use windows::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, HLOCAL, LocalFree, SetHandleInformation, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::Security::{
    DuplicateTokenEx, GetLengthSid, PSID, SID_AND_ATTRIBUTES, SecurityImpersonation,
    SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel, TokenPrimary,
};
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess,
    OpenProcessToken, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW, TerminateProcess,
    WaitForSingleObject,
};
use windows::core::{HSTRING, PWSTR};

/// Low integrity's level, `SECURITY_MANDATORY_LOW_RID`.
pub const LOW: u32 = 0x1000;

/// A helper started at Low integrity, ended when dropped.
#[derive(Debug)]
pub struct LowTest {
    process: OwnedHandle,
}

impl LowTest {
    /// Starts this executable again at Low integrity, to run its test `test`,
    /// ignored or not, with the environment variable given, by which the test
    /// knows that it is the helper. With `talk`, the helper reads the first
    /// as its standard input and writes the second as its output and errors.
    ///
    /// # Panics
    ///
    /// When it cannot be started.
    #[must_use]
    pub fn start(
        test: &str,
        (variable, value): (&str, &str),
        talk: Option<(PipeReader, PipeWriter)>,
    ) -> Self {
        let token = low_token();
        let exe = std::env::current_exe().expect("this test's executable");
        let line = format!(
            "\"{}\" {test} --exact --include-ignored --test-threads=1",
            exe.display()
        );
        let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let block = environment(variable, value);
        let mut startup = STARTUPINFOW {
            cb: u32::try_from(size_of::<STARTUPINFOW>()).expect("its size"),
            ..Default::default()
        };
        if let Some((reads, writes)) = &talk {
            let [reads, writes] = [reads.as_raw_handle(), writes.as_raw_handle()].map(HANDLE);
            for handle in [reads, writes] {
                // SAFETY: a pipe's open end, which `talk` owns past the start.
                unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
                    .expect("the helper inherits its pipes");
            }
            startup.dwFlags = STARTF_USESTDHANDLES;
            startup.hStdInput = reads;
            startup.hStdOutput = writes;
            startup.hStdError = writes;
        }
        let mut process = PROCESS_INFORMATION::default();
        // SAFETY: the Low primary token made above; a NUL-terminated, writable
        // command line; a Unicode environment block ended by two NULs, which
        // outlives the call; and local in and out structures.
        unsafe {
            CreateProcessAsUserW(
                Some(HANDLE(token.as_raw_handle())),
                &HSTRING::from(exe.as_os_str()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                talk.is_some(),
                CREATE_UNICODE_ENVIRONMENT,
                Some(block.as_ptr().cast()),
                None,
                &raw const startup,
                &raw mut process,
            )
        }
        .expect("the helper starts at Low integrity");
        // The helper's ends are its own alone, so that each side sees the other end.
        drop(talk);
        // SAFETY: the handles the start returned, each owned by this alone.
        let [_thread, process] = [process.hThread, process.hProcess]
            .map(|handle| unsafe { OwnedHandle::from_raw_handle(handle.0) });
        Self { process }
    }

    /// Waits for the helper to end and gives its exit code, or none when it
    /// has not ended `within` that, and is ended.
    ///
    /// # Panics
    ///
    /// When its exit code cannot be read.
    #[must_use]
    pub fn ended_within(self, within: Duration) -> Option<u32> {
        let within = u32::try_from(within.as_millis()).expect("the bound in milliseconds");
        // SAFETY: the helper's process handle, open while `self` is.
        let waited = unsafe { WaitForSingleObject(self.handle(), within) };
        if waited != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0;
        // SAFETY: the same handle and a local out value.
        unsafe { GetExitCodeProcess(self.handle(), &raw mut code) }.expect("the helper's exit");
        Some(code)
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.process.as_raw_handle())
    }
}

impl Drop for LowTest {
    fn drop(&mut self) {
        // SAFETY: the helper's own process handle; refused once it has ended.
        let _ = unsafe { TerminateProcess(self.handle(), 1) };
    }
}

/// This process's environment as a block, with `variable` set to `value`.
fn environment(variable: &str, value: &str) -> Vec<u16> {
    let kept = std::env::vars_os().filter(|(name, _)| name != variable);
    let set: (OsString, OsString) = (variable.into(), value.into());
    kept.chain([set])
        .flat_map(|(name, value)| {
            let name: Vec<u16> = name.encode_wide().collect();
            let value: Vec<u16> = value.encode_wide().collect();
            [name, vec![u16::from(b'=')], value, vec![0]].concat()
        })
        .chain([0])
        .collect()
}

/// A primary token of this process's, lowered to Low integrity.
fn low_token() -> OwnedHandle {
    let mut own = HANDLE::default();
    let rights = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ASSIGN_PRIMARY;
    // SAFETY: the current process's pseudo-handle, which needs no closing.
    let current = unsafe { GetCurrentProcess() };
    // SAFETY: that handle and a local out handle.
    unsafe { OpenProcessToken(current, rights, &raw mut own) }.expect("this process's token");
    // SAFETY: the token just opened, owned by this alone.
    let own = unsafe { OwnedHandle::from_raw_handle(own.0) };
    let mut low = HANDLE::default();
    // SAFETY: the token opened above, with the right to duplicate; a local
    // out handle.
    unsafe {
        DuplicateTokenEx(
            HANDLE(own.as_raw_handle()),
            rights,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &raw mut low,
        )
    }
    .expect("a copy of the token");
    // SAFETY: the copy just made, owned by this alone.
    let low = unsafe { OwnedHandle::from_raw_handle(low.0) };
    let mut sid = PSID::default();
    // SAFETY: a NUL-terminated SID string and a local out pointer, freed below.
    unsafe { ConvertStringSidToSidW(&HSTRING::from("S-1-16-4096"), &raw mut sid) }
        .expect("Low's SID");
    let label = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: sid,
            // SE_GROUP_INTEGRITY.
            Attributes: 0x20,
        },
    };
    // SAFETY: the valid SID converted above.
    let sid_length = unsafe { GetLengthSid(sid) };
    let length = u32::try_from(size_of::<TOKEN_MANDATORY_LABEL>()).expect("its size") + sid_length;
    // SAFETY: the copy, opened with the right to adjust its default; the
    // label and its SID outlive the call.
    unsafe {
        SetTokenInformation(
            HANDLE(low.as_raw_handle()),
            TokenIntegrityLevel,
            (&raw const label).cast(),
            length,
        )
    }
    .expect("the copy lowered to Low");
    // SAFETY: the SID the conversion allocated, freed once.
    let _ = unsafe { LocalFree(Some(HLOCAL(sid.0))) };
    low
}
