//! What Windows says of a window: how its raw answers
//! ([`verbatim_windows_calls`]) become the facts that the protocol's messages
//! carry, for the readers and Core's shell alike.
//!
//! Tier: logic. It runs on whichever thread asks, live and in the replay.
//!
//! - No read here calls into an application, so a thread that must stay responsive may make each. What an application answered a provider probe is given to [`answers::provider`], which makes no call.
//! - [`answers`] says what each raw answer means, of a window and of the process that serves it. [`Windows`] is the reads of a window by what they give, [`WindowReads`] is those reads over Windows' calls, with the process and clock reads that the readers make beside them, and [`acceptance`] is the facts Core's acceptance test judges a window by.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::unwrap_used
    )
)]

mod acceptance;
pub mod answers;
mod reads;
mod window;

pub use acceptance::{acceptance, owned_acceptance, owned_acceptance_of, top};
pub use reads::WindowReads;
pub use window::{PlainFacts, PlainRead, Read, Style, WindowNow, Windows};
