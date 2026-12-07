//! Wasm extension host (decision D6; `docs/design/rewrite/extensions-design.md`).
//!
//! Runs extensions as Wasm components under wasmtime, in a contained host
//! process of its own, so no Wasm runtime is in Core. Capabilities are
//! deny-by-default and derived from a component's imports, never declared.
//! The runtime stays behind this crate's seam so it remains replaceable.
//!
//! Skeleton only in M0.

// This crate is deleted in the rewrite's deletion order
// (`docs/roadmap/skeleton.md`, "Replaced and removed"), so its
// violations of the panic-free lints are not fixed
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]
#![forbid(unsafe_code)]
