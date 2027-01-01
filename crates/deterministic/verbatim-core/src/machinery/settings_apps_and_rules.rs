//! What decides how Core behaves, and for which program: the settings with
//! their profiles, a record for each application, and the generations of the
//! extensions' rules, with their reload.
//!
//! The rounds of reads that the rules on a focus ask for are
//! `focus::rule_rounds`, and the rules on an event as it arrives are judged in
//! `commands_and_events::event_judging`.

pub(crate) mod applications;
pub(crate) mod rules;
pub mod settings;
