//! What runs a reader's process over Windows, its one job: its start from its command line,
//! its workers, its registrations, its hook thread and the shell that serves its root over
//! Core's pipes, which the readers' two binaries run. What each does is decided in
//! `verbatim-reader-process`, and every call into an application is `verbatim-reader-live`'s,
//! given here recorded.
//!
//! The process's own side of Windows is `verbatim-process`'s, `verbatim-process-record`'s
//! and `verbatim-win32`'s. What writes no call line here:
//!
//! - its link to Core, its ports and its threads' inboxes, and the waits on them, with the
//!   clock reading that times each: what they bring and take is a hand-off, which has its
//!   own line, and a due is judged by its turn's recorded reading;
//! - a handler's thread's joining of the apartment, which is inside its event's
//!   `callback` line;
//! - the cancelling of a stuck call and the wait for its worker's thread, with the clock
//!   they are timed by: no root and no rule reads them, and the worker's recorded answer
//!   says what became of its call (`worker::cancel`);
//! - how long an event waited for the hook's thread, which the text log alone tells;
//! - its log, its panic hook, exception filter and error mode, its crash link, its clock's
//!   start, its threads' priorities and its own end: the process's own set-up;
//! - what it reads before it has a recorder, its command line among it, which its
//!   `process` line holds.
//!
//! Tier: Windows-specific, in no role. Only the readers' binaries and the API matrix may depend on it. Start reading at `begin.rs`, then `shell.rs`; its threads are the readers' workers, the registration thread and the callback and hook threads described in their modules. A reader's panic hook is `verbatim_process_record::panics`' `Policy::Ends`, installed first by `begin`; its main thread's serving, each worker's job and each registration item run under `catching` (`books/dev/src/explanation/design/containment.md`, "A panic in a reader"). A worker is a thread in a single-threaded apartment, which answers its messages while it waits for a job (`worker::jobs`); the main, registration, callback and hook threads are never in one, and the registration thread registers only on elements it found itself. Every worker enables cancellation of its COM calls, and the main thread cancels an abandoned worker's call at once and every 50 ms until its thread ends, and every worker's at the clean end, from its wait's timeouts with no thread of its own (`worker::cancel`). Between two turns the main thread writes the reader's root part when one is due and the root is quiet, then posts each worker holding its lease and the registration thread an unstamped `Checkpoint` item at which each writes its own part (`shell::checkpoint`).

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
#![forbid(unsafe_code)]

mod begin;
pub mod events;
pub mod shell;
pub mod worker;

pub use begin::{Started, listener, outpost};
pub use verbatim_reader_live::{platform::Element, system};
