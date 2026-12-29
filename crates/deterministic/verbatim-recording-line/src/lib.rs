//! A recording's line format: each
//! line's kind and fields ([`line`]) and the names of the threads a replay runs ([`threads`]), whose calls, values and names of
//! processes, threads and pipes ([`ids`]) are `verbatim-windows-calls`'. Beneath the protocol, so that a message
//! change does not rebuild the recording and the window wrappers above it.
//!
//! Tier: vocabulary, depending only on `verbatim-windows-calls`, whose calls and values a line frames; `verbatim-recording` re-exports its modules. It runs in whichever process reads or writes a recording's lines.
//!
//! The readers' deciding layer and Core, on a reducer's path, name these types, and the recorder reaches files and threads, which the determinism rule forbids on that path; so the format lives in a crate of its own, not in the recording crate.

#![forbid(unsafe_code)]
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
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

pub use verbatim_windows_calls::ids;
pub mod line;
pub mod threads;
