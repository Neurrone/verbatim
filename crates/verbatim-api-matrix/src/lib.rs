//! The real-API matrix's tests.
//!
//! One module per `supported <module>` cell of
//! `crates/verbatim-protocol/matrix.txt`, holding one test per outcome its
//! row's kind requires (`docs/design/rewrite/scenarios.md`, "How each
//! supported cell is tested"). Each test makes one targeted call through
//! Verbatim's Windows `Platform` on a desktop, with no Verbatim running.
//! `cargo xtask ci` holds the modules and the cells to each other.
//!
//! The tests are ignored by default, since they need the desktop, and run
//! with `cargo test -p verbatim-api-matrix -- --ignored` once
//! `cargo build -p mockapp` has built the scripted provider.
//!
//! Tier: Windows-specific, a test crate with no thread of its own beyond each test's workers. Each test holds one lock for its whole run, so the tests run one at a time. `cargo xtask ci` holds the modules and the cells to each other (`xtask/src/matrix.rs`; the file's format is read by `xtask/src/matrix/file.rs`):
//!
//! - A cell `supported a::b` names the module at `src/a/b.rs` or `src/a/b/mod.rs`, which holds a test function named after each outcome its row's kind requires (`Row::outcomes`).
//! - Every test is in a module a cell names, but for a column's `facts` module, whose tests are named by what they pin.
//! - Each kind of the readers' emitter table has its `uia-remote` cell `supported contract` and a case `contract` in `src/contract/`, so a new kind of program cannot reach the outposts without its case.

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

#[cfg(test)]
mod common;
#[cfg(test)]
mod contract;
#[cfg(test)]
mod messages;
#[cfg(test)]
mod msaa;
#[cfg(test)]
mod uia;
