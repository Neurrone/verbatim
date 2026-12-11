//! The real-API matrix's tests (`books/dev/src/reference/crates/verbatim-api-matrix.md`).
//!
//! One module per `supported <module>` cell of
//! `crates/verbatim-model/matrix.txt`, holding one test per outcome its
//! row's kind requires (`docs/design/rewrite/scenarios.md`, "How each
//! supported cell is tested"). Each test makes one targeted call through
//! Verbatim's Windows `Platform` on a desktop, with no Verbatim running.
//! `cargo xtask ci` holds the modules and the cells to each other.
//!
//! The tests are ignored by default, since they need the desktop, and run
//! with `cargo test -p verbatim-api-matrix -- --ignored` once
//! `cargo build -p mockapp` has built the scripted provider.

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
// TODO(port): the remote programs' typed call (`docs/design/recording.md`,
// "The replay build's amendment", "A remote program's call is typed")
// brings back the programs this suite compares with the calls, as it
// brings back the outposts' choice of `--classic-uia`.
// #[cfg(test)]
// mod contract;
#[cfg(test)]
mod msaa;
#[cfg(test)]
mod uia;
