//! When Windows calls a window hung.

use std::time::{Duration, Instant};

use verbatim_model::WindowHandle;
use verbatim_win32::window::{Readability, ghost_of, readability};

/// How long Windows may take to call a window hung once its thread handles no
/// message, about 5 seconds, with room for a busy runner.
const HUNG_WITHIN: Duration = Duration::from_secs(8);

/// Waits until Windows calls `window` hung. No setting of the application's makes
/// it sooner than about 5 seconds.
///
/// # Panics
///
/// When it does not within [`HUNG_WITHIN`].
pub fn until_hung(window: WindowHandle) {
    until(window, Readability::is_hung);
}

/// Waits until a ghost stands in for `window`, which can be a moment after
/// Windows calls it hung, and gives the ghost's window.
///
/// # Panics
///
/// When none does within [`HUNG_WITHIN`].
pub fn until_ghosted(window: WindowHandle) -> WindowHandle {
    until(window, |now| now == Readability::Ghosted);
    ghost_of(isize::from(window))
        .and_then(WindowHandle::new)
        .expect("the ghost is there while the window hangs")
}

/// Waits until `is` says so of how `window` is read.
#[expect(
    clippy::disallowed_methods,
    reason = "Windows raises no event as it comes to call a window hung"
)]
fn until(window: WindowHandle, is: impl Fn(Readability) -> bool) {
    let started = Instant::now();
    while !is(readability(isize::from(window))) {
        assert!(
            started.elapsed() < HUNG_WITHIN,
            "Windows did not call the window hung, or show its ghost, within {HUNG_WITHIN:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
