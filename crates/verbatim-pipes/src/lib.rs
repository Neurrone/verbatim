//! Messages over pipes, and the one queue a thread waits on: Windows'
//! unfinished reads and writes, the memory lent to Windows while one runs, a
//! frame cut across reads, and the wake of a thread that waits for both a pipe
//! and another thread's item.
//!
//! - [`overlapped`]: a pipe's ends, an operation in flight and the port its
//!   completion comes by.
//! - [`port_queue`]: a thread's queue on a port of its own.
//! - [`transport`]: a message's frame, and the ways a thread reads and writes one.
//! - [`link`]: a port that gives items and completions in the order they came,
//!   a pipe's writing end, and the codec of a message.
//!
//! Tier: Windows-specific, with no thread of its own; each caller owns the thread that reads or writes an end. Start reading at `transport`, then `overlapped`.
//!
//! - Pipes have no name: a named pipe would need a descriptor, a label, the first-instance flag and a rule for the moment before the child opens its end, in which another process of the same user could connect first.
//! - Both ends are overlapped and none is wrapped in a `std::fs::File`, which aborts on an overlapped handle; a buffer is always asked for, since a zero buffer makes every write wait for its reader.
//! - A frame is written with one write and at most one write is in flight per pipe, so a frame never costs its reader a second wake and frames never interleave; a started frame is never cancelled, and a child never exits with a write in flight, since a frame cut part-way would make every later frame on a byte-mode pipe misread.
//! - An operation on a port-served end that completes at once is handled where it was issued, so it costs no wake; `PortReader::read_on` alone posts one for it, so that what waits on a `PortQueue` goes first.
//! - A thread that only moves messages, microseconds per wake, runs at `Highest` (`verbatim_win32::scheduling`), since a thread made ready at normal priority waits out a running normal-priority thread's quantum.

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

pub mod link;
pub mod overlapped;
pub mod port_queue;
#[cfg(test)]
mod testing;
pub mod transport;
