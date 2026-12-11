//! What the rewrite's readers share: the calls they make
//! ([`platform::Platform`]), the step executor over them, the workers that
//! run it, and the rules of their messages to Core
//! (`docs/design/rewrite/design.md`, "Reader reducers and workers").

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

pub mod answers;
pub mod arena;
#[cfg(feature = "replay")]
pub mod bench;
pub mod crew;
pub mod event;
pub mod execute;
pub mod ids;
mod node;
pub mod outbox;
pub mod platform;
pub mod reader;
pub mod registration;
#[cfg(feature = "replay")]
pub mod replay;
#[cfg(feature = "rig")]
pub mod rig;
pub mod role;
pub mod run;
#[cfg(test)]
mod scripted;
mod text;
pub mod values;
pub mod win_event;
pub mod worker;
#[cfg(feature = "world")]
pub mod world;

pub use node::nearest_window;
