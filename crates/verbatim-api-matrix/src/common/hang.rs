//! When Windows calls a window hung.

use std::time::{Duration, Instant};

use verbatim_model::WindowHandle;
use verbatim_reader_rules::answers::windows::Readability;
use verbatim_win32::window::ghost_of;

/// How long Windows may take to call a window hung once its thread handles no
/// message, about 5 seconds, or to take that back: with room for a slow
/// runner, and for two such waits in one test of under a minute.
const TURNS_WITHIN: Duration = Duration::from_secs(20);

/// How the readers judge `window` now.
pub fn readability(window: WindowHandle) -> Readability {
    let mut system = verbatim_live::system(verbatim_recording::recorder::unrecorded());
    let Ok(judged) = verbatim_reader_rules::answers::windows::readability(&mut system, window);
    judged
}

/// Waits until Windows calls `window` hung. No setting of the application's makes
/// it sooner than about 5 seconds.
///
/// # Panics
///
/// When it does not within [`TURNS_WITHIN`].
pub fn until_hung(window: WindowHandle) {
    until(window, Readability::is_hung);
}

/// Waits until a ghost stands in for `window`, which can be a moment after
/// Windows calls it hung, and gives the ghost's window.
///
/// # Panics
///
/// When none does within [`TURNS_WITHIN`].
pub fn until_ghosted(window: WindowHandle) -> WindowHandle {
    until(window, |now| now == Readability::Ghosted);
    ghost_of(isize::from(window))
        .and_then(WindowHandle::new)
        .expect("the ghost is there while the window hangs")
}

/// Waits until `window` is read as one whose application answers, which can be a
/// moment after its thread handles a message again: Windows takes the ghost away
/// first.
///
/// # Panics
///
/// When it is not within [`TURNS_WITHIN`].
pub fn until_readable(window: WindowHandle) {
    until(window, |now| now == Readability::Readable);
}

/// Waits until `is` says so of how `window` is read.
#[expect(
    clippy::disallowed_methods,
    reason = "Windows raises no event as it calls a window hung, or stops"
)]
fn until(window: WindowHandle, is: impl Fn(Readability) -> bool) {
    let started = Instant::now();
    loop {
        let now = readability(window);
        if is(now) {
            return;
        }
        assert!(
            started.elapsed() < TURNS_WITHIN,
            "the window is still {now:?} after {TURNS_WITHIN:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
