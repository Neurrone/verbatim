//! The messages between Verbatim's processes, and between Core and speech:
//! Core's with its
//! readers, the steps a batch is made of and the references they name
//! ([`peer`]), those between Core's thread and speech's ([`speech`]), a
//! cause's provenance ([`cause`]), an utterance's path ([`path`]) and the line of a child
//! that Windows would not end ([`not_ended`]), for debugging alone. A recording's other lines
//! and ids are `verbatim-recording-line`'s, and the calls and values they
//! carry `verbatim-windows-calls`'. Split
//! out of `verbatim-model` so that a message change does not rebuild what
//! depends on the model alone.
//!
//! Tier: vocabulary; it depends on `verbatim-model`, `verbatim-names-ids` and `verbatim-windows-calls`. It has no thread and no I/O. Start reading at the `peer` module, then `batch.rs`, whose step list generates each step, its kind and its answer together.
//!
//! - A reference to an object a reader keeps is a `ReaderRef` on the wire and a `CoreRef` in Core, and only `IntoCore` makes the second from the first, or Core's checkpoint restores it from a record of its `RestoredObjects`, which only reading a saved table makes and which no live reference's record converts to (`KeptRef`), so Core's copies share one record of what it holds.
//! - What speech tells Core that ends Core before a step (`FromSpeech::NoSpeech`) is no `SpeechAnswer`, so Core's reducer cannot be given it.
//! - A batch is a `Plan` of typed steps; a step's handle reads its answer once, of that step's type, so no step names another plan's handle or a step that does not exist.
//! - A step's subject is typed by the reference type its slot takes, made only by the constructors that hold its form; `Subject`, `BatchStep` and `TextNodeRef` say which combinations cannot be written.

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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

// The derive of `peer::NamesIds` names this crate by its own name.
extern crate self as verbatim_protocol;

pub mod cause;
pub mod latency;
pub mod not_ended;
pub mod path;
pub mod peer;
pub mod speech;

/// The model, for the paths `property_set!` writes in other crates.
#[doc(hidden)]
pub use verbatim_model as model;
