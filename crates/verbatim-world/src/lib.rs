//! The world server: one implementation that answers accessibility reads
//! from a recorded world at a simulated time. Scenario replay links it, and a
//! harness in another language loads it through the C interface ([`c`]),
//! so every reader replayed over a world meets the same Windows.
//!
//! [`World::load`] parses a recording ([`format`]). A [`Server`] over it
//! answers reads, releases the events and inputs that are due, takes the
//! reader's own actions, and logs every miss. Its guide is
//! `books/dev/src/reference/crates/verbatim-world.md`.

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

pub mod c;
mod clock;
pub mod format;
mod reads;
mod server;
mod text;
mod world;

pub use clock::{Deed, SimTime};
pub use reads::{
    Access, Ancestor, CacheRequest, Cached, CachedFrom, Condition, MessageAnswer, Read, Refusal,
    Walk, Why,
};
pub use server::{Due, Miss, Missed, Server, What};
pub use text::{Endpoint, Moved, Range};
pub use world::{LoadError, ReadTimes, World};
