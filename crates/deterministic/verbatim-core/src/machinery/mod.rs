//! What every feature stands on: the queue, the reducer that runs it, the
//! requests and timers records hold, the peers' links and the unsent keys.

pub(crate) mod acceptance;
pub(crate) mod applications;
pub(crate) mod as_of;
pub mod caret;
pub mod commands;
pub(crate) mod control;
pub(crate) mod cx;
pub(crate) mod desktop;
pub(crate) mod drain;
pub(crate) mod dump;
pub(crate) mod event;
pub(crate) mod events;
pub(crate) mod failure;
pub(crate) mod focus;
pub(crate) mod foreground;
pub(crate) mod gate;
pub(crate) mod harness;
pub(crate) mod keys;
pub(crate) mod kinds;
pub(crate) mod links;
pub(crate) mod message;
pub(crate) mod named;
pub(crate) mod object;
pub(crate) mod peers;
pub(crate) mod pump;
pub(crate) mod queue;
#[cfg(feature = "sim")]
mod reads;
pub(crate) mod reducer;
pub(crate) mod rules;
pub(crate) mod saved;
pub mod settings;
pub(crate) mod speech;
pub(crate) mod started;
pub(crate) mod status;
pub(crate) mod text;
pub(crate) mod thing;
pub(crate) mod tickets;
pub(crate) mod what;
pub(crate) mod work;
