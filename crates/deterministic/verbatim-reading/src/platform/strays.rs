//! The unopened elements dropped on their way on this thread, which a test's side of a
//! reader checks.

use std::cell::Cell;

thread_local! {
    /// How many unopened elements were dropped on their way on this thread.
    static STRAYED: Cell<u64> = const { Cell::new(0) };
}

/// Counts an unopened element dropped on its way: the stray of a platform whose
/// elements hold no reference.
pub fn count() {
    // The count is modular by intent: only whether it moved is read.
    STRAYED.set(STRAYED.get().wrapping_add(1));
}

/// How many were counted.
#[must_use]
pub fn counted() -> u64 {
    STRAYED.get()
}
