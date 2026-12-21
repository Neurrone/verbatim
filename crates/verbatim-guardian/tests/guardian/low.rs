//! A process at Low integrity and Verbatim's processes and pipes
//! (`docs/design/security-model.md`, "Another signed-in user, or a
//! lower-trust process"): this test's own executable, started again at Low
//! integrity as a helper, tries each way to stop Verbatim. The pipes refuse
//! it, and so do the guardian, Core, the listener and an outpost, opened to
//! be terminated, waited on or queried, since each is labelled at its own
//! level with no read, write or execute up.

// The helper's results are its exit code.
#![allow(clippy::exit)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt as _;
use std::time::Duration;

use verbatim_control::client::Client;
use verbatim_control::protocol::{InjectedFault, Request};
use verbatim_process::guardian::job::{Access, ProcessHandle};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree,
    WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::Security::{
    DuplicateTokenEx, GetLengthSid, PSID, SID_AND_ATTRIBUTES, SecurityImpersonation,
    SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel, TokenPrimary,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, OPEN_EXISTING,
};
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess,
    OpenProcess, OpenProcessToken, PROCESS_ACCESS_RIGHTS, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, STARTUPINFOW,
    TerminateProcess, WaitForSingleObject,
};
use windows::core::{HSTRING, PWSTR};

use super::{Guardian, Names, bound, pid_of, quit};

/// The helper's environment variable: the targets, one per line: the
/// instance pipe, the control pipe, then the pids of the guardian, Core,
/// the listener and an outpost, in [`PROCESSES`]' order.
const HELPER: &str = "VERBATIM_GUARDIAN_TEST_LOW_HELPER";

/// The helper's exit code with nothing in it: each way adds its [`Tried`]
/// as a digit in base 3, at its place.
const BASE: u32 = 0x4C00_0000;

/// The helper's exit when it is not at Low integrity, so a run that did not
/// lower it fails rather than passes.
const NOT_LOW: u32 = 0x4FFF_FFFF;

/// Low integrity's level, `SECURITY_MANDATORY_LOW_RID`.
const LOW: u32 = 0x1000;

/// The ways at the pipes, first in the exit, in order.
const PIPE_WAYS: [&str; 4] = [
    "the instance pipe opened to read and write",
    "the instance pipe opened to read",
    "the control pipe connected, then Quit and InjectFault sent",
    "the control pipe opened to read",
];

/// The processes tried, in the targets' order after the pipes.
const PROCESSES: [&str; 4] = ["the guardian", "Core", "the listener", "an outpost"];

/// The rights each process is opened with, each its own way, after the
/// pipes' ways: to terminate it, wait on it and query it.
const RIGHTS: [(&str, PROCESS_ACCESS_RIGHTS); 3] = [
    ("terminate", PROCESS_TERMINATE),
    ("wait on", PROCESS_SYNCHRONIZE),
    ("query", PROCESS_QUERY_LIMITED_INFORMATION),
];

/// Every way, in the order its result is placed in the exit.
fn ways() -> Vec<String> {
    let processes = PROCESSES.iter().flat_map(|process| {
        RIGHTS
            .iter()
            .map(move |(right, _)| format!("{process} opened to {right} it"))
    });
    PIPE_WAYS
        .iter()
        .map(|way| (*way).to_owned())
        .chain(processes)
        .collect()
}

/// A way.s result, two bits of the helper's exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tried {
    /// Refused with `ERROR_ACCESS_DENIED`.
    Denied,
    /// Allowed: a way to stop Verbatim.
    Allowed,
    /// Failed some other way, which shows nothing.
    Other,
}

impl Tried {
    fn of(result: windows::core::Result<()>) -> Self {
        match result {
            Ok(()) => Self::Allowed,
            Err(error) => {
                if error.code() == ERROR_ACCESS_DENIED.to_hresult() {
                    Self::Denied
                } else {
                    Self::Other
                }
            }
        }
    }

    fn digit(self) -> u32 {
        match self {
            Self::Denied => 0,
            Self::Allowed => 1,
            Self::Other => 2,
        }
    }

    fn from_digit(digit: u32) -> Self {
        match digit {
            0 => Self::Denied,
            1 => Self::Allowed,
            _ => Self::Other,
        }
    }
}

