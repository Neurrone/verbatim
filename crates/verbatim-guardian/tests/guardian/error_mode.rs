//! Whether Windows Error Reporting handles each process's crashes: the
//! error mode in force in the process, read from outside while it lives and
//! once it has ended, when it is the mode it ended with. It is the cause of
//! what Windows does, so the tests need no machine that writes reports, and
//! no wait for one that never comes.

use std::ffi::c_void;
use std::os::windows::io::AsRawHandle as _;
use std::path::PathBuf;

use verbatim_process::guardian::job::{Access, ProcessHandle};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::Debug::SEM_NOGPFAULTERRORBOX;

use super::low::launched;
use super::{GUARDIAN, Guardian, Names, core, pid_of, quit};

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

/// The Core just started, the launch's `cores`th, once its GUI, whose start
/// replaces the error mode, is up, asserted to keep Windows Error Reporting
/// away before a test makes it fail fast: one that did not would have
/// Windows write a dump, which pushes an older one out of the user's folder.
pub fn unreported_core(guardian: &mut Guardian, cores: usize) -> ProcessHandle {
    let core = watched(guardian.core_started());
    guardian.gui_up(cores);
    assert!(keeps_reports_away(&core), "Core's mode was not put back");
    core
}

/// Asserts that `process` has ended, and kept its end from Windows Error
/// Reporting.
pub fn assert_ended_unreported(process: &ProcessHandle) {
    assert!(process.wait_exit(super::bound()).expect("the wait"));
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

/// Copies the guardian, Core, its readers and the recording process to `names`'s own
/// folder, beside `settings`, the settings they read there, and the sounds: the
/// guardian's copy. No synthesizer's host is among them, so the capture synthesizer
/// speaks.
pub fn copied(names: &Names, settings: &str) -> PathBuf {
    let copies = names.copies();
    let sounds = copies.join("sounds");
    std::fs::create_dir_all(&sounds).expect("a folder for the copies");
    for sound in std::fs::read_dir(core().with_file_name("sounds")).expect("the sounds") {
        let sound = sound.expect("a sound");
        std::fs::copy(sound.path(), sounds.join(sound.file_name())).expect("a sound is copied");
    }
    let copy = |from: PathBuf| {
        let to = copies.join(from.file_name().expect("a file's name"));
        std::fs::copy(from, &to).expect("a program is copied");
        to
    };
    copy(core());
    for beside in [LISTENER, OUTPOST, "verbatim-recorder.exe"] {
        copy(core().with_file_name(beside));
    }
    std::fs::write(copies.join("settings.toml"), settings).expect("the settings are written");
    copy(GUARDIAN.into())
}

const LISTENER: &str = "verbatim-listener-rewrite.exe";
const OUTPOST: &str = "verbatim-outpost-rewrite.exe";

/// Whether each process of a Verbatim whose settings file holds `settings`
/// ended keeping its crashes from Windows Error Reporting, at a quit once
/// Core's GUI, whose start replaces the error mode, was up: the guardian,
/// Core, and the first listener and outpost, which Core launches in no fixed
/// order with its GUI's start.
fn kept_to_the_end(test: &str, settings: &str) -> [bool; 4] {
    let names = Names::new(test);
    let exe = copied(&names, settings);
    let mut guardian = Guardian::start_at(&exe, &names, &[], None);
    let own = watched(guardian.child.id());
    let core = watched(guardian.core_started());
    guardian.gui_up(1);
    let listener = watched(launched(&mut guardian, LISTENER));
    let outpost = watched(launched(&mut guardian, OUTPOST));
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    [own, core, listener, outpost].map(|process| {
        assert!(process.wait_exit(super::bound()).expect("the wait"));
        keeps_reports_away(&process)
    })
}

/// Every process keeps its crashes from Windows Error Reporting unless the
/// settings say otherwise.
#[test]
fn every_process_keeps_its_crashes_from_windows() {
    assert_eq!(kept_to_the_end("no-windows-dumps", ""), [true; 4]);
}

/// With `windows_crash_dumps` on, Core's crashes and its readers' are left
/// to Windows; the guardian, which reads no settings, keeps its own away.
#[test]
fn the_setting_leaves_core_s_and_the_readers_crashes_to_windows() {
    assert_eq!(
        kept_to_the_end("windows-dumps", "windows_crash_dumps = true\n"),
        [true, false, false, false]
    );
}
