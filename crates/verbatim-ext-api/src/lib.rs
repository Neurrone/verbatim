//! Extension API (decision D6; `docs/design/rewrite/extensions-design.md`).
//!
//! The WIT-defined `verbatim:ext` worlds are the durable contract between
//! Verbatim and extensions, plus the guest SDK that app modules and global
//! extensions build against. The API grows only by porting real app modules
//! and add-ons: no host-API additions without a consumer.
//!
//! Skeleton only in M0; v0 of the API lands with milestone M5.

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
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]
#![forbid(unsafe_code)]
