//! The one per-thread count of the cross-process calls the backends make
//! (`books/dev/src/reference/performance.md`, "What counts as a call"),
//! each counted by [`count`] as it is made. `verbatim-uia` counts a UIA
//! client method that the application's provider answers and the raw
//! probe's window message; `verbatim-ia2` an `IAccessible` method,
//! `IAccIdentity`'s identity string, the acquisitions, a `QueryInterface`
//! for any interface but `IUnknown` on another process's object, and a list
//! view's or tree view's window message (each module's documentation lists
//! its calls). One API call counts once, however many round trips it makes
//! inside it.
//!
//! Nothing here refuses a call. The gate that refuses an abandoned
//! worker's, and the count a reader reports, are its `Platform`'s
//! (`books/dev/src/explanation/design/recording.md`, "What is recorded, and where").
//!
//! Beside the count is [`forbid_com`], which the readers mark their main
//! and hook threads with.

use std::cell::Cell;

use verbatim_model::{CallCounts, CallKind};

thread_local! {
    /// Whether this thread releases no COM object ([`forbid_com`]).
    static NO_COM: Cell<bool> = const { Cell::new(false) };
}

/// Marks this thread as one that must stay responsive and so releases no
/// COM object of an application's, since a final release can call into a
/// hung application and wait for it (`CLAUDE.md`, "Design principles"):
/// set on a reader's main thread and its hook thread. `verbatim-uia`'s `InMta` reads it as it is dropped, and ends the
/// process in debug builds on such a thread. The mark lasts for the
/// thread's life.
pub fn forbid_com() {
    NO_COM.with(|no| no.set(true));
}

/// Whether this thread was marked by [`forbid_com`]; false while its
/// thread-local storage is being torn down.
#[must_use]
pub fn com_forbidden() -> bool {
    NO_COM.try_with(Cell::get).unwrap_or(false)
}

thread_local! {
    /// This thread's calls.
    static COUNTS: Cell<CallCounts> = const {
        Cell::new(CallCounts {
            uia: 0,
            msaa: 0,
            window_messages: 0,
            connections: 0,
        })
    };
}

/// Counts one cross-process call of `kind` on this thread.
#[track_caller]
pub fn count(kind: CallKind) {
    // No counted call is made under one of the outpost's locks, checked in
    // debug builds.
    crate::held_locks::check("a counted call into an application");
    COUNTS.with(|counts| {
        let mut current = counts.get();
        current.record(kind);
        counts.set(current);
    });
}

/// Counts, on this thread, that the call just counted under its kind
/// connected to a window by its handle ([`CallCounts::connections`]).
pub fn count_connection() {
    COUNTS.with(|counts| {
        let mut current = counts.get();
        current.record_connection();
        counts.set(current);
    });
}

/// This thread's calls, leaving them counted: those one step made are the
/// difference between two looks.
#[must_use]
pub fn peek() -> CallCounts {
    COUNTS.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread is marked as one that releases no COM object only once it
    /// asks, and only that thread.
    #[test]
    fn forbidding_com_marks_only_this_thread() {
        std::thread::spawn(|| {
            assert!(!com_forbidden());
            forbid_com();
            assert!(com_forbidden());
            std::thread::spawn(|| assert!(!com_forbidden()))
                .join()
                .expect("an unmarked thread");
        })
        .join()
        .expect("the marked thread");
    }

    /// A thread's calls are counted by kind, and are its own.
    #[test]
    fn a_threads_calls_are_counted_by_kind() {
        std::thread::spawn(|| {
            assert!(peek().is_empty());
            count(CallKind::Uia);
            count(CallKind::Msaa);
            count(CallKind::WindowMessage);
            count_connection();
            let counted = CallCounts {
                uia: 1,
                msaa: 1,
                window_messages: 1,
                connections: 1,
            };
            assert_eq!(peek(), counted);
            // Another thread's calls are its own.
            std::thread::spawn(|| count(CallKind::Uia))
                .join()
                .expect("the thread ran");
            assert_eq!(peek(), counted);
            count(CallKind::Msaa);
            assert_eq!(peek().msaa, 2);
        })
        .join()
        .expect("the counting thread");
    }
}
