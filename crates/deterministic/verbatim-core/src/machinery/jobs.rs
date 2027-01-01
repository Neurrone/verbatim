//! Core's list of its own work: what its jobs are, what they may wait for, the
//! tickets and timers of results to come, and why a wait has no answer.
//!
//! What decides which of them runs next is [`order`], which knows nothing of
//! what they are. What asks it and polls the jobs is the reducer's `runner`,
//! what a job holds is `cx`, and which kinds of job there are, and what each
//! does to those that wait, is `commands_and_events::job_kinds`.

pub(crate) mod failure;
pub(crate) mod order;
pub(crate) mod queue;
pub(crate) mod tickets;
pub(crate) mod work;