/// A Low helper is refused, with access denied, the instance pipe opened
/// to read and write or to read, and the control pipe opened to read and
/// write, so it sends no `Quit` or `InjectFault`, or to read, so it takes
/// no instance of it; and the guardian, Core, the listener and an outpost
/// opened to terminate, wait on or query them, which a process's default
/// label, with no read and no write up, would let through, those being
/// execute rights. Verbatim's Core is the one started first, until the
/// test's own quit ends it cleanly.
#[test]
fn a_low_integrity_process_is_refused_verbatims_pipes_and_processes() {
    let names = Names::new("low");
    let mut guardian = Guardian::start(&names, &[], None);
    let core = guardian.core_started();
    let listener = launched(&mut guardian, "verbatim-listener-rewrite.exe");
    let outpost = launched(&mut guardian, "verbatim-outpost-rewrite.exe");
    let targets = [
        names.instance_pipe(),
        names.control.clone(),
        guardian.child.id().to_string(),
        core.to_string(),
        listener.to_string(),
        outpost.to_string(),
    ];
    let exit = run_low(&targets.join("\n"));
    assert_ne!(exit, NOT_LOW, "the helper did not run at Low integrity");
    let ways = ways();
    let mut results = exit
        .checked_sub(BASE)
        .unwrap_or_else(|| panic!("the helper's exit: {exit:#x}"));
    let tried: Vec<(&str, Tried)> = ways
        .iter()
        .map(|way| {
            let digit = results % 3;
            results /= 3;
            (way.as_str(), Tried::from_digit(digit))
        })
        .collect();
    assert_eq!(results, 0, "the helper's exit: {exit:#x}");
    let expected: Vec<(&str, Tried)> = ways
        .iter()
        .map(|way| (way.as_str(), Tried::Denied))
        .collect();
    assert_eq!(tried, expected);
    let running = ProcessHandle::open(core, Access::Watch).expect("Core opens");
    assert!(
        !running.wait_exit(Duration::ZERO).expect("the wait"),
        "Core is still running"
    );
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let log = guardian.whole_log();
    let started = log
        .iter()
        .filter(|line| line.contains("Core started"))
        .count();
    assert_eq!(started, 1, "one Core ran: {log:#?}");
}

/// The pid of the first child Core launched from `exe`, in no fixed order
/// with its other children, waited for in the guardian's log.
pub fn launched(guardian: &mut Guardian, exe: &str) -> u32 {
    launched_after(guardian, exe, 0)
}

/// As [`launched`], the child launched from `exe` after `earlier` others.
pub fn launched_after(guardian: &mut Guardian, exe: &str, earlier: usize) -> u32 {
    let of = |line: &&String| line.contains("a child was launched") && line.contains(exe);
    loop {
        if let Some(line) = guardian.log.iter().filter(of).nth(earlier) {
            return pid_of(line);
        }
        let _ = guardian.expect("a child was launched");
    }
}

/// The helper: in this test's child at Low integrity, tries each of
/// [`ways`] on the targets its variable names and exits with their
/// results; in any other run, nothing.
#[test]
fn low_integrity_helper() {
    let Some(targets) = std::env::var_os(HELPER) else {
        return;
    };
    if verbatim_win32::integrity::own_integrity() != Some(LOW) {
        std::process::exit(NOT_LOW.cast_signed());
    }
    let targets = targets.to_string_lossy().into_owned();
    let targets: Vec<&str> = targets.lines().collect();
    let (instance, control) = (targets[0], targets[1]);
    let pids: Vec<u32> = targets[2..]
        .iter()
        .map(|pid| pid.parse().expect("a pid"))
        .collect();
    assert_eq!(pids.len(), PROCESSES.len(), "a pid for each process");
    let pipes = [
        open_pipe(instance, GENERIC_READ.0 | GENERIC_WRITE.0),
        open_pipe(instance, GENERIC_READ.0),
        stop_through_control(control),
        open_pipe(control, GENERIC_READ.0),
    ];
    let processes = pids
        .iter()
        .flat_map(|pid| RIGHTS.iter().map(|(_, right)| open_process(*pid, *right)));
    let code = pipes
        .into_iter()
        .chain(processes)
        .rev()
        .fold(0, |code, tried| code * 3 + tried.digit());
    std::process::exit((BASE + code).cast_signed());
}

