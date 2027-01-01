//! The GUI that runs for Core ended before it runs: a test binary of its own, since
//! wxWidgets runs once per process.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::wildcard_enum_match_arm,
    reason = "a test"
)]

use std::time::Instant;

use verbatim_gui::{GuiOutside, LoopEnd, menu};
use verbatim_settings::gui::MenuEnded;

/// An end posted before the GUI runs, as Core's exit can post it while
/// wxWidgets starts, is taken from the main loop once it runs, never inside
/// wxWidgets' start, where a shutdown finds no main loop and aborts the
/// process: the loop returns as asked, and the end's wait is over.
#[test]
fn an_end_posted_before_the_gui_runs_ends_it_as_asked() {
    let (handle, menu_loop) = menu();
    let ending = handle.end();
    let outside = GuiOutside {
        tell: Box::new(|told| panic!("nothing asks Core for anything: {told:?}")),
        list_outputs: Box::new(|| Ok(verbatim_audio::ListedOutputs::default())),
    };
    let ended = menu_loop
        .run(outside, verbatim_recording::recorder::unrecorded())
        .expect("wxWidgets starts");
    assert_eq!(ended, LoopEnd::Asked);
    assert_eq!(ending.wait(Instant::now()), MenuEnded::Gone);
}
