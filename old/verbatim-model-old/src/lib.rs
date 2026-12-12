//! The old product's share of the model
//! (`books/dev/src/reference/crates/verbatim-model-old.md`): the modules of
//! `verbatim-model` that only the old crates and the shared crates' old
//! paths use, kept apart so that `verbatim-model` holds the vocabulary the
//! rewrite speaks. It re-exports `verbatim-model` whole, and the old crates
//! name it as `verbatim-model` through a renamed dependency, so their
//! `verbatim_model::` paths are unchanged. It is deleted with the old
//! crates.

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

pub use verbatim_model::*;

pub mod batch;
mod event;
pub mod event_kind;
pub mod hung;
pub mod matcher;
pub mod protocol;
pub mod request;
pub mod tell;
mod terminal;

pub use event::{Arrival, Effect, Input, Observed};
pub use terminal::{TerminalMatch, TerminalScope};
