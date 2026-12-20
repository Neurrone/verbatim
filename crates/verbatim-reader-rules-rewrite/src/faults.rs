//! A fault point in code the live reader and the replay share, for a test
//! that replays a live reader's recording and needs a panic only the
//! replay has: armed on one thread, the test's, so a live child that runs
//! the same binary unarmed and the tests beside it never hit it. A logic
//! crate cannot depend on `verbatim-faults`, so it compiles its own point,
//! as `verbatim-audio` does (Claude, 2026-12-20).

use std::cell::Cell;

thread_local! {
    /// Whether this thread's UI Automation callbacks panic in `heard`.
    static HEARD_PANICS: Cell<bool> = const { Cell::new(false) };
}

/// Arms the point on this thread: each UI Automation callback's `heard`
/// (`crate::registration::heard`) panics there from now on.
pub fn arm_heard_panics() {
    HEARD_PANICS.with(|armed| armed.set(true));
}

/// Whether `heard` panics on this thread.
pub(crate) fn heard_panics() -> bool {
    HEARD_PANICS.try_with(Cell::get).unwrap_or(false)
}
