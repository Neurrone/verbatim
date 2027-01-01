//! The listener and the outposts as Core runs and asks them: the link to each,
//! its launches and its end, which one a question goes to, and each window's
//! API verdict, which a probe in one of them gives.
//!
//! The questions out to them are `requests`, and are sent and answered in
//! `reducer::requests`. The applications whose programs they read are
//! `settings_apps_and_rules::applications`, and what an event of theirs becomes
//! is in `commands_and_events`.

pub(crate) mod launches;
pub(crate) mod links;
pub(crate) mod peers;
pub(crate) mod question_subject;
pub(crate) mod verdicts;
