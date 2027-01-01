//! The error mode the process chose, applied again after wxWidgets' start: a
//! test binary of its own, since wxWidgets runs once per process.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::wildcard_enum_match_arm,
    reason = "a test"
)]
#![expect(unsafe_code, reason = "the test sets and reads the error mode")]

use verbatim_gui::{GuiOutside, LoopEnd, menu};
use verbatim_process::error_reporting;
use windows::Win32::System::Diagnostics::Debug::{
    GetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
};

/// The GUI's start, which replaces the error mode, leaves the process's
/// choice in force, though the mode was another's as it started, as while
/// another thread launches a process.
#[test]
fn the_guis_start_leaves_the_chosen_error_mode() {
    error_reporting::keep_away();
    // SAFETY: no pointers; sets this process's error mode.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    let (handle, menu_loop) = menu();
    let _ending = handle.end();
    let outside = GuiOutside {
        tell: Box::new(|told| panic!("nothing asks Core for anything: {told:?}")),
        list_outputs: Box::new(|| Ok(verbatim_audio::ListedOutputs::default())),
    };
    let ended = menu_loop
        .run(outside, verbatim_recording::recorder::unrecorded())
        .expect("wxWidgets starts");
    assert_eq!(ended, LoopEnd::Asked);
    // SAFETY: no arguments; reads this process's error mode.
    let mode = unsafe { GetErrorMode() };
    assert_ne!(mode & SEM_NOGPFAULTERRORBOX.0, 0, "{mode:#x}");
}
