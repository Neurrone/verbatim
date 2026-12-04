//! The world server: one implementation that answers accessibility reads
//! from a recorded world at a simulated time. A simulator links it, and a
//! harness in another language loads it through the C interface ([`c`]),
//! so every reader replayed over a world meets the same Windows.
//!
//! [`World::load`] parses a recording ([`format`]). A [`Server`] over it
//! answers reads, releases the events and inputs that are due, takes the
//! reader's own actions, and logs every miss. [`private`] says what a
//! recording holds that it must not. Its guide is
//! `books/dev/src/reference/crates/verbatim-world.md`.

pub mod c;
mod clock;
pub mod format;
mod others;
mod private;
mod reads;
mod server;
mod shell;
mod text;
mod world;

pub use clock::{Deed, SimTime};
pub use others::others;
pub use private::{private, profile_owner};
pub use reads::{
    Access, Ancestor, CacheRequest, Cached, CachedFrom, Condition, MessageAnswer, Read, Refusal,
    Walk, Why,
};
pub use server::{Due, Miss, Missed, Server, What};
pub use shell::{ShellText, shell_texts};
pub use text::{Endpoint, Moved, Range};
pub use world::{LoadError, ReadTimes, World};
