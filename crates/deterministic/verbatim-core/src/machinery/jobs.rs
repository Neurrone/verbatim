//! The queue and what runs in it: the entries and the jobs paused under the
//! front one, what a job may wait for, the tickets and timers of results to
//! come, and why a wait has no answer.
//!
//! What polls the jobs is the reducer's `runner`, what a job holds is `cx`, and
//! which kinds of job there are, and what each does to those that wait, is
//! `commands_and_events::job_kinds`.

pub(crate) mod failure;
pub(crate) mod queue;
pub(crate) mod tickets;
pub(crate) mod work;
