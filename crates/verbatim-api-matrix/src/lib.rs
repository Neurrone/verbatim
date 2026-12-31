//! The real-API matrix's tests.
//!
//! One module per `supported <module>` cell of
//! `crates/deterministic/verbatim-protocol/matrix.txt`, and per read that file leaves out, holding
//! one test per outcome its row's kind requires. A read whose tests are plain is a row
//! of `plain::reads!` in its column's `mod.rs`, which makes its module. Each test makes one targeted call through
//! Verbatim's Windows `Platform` on a desktop, with no Verbatim running.
//! `cargo xtask ci` holds the modules and the cells to each other.
//!
//! The tests are ignored by default, since they need the desktop. GitHub's
//! `api-matrix` job runs them on every push, on x64 and ARM64, and
//! `cargo nextest run --profile matrix -p verbatim-api-matrix --run-ignored only`
//! runs the same ones here, once `cargo build -p mockapp` has built the
//! scripted provider and `cargo build -p verbatim-e2e` the text box. The
//! profile, in `.config/nextest.toml`, names the one test it leaves out.
//!
//! Tier: Windows-specific, a test crate with no thread of its own beyond each test's workers. Each test holds one lock for its whole run, so the tests run one at a time. `cargo xtask ci` holds the modules and the cells to each other (`crates/verbatim-matrix-scan/src/main.rs`; the file's format is read by `crates/verbatim-matrix-scan/src/file.rs`):
//!
//! - A cell `supported a::b` names the module at `src/a/b.rs` or `src/a/b/mod.rs`, or a row `b` of `src/a/mod.rs`, which holds a test function named after each outcome its row's kind requires (`Row::outcomes`).
//! - Every test is in a module a cell names, but for a column's `facts` module, whose tests are named by what they pin; the `uia-remote` column's is `contract::facts`.
//! - The file's `system` blocks name their tests one by one: what Verbatim relies on of Windows beside the accessibility APIs, such as the keyboard hook's in `system::keyboard_hook`.
//! - Each kind of the readers' emitter table has its `uia-remote` cell `supported contract` and a case `contract` in `src/contract/`, so a new kind of program cannot reach the outposts without its case.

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

#[cfg(test)]
mod common;
#[cfg(test)]
mod contract;
#[cfg(test)]
mod ia2;
#[cfg(test)]
mod messages;
#[cfg(test)]
mod msaa;
#[cfg(test)]
mod plain;
#[cfg(test)]
mod system;
#[cfg(test)]
mod uia;
