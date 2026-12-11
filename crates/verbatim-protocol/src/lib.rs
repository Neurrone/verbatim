//! The messages between Verbatim's processes
//! (`books/dev/src/reference/crates/verbatim-protocol.md`): Core's with its
//! readers, the steps a batch is made of and the references they name
//! ([`peer`]), a cause's provenance ([`cause`]), and the API matrix's list
//! of what each step and event covers ([`matrix`]). Split out of
//! `verbatim-model` so that a message change does not rebuild what speaks,
//! sounds, configures or draws (`docs/roadmap/skeleton.md`, the protocol
//! split).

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

// The derive of `peer::NamesIds` names this crate by its own name.
extern crate self as verbatim_protocol;

pub mod api;
pub mod cause;
pub mod disk;
pub mod matrix;
pub mod peer;

/// The recording's format, for the paths `api!` writes.
#[doc(hidden)]
pub use verbatim_recording as recording;

/// The model, for the paths `property_set!` writes in other crates.
#[doc(hidden)]
pub use verbatim_model as model;
