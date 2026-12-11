//! Verbatim's recording of its own runs, the run recording, designed in
//! `docs/design/recording.md`
//! (`books/dev/src/reference/crates/verbatim-recording.md`): the line types
//! and their format ([`line`], [`raw`], [`ids`], [`utf16`]), the stamps
//! hand-offs carry and the recorder neutral code appends through
//! ([`recorder`]), the loader ([`load`]), finalizing a log once its process
//! ended ([`finalize`]), sealing a recording's logs into one file
//! ([`seal`]), and the video's own file ([`video`]).
//!
//! It is a vocabulary crate of original code: the memory-mapped
//! segments a process's log is written into are a [`recorder::Sink`] of
//! the Windows side.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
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
        clippy::unwrap_used
    )
)]
#![forbid(unsafe_code)]

pub mod account;
pub mod blob;
pub mod finalize;
pub mod hash;
pub mod ids;
pub mod line;
pub mod load;
pub mod memory;
pub mod object;
pub mod raw;
pub mod recorder;
pub mod seal;
pub mod start;
pub mod utf16;
pub mod video;

#[cfg(test)]
mod tests;

pub use object::ObjectId;
