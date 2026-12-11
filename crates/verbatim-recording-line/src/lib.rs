//! A recording's line format
//! (`books/dev/src/reference/crates/verbatim-recording-line.md`): each
//! line's kind and fields ([`line`]) and the ids it names its processes,
//! threads and pipes by ([`ids`]), whose calls and values are
//! `verbatim-windows-calls`'. Beneath the protocol, so that a message
//! change does not rebuild the recording and the window wrappers above it.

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
        clippy::unwrap_used
    )
)]

pub mod ids;
pub mod line;
