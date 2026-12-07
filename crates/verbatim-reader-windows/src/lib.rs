//! The rewrite's readers on Windows: the calls the listener and the
//! outposts make, as the Windows `Platform`, and the threads that make them
//! (`books/dev/src/reference/crates/verbatim-reader-windows.md`). Its code
//! is safe: every unsafe call is in the wrapper crates it calls.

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

pub mod events;
pub mod platform;
pub mod programs;
pub mod shell;
pub mod waiter;
pub mod worker;
