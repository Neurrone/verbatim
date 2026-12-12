//! The focus listener (decision D13; ADR 0003, "Readers tell, Core
//! asks"): one permanent process holding the desktop-global UI Automation
//! registration and global MSAA hooks, telling Core of every event it
//! hears and answering Core's requests on what it kept. [`run_listener`]
//! is its runtime ([`listener`]), its reading threads the shell of the
//! pure schedule (`reading`). [`read_object`] is its run of a batch on a
//! kept element and [`read_msaa_batch`] of one on MSAA objects at their
//! events' addresses, for a test that stands in for it. What the listener
//! decides without a call, its check threads' calls, its kept elements,
//! the reading threads' schedule, the foreground watch and the tells'
//! drops, is `verbatim-listener-logic`'s.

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
    clippy::unwrap_used,
    unsafe_code
)]

mod call_log;
pub mod listener;
mod reading;

pub use call_log::{CallObserver, read_object, read_object_observed};
pub use listener::asked::read_msaa_batch;
pub use listener::run_listener;
