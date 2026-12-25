//! The error mode this process chose, applied again after a launch: a test
//! binary of its own, since the mode and the choice are the process's.

#![allow(
    clippy::expect_used,
    clippy::wildcard_enum_match_arm,
    reason = "a test"
)]
#![expect(unsafe_code, reason = "the test sets and reads the error mode")]

use std::time::Duration;

use verbatim_process::error_reporting;
use verbatim_process::guardian::job::start_outside_jobs;
use windows::Win32::System::Diagnostics::Debug::{
    GetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX,
    SetErrorMode,
};

/// Launches this executable, to run no test, in a process whose mode is what
/// `CreateProcessW` sets for its moment, as another launch's put it back, and
/// gives whether the process keeps its crashes from Windows after it.
fn kept_away_after_a_launch() -> bool {
    // SAFETY: no pointers; sets this process's error mode.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX) };
    let exe = std::env::current_exe().expect("this test's executable");
    let (child, _) =
        start_outside_jobs(&exe, "--exact no_such_test".as_ref(), &[]).expect("the child starts");
    // SAFETY: no arguments; reads this process's error mode.
    let mode = unsafe { GetErrorMode() };
    assert!(
        child.wait_exit(Duration::from_secs(10)).expect("the wait"),
        "the child ends"
    );
    mode & SEM_NOGPFAULTERRORBOX.0 != 0
}

/// A launch that ends with a mode other than the chosen one leaves the
/// chosen one, whichever it is.
#[test]
fn a_launch_leaves_the_chosen_error_mode() {
    error_reporting::keep_away();
    assert!(kept_away_after_a_launch(), "kept away");
    error_reporting::follow(true);
    assert!(!kept_away_after_a_launch(), "left to Windows");
}
