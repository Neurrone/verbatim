//! The launch's logs: its folder, the launches that make none, the filter,
//! and the lines the guardian's ends write
//! (`docs/design/logging-latency.md`, section 3).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use verbatim_log::VERBATIM_LOG;

use super::{GUARDIAN, Guardian, Names, core, quit, window_of};

/// The launch's folder holds the guardian's and Core's lines in one file,
/// which others may read and copy while Verbatim runs but none may delete,
/// and beside it each child's; a quit leaves every process that ended
/// deliberately a closing line.
#[test]
fn a_launch_s_folder_holds_every_log() {
    let names = Names::new("logs");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    // Its listener is launched, so Core's quit waits for the listener's exit.
    guardian.expect_once("Core is ready");
    let log = guardian.logs.join(VERBATIM_LOG);
    let copy = names.dumps.with_extension("copies");
    std::fs::create_dir_all(&copy).expect("a folder for the copy");
    std::fs::copy(&log, copy.join(VERBATIM_LOG)).expect("the log is copied while it is written");
    assert!(std::fs::remove_file(&log).is_err(), "the log is deleted");
    // Opened before the quit: another test's launch may remove an ended
    // launch's folder, past the ten it keeps.
    let mut reading =
        std::fs::File::open(guardian.logs.join("listener.log")).expect("the listener's log");
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let whole = guardian.whole_log().join("\n");
    for process in ["guardian", "core-1"] {
        let closing = format!(" {process} info general [-] the log ends dropped=0");
        assert!(whole.contains(&closing), "{process}: {whole}");
    }
    let mut listener = String::new();
    reading.read_to_string(&mut listener).expect("it is read");
    assert!(
        listener.contains("the log ends dropped=0"),
        "the listener's: {listener}"
    );
    for ended in ["core-1", "listener"] {
        let line = format!("{} process={ended}", verbatim_log::ENDED);
        assert!(whole.contains(&line), "{ended}: {whole}");
    }
}

