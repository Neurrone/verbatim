//! The world reader, which the run recording replaces: what a world needs
//! of Windows and the applications, read at each event and written as
//! `verbatim-world`'s lines. Its guide is
//! `books/dev/src/reference/crates/verbatim-capture.md`.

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
// Its Windows calls are made here until the shared safe wrappers take them
// (`docs/design/lints-and-unsafe.md`, section 5, "Safe wrappers"), which is
// open work in the skeleton phase.
#![allow(unsafe_code)]

mod called;
pub mod capture;
pub mod clipboard;
pub mod clock;
pub mod controls;
pub mod desktop;
pub mod elements;
pub mod facts;
pub mod hooks;
pub mod markers;
pub mod msaa;
pub mod names;
pub mod objects;
pub mod said;
#[cfg(test)]
mod testing;
pub mod text;
pub mod uia;
pub mod variant;
mod widths;
