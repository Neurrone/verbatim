//! The listener and the outposts, which Core runs and asks: each one's life from
//! its start to its exit, which are wanted and how long a failed one waits,
//! which one a question goes to, and what is judged of windows, by their API
//! and as hung or in use.
//!
//! Nothing here writes to a child, logs or queues a job: a call gives back what
//! a child held as its news came, and what follows from it, a crash's or any
//! other's, is `reducer::children`'s. The job that runs one that ended again, or
//! forgets it, is `reducer::peers`'. When Core is ready is `reducer::readiness`'.
//!
//! The questions out to them are `requests`, and are sent and answered in
//! `reducer::requests`. The applications whose programs they read are
//! `settings_apps_and_rules::applications`, and what an event of theirs becomes
//! is in `commands_and_events`.

pub(crate) mod links;
pub(crate) mod question_subject;
pub(crate) mod verdicts;
pub(crate) mod windows_in_use;
