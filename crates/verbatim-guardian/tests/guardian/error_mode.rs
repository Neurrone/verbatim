//! Whether Windows Error Reporting handles each process's crashes: the
//! error mode in force in the process, read from outside while it lives and
//! once it has ended, when it is the mode it ended with. It is the cause of
//! what Windows does, so the tests need no machine that writes reports, and
//! no wait for one that never comes.

use std::ffi::c_void;
use std::os::windows::io::AsRawHandle as _;

use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::line::Kind;
use verbatim_recording::load::Folder;
use verbatim_recording::start::Start;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::Debug::SEM_NOGPFAULTERRORBOX;

use super::asked::{recorder, seals};
use super::copies::copied;
use super::low::launched;
use super::{Guardian, Names, held, pid_of, quit};

#[link(name = "ntdll")]
unsafe extern "system" {
    /// Reads one class of a process's facts.
    pub fn NtQueryInformationProcess(
        process: HANDLE,
        class: i32,
        read: *mut c_void,
        size: u32,
        written: *mut u32,
    ) -> i32;
}

/// `ProcessDefaultHardErrorMode`: the process's error mode, as
/// `SetErrorMode` sets it but for its lowest bit, which is inverted.
const DEFAULT_HARD_ERROR_MODE: i32 = 12;

/// Whether `process`, running or ended, keeps Windows Error Reporting from
/// its crashes.
fn keeps_reports_away(process: &ProcessHandle) -> bool {
    let mut mode = 0u32;
    // SAFETY: an open process, and a local of the size the class writes.
    let status = unsafe {
        NtQueryInformationProcess(
            HANDLE(process.handle().as_raw_handle()),
            DEFAULT_HARD_ERROR_MODE,
            (&raw mut mode).cast(),
            4,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(status, 0, "the process's error mode is not readable");
    mode & SEM_NOGPFAULTERRORBOX.0 != 0
}

/// Opens process `pid`, to read the mode it ends with.
fn watched(pid: u32) -> ProcessHandle {
    ProcessHandle::open(pid, Access::Watch).expect("the process opens")
}

/// The Core just started, the launch's `cores`th, once nothing of its start
/// can still replace its error mode ([`started_whole`]), asserted to keep
/// Windows Error Reporting away before a test makes it fail fast: one that did
/// not would have Windows write a dump, which pushes an older one out of the
/// user's folder.
pub fn unreported_core(guardian: &mut Guardian, cores: usize) -> ProcessHandle {
    let core = watched(guardian.core_started());
    guardian.gui_up(cores);
    started_whole(guardian, cores);
    assert!(keeps_reports_away(&core), "Core's mode was not put back");
    core
}

/// Waits until the launch's `cores`th Core has started its listener, its first
/// outpost and its synthesizer's host. `CreateProcessW` clears the mode for a
/// few milliseconds as it starts a program file Windows has not started before
/// (`verbatim_process::error_reporting`). Core writes a reader's line once it
/// has put the mode back, and the host's once the host, which runs only when
/// that call is done with it, has told that it started.
fn started_whole(guardian: &mut Guardian, cores: usize) {
    let core = format!(" core-{cores} ");
    for said in [
        ["a child was launched", LISTENER],
        ["a child was launched", OUTPOST],
        ["synthesizer started", "synth=espeak"],
    ] {
        let is_said =
            |line: &String| line.contains(&core) && said.iter().all(|part| line.contains(part));
        while !guardian.log.iter().any(is_said) {
            guardian.expect(&core);
        }
    }
}

/// Asserts that `process` has ended, and kept its end from Windows Error
/// Reporting.
#[track_caller]
pub fn assert_ended_unreported(process: &ProcessHandle) {
    held::exits("the process", process);
    assert!(
        keeps_reports_away(process),
        "the process ended with Windows Error Reporting on"
    );
}

/// The next reader of `image` launched after what was read of the log.
pub fn next_reader(guardian: &mut Guardian, image: &str) -> ProcessHandle {
    loop {
        let line = guardian.expect("a child was launched");
        if line.contains(image) {
            return watched(pid_of(&line));
        }
    }
}

const LISTENER: &str = "verbatim-listener-rewrite.exe";
const OUTPOST: &str = "verbatim-outpost-rewrite.exe";

/// Whether each process of a Verbatim whose settings file holds `settings`
/// ended keeping its crashes from Windows Error Reporting, at a quit once
/// Core's GUI, whose start replaces the error mode, was up: the guardian,
/// Core, and the first listener and outpost, which Core launches in no fixed
/// order with its GUI's start. The run is recorded, and each reader's start in it
/// must say what the reader did.
fn kept_to_the_end(test: &str, settings: &str) -> [bool; 4] {
    let names = Names::new(test);
    let exe = copied(&names, settings);
    let recording = names.copies().join("recording");
    let folder = recording.to_str().expect("a path of text");
    let recorded = ["--record", "detailed", "--record-folder", folder];
    let mut guardian = Guardian::start_at(&exe, &names, &recorded, None);
    let own = watched(guardian.child.id());
    let recorder = recorder(&mut guardian);
    let core = watched(guardian.core_started());
    guardian.gui_up(1);
    let listener = watched(launched(&mut guardian, LISTENER));
    let outpost = watched(launched(&mut guardian, OUTPOST));
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let kept = [
        ("the guardian", own),
        ("Core", core),
        ("the listener", listener),
        ("the outpost", outpost),
    ]
    .map(|(name, process)| {
        held::exits(name, &process);
        keeps_reports_away(&process)
    });
    let left = left_to_windows(&seals(&guardian, &recorder, &recording));
    assert_eq!(left, [!kept[2], !kept[3]], "what the readers' starts say");
    kept
}

/// Whether the listener's and the first outpost's start in `recording` say that
/// Core launched them to leave their crashes to Windows.
fn left_to_windows(recording: &Folder) -> [bool; 2] {
    let lines = recording.logs.iter().flat_map(|log| &log.lines);
    let mut said = [None; 2];
    for line in lines {
        let Kind::Process(process) = &line.line.kind else {
            continue;
        };
        match process.start {
            Start::Listener {
                windows_crash_dumps,
                ..
            } => said[0] = said[0].or(Some(windows_crash_dumps)),
            Start::Outpost {
                windows_crash_dumps,
                ..
            } => said[1] = said[1].or(Some(windows_crash_dumps)),
            Start::Core(_) | Start::Unreplayed => {}
        }
    }
    said.map(|said| said.expect("the reader's start is recorded"))
}

/// Every process keeps its crashes from Windows Error Reporting unless the
/// settings say otherwise.
#[test]
fn every_process_keeps_its_crashes_from_windows() {
    on_own_desktop!();
    assert_eq!(kept_to_the_end("no-windows-dumps", ""), [true; 4]);
}

/// With `windows_crash_dumps` on, Core's crashes and its readers' are left
/// to Windows; the guardian, which reads no settings, keeps its own away.
#[test]
fn the_setting_leaves_core_s_and_the_readers_crashes_to_windows() {
    on_own_desktop!();
    assert_eq!(
        kept_to_the_end("windows-dumps", "windows_crash_dumps = true\n"),
        [true, false, false, false]
    );
}
