//! What the rewrite's readers share: the calls they make
//! ([`platform::Platform`]), the step executor over them, the workers that
//! run it, and the rules of their messages to Core
//! (`docs/design/rewrite/design.md`, "Reader reducers and workers").

pub mod arena;
#[cfg(feature = "world")]
pub mod bench;
pub mod crew;
pub mod event;
pub mod execute;
pub mod ids;
mod node;
pub mod outbox;
pub mod platform;
pub mod reader;
pub mod run;
mod text;
pub mod values;
pub mod worker;
#[cfg(feature = "world")]
pub mod world;

pub use node::nearest_window;
