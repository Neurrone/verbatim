//! What a key press and an event become: the press and the command it runs, the
//! unsent keys, a caret key's wait for its effect, an event's name, its judging
//! and its handlers, the pump of the MSAA events, and what Core says.
//!
//! The commands themselves and the lists of handlers are the features', in
//! `features`. An event of a focus or a foreground goes on in `focus`, and the
//! queue that each job joins is `jobs::queue`.

pub(crate) mod acceptance;
pub mod caret;
pub mod commands;
pub(crate) mod event;
pub(crate) mod event_data;
pub(crate) mod event_judging;
pub(crate) mod event_names;
pub(crate) mod events;
pub(crate) mod job_kinds;
pub(crate) mod keys;
pub(crate) mod message;
pub(crate) mod msaa_events;
pub(crate) mod presses;
pub(crate) mod pump;
pub(crate) mod speech;
pub(crate) mod uia_events;