/// A launch refused before its folder is made says why on the standard
/// error it was given, and makes no folder.
#[test]
fn a_refused_launch_says_why_on_its_own_standard_error() {
    let mut child = Command::new(GUARDIAN)
        .args(["--record", "loud", "--record-folder", r"C:\verbatim-none"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the guardian starts");
    let logs = Path::new(GUARDIAN)
        .with_file_name("logs")
        .join(child.id().to_string());
    let _ = std::fs::remove_dir_all(&logs);
    let mut given = String::new();
    let mut error = child.stderr.take().expect("its standard error");
    error.read_to_string(&mut given).expect("it is read");
    assert!(!child.wait().expect("it exits").success());
    assert!(given.contains("Verbatim cannot start"), "{given}");
    assert!(!logs.exists(), "{}", logs.display());
}

/// A launch that does not become the guardian says why on the standard error
/// it was given, and neither makes a folder nor removes an older launch's:
/// here one whose instance pipe's name is no name.
#[test]
fn a_launch_that_fails_prunes_no_older_launch() {
    let names = Names::new("failed-launch");
    let copies = names.dumps.with_extension("copies");
    let logs = copies.join("logs");
    let older: Vec<PathBuf> = (0..12).map(|n| logs.join(format!("older-{n}"))).collect();
    for folder in &older {
        std::fs::create_dir_all(folder).expect("an older launch's folder");
    }
    let exe = copies.join("verbatim-guardian.exe");
    std::fs::copy(GUARDIAN, &exe).expect("the guardian is copied");
    let output = Command::new(&exe)
        .env("VERBATIM_GUARDIAN_TEST_INSTANCE", "x".repeat(300))
        .stdin(Stdio::null())
        .output()
        .expect("the guardian runs");
    assert!(!output.status.success());
    let given = String::from_utf8_lossy(&output.stderr);
    assert!(
        given.contains("the instance pipe could not be created"),
        "{given}"
    );
    let left = std::fs::read_dir(&logs).expect("the logs' folder").count();
    assert_eq!(left, older.len());
}

/// A panic of the guardian's is written in the form the end-to-end harness's
/// defect check matches, which the runtime's own line, with the thread's id
/// after its name, is not.
#[test]
fn a_panic_of_the_guardian_is_a_line_the_harness_judges() {
    let names = Names::new("panic");
    let mut guardian = Guardian::start(&names, &[], Some("guardian-panic"));
    assert_ne!(guardian.exited(), 0);
    let log = guardian.whole_log().join("\n");
    assert!(log.contains("thread 'main' panicked at "), "{log}");
}

/// The end of the Windows session, told to the guardian's window as Windows
/// tells it, ends the guardian with its last lines, its closing line and its
/// recording's `stopped` line. It is a copy with no recording process beside
/// it, so its recording stays as it wrote it.
#[test]
fn the_end_of_the_session_writes_the_guardian_s_last_lines() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        ENDSESSION_LOGOFF, SendMessageW, WM_ENDSESSION, WM_QUERYENDSESSION,
    };
    let names = Names::new("session-end");
    let copies = names.dumps.with_extension("copies");
    std::fs::create_dir_all(&copies).expect("a folder for the copies");
    let exe = copies.join("verbatim-guardian.exe");
    std::fs::copy(GUARDIAN, &exe).expect("the guardian is copied");
    std::fs::copy(core(), copies.join("verbatim-core-rewrite.exe")).expect("Core is copied");
    let recording = copies.join("recording");
    let folder = recording.to_str().expect("a path of text");
    let mut guardian = Guardian::start_at(
        &exe,
        &names,
        &["--record", "detailed", "--record-folder", folder],
        None,
    );
    guardian.core_started();
    let window = window_of(guardian.child.id(), "Verbatim guardian");
    let logging_off = LPARAM(isize::try_from(ENDSESSION_LOGOFF).expect("it fits"));
    // SAFETY: messages with no pointers, sent to the guardian's window.
    let may_end = unsafe { SendMessageW(window, WM_QUERYENDSESSION, None, Some(logging_off)) };
    assert_eq!(may_end.0, 1);
    let told = Instant::now();
    // SAFETY: as above; it returns as the guardian ends.
    unsafe { SendMessageW(window, WM_ENDSESSION, Some(WPARAM(1)), Some(logging_off)) };
    assert_eq!(guardian.exited(), 0);
    let took = told.elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
    let log = guardian.whole_log();
    // Core may write on until the guardian's job ends it.
    let guardians = |line: &&String| line.contains(" guardian ");
    let last = log.iter().rfind(guardians).expect("a line");
    assert!(
        last.ends_with(" guardian info general [-] the log ends dropped=0"),
        "{log:#?}"
    );
    assert!(
        log.iter()
            .any(|line| line.contains("the session is ending")),
        "{log:#?}"
    );
    let recorded = std::fs::read(recording.join("guardian-1.jsonl")).expect("its recording");
    let recorded = String::from_utf8_lossy(&recorded);
    assert!(
        recorded.contains(r#""st":{"why":"quit"}"#),
        "{recorded:.2000}"
    );
}

/// A guardian that cannot make its launch's folder, here as a file has the
/// name of the folder it goes in, warns on the standard error it was given
/// and writes its whole log there. It is a copy with no Core beside it, so
/// it ends once it fails to start one.
#[test]
fn a_launch_with_no_folder_logs_to_its_own_standard_error() {
    let names = Names::new("unmade");
    let copies = names.dumps.with_extension("copies");
    std::fs::create_dir_all(&copies).expect("a folder for the copy");
    std::fs::write(copies.join("logs"), "a file").expect("a file named logs");
    let exe = copies.join("verbatim-guardian.exe");
    std::fs::copy(GUARDIAN, &exe).expect("the guardian is copied");
    let output = Command::new(&exe)
        .env("VERBATIM_GUARDIAN_LEAVE_FLAG", "1")
        .env("VERBATIM_GUARDIAN_TEST_INSTANCE", &names.instance)
        .env("RUST_LOG", "info")
        .stdin(Stdio::null())
        .output()
        .expect("the guardian runs");
    let given = String::from_utf8_lossy(&output.stderr);
    for wanted in [
        "the launch's log folder could not be made",
        "the log ends dropped=0",
    ] {
        assert!(given.contains(wanted), "{wanted}: {given}");
    }
}

/// A malformed `RUST_LOG` is passed over and warned of once, in the
/// guardian's log as in Core's.
#[test]
fn a_malformed_filter_is_warned_of() {
    let names = Names::new("filter");
    let _ = core();
    let exe = Path::new(GUARDIAN);
    let mut guardian = Guardian::filtered(exe, &names, (&[], None), "verbatim=loud");
    let warned = guardian.expect("RUST_LOG is no log filter");
    assert!(warned.contains("verbatim=loud"), "{warned}");
    guardian.core_started();
    quit(&names);
    assert_eq!(guardian.exited(), 0);
}
