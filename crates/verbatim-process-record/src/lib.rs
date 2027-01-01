//! What is kept of a process, to be read after its run: its log, what its recorder
//! wrote in a section its parent outlives it with, and the dump of one that crashed
//! or hung.
//!
//! - [`log`] and [`launch_logs`]: a process's log, which no thread that logs writes
//!   itself, and the folder of a launch's logs.
//! - [`recording`]: whether a process records, its recorder's start, the thread that
//!   copies its ring to a file, and the dumps of the rings.
//! - [`crash`]: a crashed process's call stacks, saved by its parent: the link
//!   between the two, the exception filter, the snapshot and the one thread that
//!   writes a process's dumps.
//! - [`panics`]: the one panic hook of a process, which writes the panic in the log
//!   and the recording, then asks for the dump.
//!
//! It starts no process and ends no other program: a parent gives it the handle of a
//! process it started, and a process what its own line named. What it ends is its own
//! process, after a failure, and the frozen copy of another that a snapshot made. Who
//! starts one, watches it and ends it is `verbatim-process`, which depends on this.
//!
//! Tier: Windows-specific. Three kinds of thread are its own: a log's writer, a recording's copier of the ring and a dumping process's dump thread, `crash::DumpWriter`'s. Start reading at `recording::start`, then `crash`.
//!
//! - A launch's log folder keeps the newest ten launches and any older one still running; each child appends to one file named for it, so a crashed child and its replacement share it.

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
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it.
#![allow(unsafe_code)]

pub mod crash;
pub mod launch_logs;
pub mod log;
pub mod panics;
pub mod recording;
#[cfg(test)]
mod testing;