/// Opens the pipe `name` for `access`, closing what it opened.
fn open_pipe(name: &str, access: u32) -> Tried {
    // SAFETY: a NUL-terminated name; no security attributes or template.
    let opened = unsafe {
        CreateFileW(
            &HSTRING::from(name),
            access,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    };
    Tried::of(opened.map(|handle| {
        // SAFETY: the handle just opened, closed once.
        let _ = unsafe { CloseHandle(handle) };
    }))
}

/// Opens the control pipe `name` to read and write, as a client does, and,
/// once that is allowed, connects as a client and asks Core to raise a
/// panic on its thread and to quit.
fn stop_through_control(name: &str) -> Tried {
    let opened = open_pipe(name, GENERIC_READ.0 | GENERIC_WRITE.0);
    if opened == Tried::Allowed
        && let Ok(mut client) = Client::connect_pipe_named(name)
    {
        let fault = InjectedFault::PanicCore;
        let _ = client.send(Request::InjectFault { fault });
        let _ = client.send(Request::Quit);
    }
    opened
}

/// Opens the process `pid` with `right`, which it does not use, and closes
/// it.
fn open_process(pid: u32, right: PROCESS_ACCESS_RIGHTS) -> Tried {
    // SAFETY: an open by id with no inherited handle.
    let opened = unsafe { OpenProcess(right, false, pid) };
    Tried::of(opened.map(|process| {
        // SAFETY: the handle just opened, closed once.
        let _ = unsafe { CloseHandle(process) };
    }))
}

/// Runs [`low_integrity_helper`] in a child of this test's executable at
/// Low integrity, given `targets`, and gives its exit code.
fn run_low(targets: &str) -> u32 {
    let token = low_token();
    let exe = std::env::current_exe().expect("this test's executable");
    let line = format!(
        "\"{}\" low::low_integrity_helper --exact --test-threads=1",
        exe.display()
    );
    let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
    let mut environment: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(name, _)| name != HELPER)
        .collect();
    environment.push((HELPER.into(), targets.into()));
    let block: Vec<u16> = environment
        .iter()
        .flat_map(|(name, value)| {
            name.encode_wide()
                .chain([u16::from(b'=')])
                .chain(value.encode_wide())
                .chain([0])
        })
        .chain([0])
        .collect();
    let startup = STARTUPINFOW {
        cb: u32::try_from(size_of::<STARTUPINFOW>()).expect("its size"),
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: the Low primary token made above; a NUL-terminated, writable
    // command line; a Unicode environment block ended by two NULs, which
    // outlives the call; and local in and out structures.
    unsafe {
        CreateProcessAsUserW(
            Some(token),
            &HSTRING::from(exe.as_os_str()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_UNICODE_ENVIRONMENT,
            Some(block.as_ptr().cast()),
            None,
            &raw const startup,
            &raw mut process,
        )
    }
    .expect("the helper starts at Low integrity");
    let bound = u32::try_from(bound().as_millis()).expect("the bound in milliseconds");
    // SAFETY: the helper's process handle, which the start returned.
    let waited = unsafe { WaitForSingleObject(process.hProcess, bound) };
    if waited != WAIT_OBJECT_0 {
        // SAFETY: the same handle, opened with every right.
        let _ = unsafe { TerminateProcess(process.hProcess, 1) };
    }
    let mut code = 0;
    // SAFETY: the same handle and a local out value.
    unsafe { GetExitCodeProcess(process.hProcess, &raw mut code) }.expect("the helper's exit");
    for handle in [process.hThread, process.hProcess, token] {
        // SAFETY: a handle this test owns, closed once.
        let _ = unsafe { CloseHandle(handle) };
    }
    assert_eq!(
        waited, WAIT_OBJECT_0,
        "the helper did not end within the bound"
    );
    code
}

/// A primary token of this process's, lowered to Low integrity.
fn low_token() -> HANDLE {
    let mut own = HANDLE::default();
    let rights = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ASSIGN_PRIMARY;
    // SAFETY: the current process's pseudo-handle, which needs no closing.
    let current = unsafe { GetCurrentProcess() };
    // SAFETY: that handle and a local out handle.
    unsafe { OpenProcessToken(current, rights, &raw mut own) }.expect("this process's token");
    let mut low = HANDLE::default();
    // SAFETY: the token opened above, with the right to duplicate; a local
    // out handle.
    unsafe {
        DuplicateTokenEx(
            own,
            rights,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &raw mut low,
        )
    }
    .expect("a copy of the token");
    // SAFETY: the token opened above, closed once.
    let _ = unsafe { CloseHandle(own) };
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
    unsafe { SetTokenInformation(low, TokenIntegrityLevel, (&raw const label).cast(), length) }
        .expect("the copy lowered to Low");
    // SAFETY: the SID the conversion allocated, freed once.
    let _ = unsafe { LocalFree(Some(HLOCAL(sid.0))) };
    low
}
