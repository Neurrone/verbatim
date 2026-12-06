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

#[cfg(test)]
mod common;
#[cfg(test)]
mod contract;
#[cfg(test)]
mod msaa;
#[cfg(test)]
mod uia;
