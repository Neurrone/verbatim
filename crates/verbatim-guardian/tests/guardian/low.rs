//! A process at Low integrity and Verbatim's processes and pipes
//! (`docs/design/security-model.md`, "Another signed-in user, or a
//! lower-trust process"): this test's own executable, started again at Low
//! integrity as a helper, tries each way to stop Verbatim. The pipes refuse
//! it, and so do the guardian, Core, the listener and an outpost, opened to
//! be terminated, waited on or queried, since each is labelled at its own
//! level with no read, write or execute up.

// The helper's results are its exit code.
#![allow(clippy::exit)]

use std::time::Duration;

use verbatim_agent::low::{LOW, LowTest};
use verbatim_control::client::Client;
use verbatim_control::protocol::{InjectedFault, Request};
use verbatim_process::guardian::job::{Access, ProcessHandle};
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, OPEN_EXISTING,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE,
};
use windows::core::HSTRING;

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
    let helper = LowTest::start("low::low_integrity_helper", (HELPER, targets), None);
    helper
        .ended_within(bound())
        .expect("the helper ends within the bound")
}
