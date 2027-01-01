//! The questions out to readers: each asked once, and ended once.
//!
//! What a job asks is [`Posed`], which is turned to the run of a reader it goes
//! to as an [`Unsent`]. Until that run is up it is in its [`Backlog`]; from
//! then on it is one of its [`RunRequests`]. Both tables are private: a request
//! ends by its run's answer, by a call given its [`Ending`] or with its whole
//! run, each of which gives back an [`Ended`], or is let go of, when nobody
//! awaits it any more.
//!
//! The running job takes its outcome as its request ends, here; every other
//! awaiter is given its own from the [`Ended`], by `reducer::requests`.
//!
//! Nothing here writes to a reader, logs or queues a job: a call gives back
//! what is to be written ([`Sent`], [`Holds`]) and logged, as values, and
//! `reducer::requests` does both. What the reducer hears of on its own are the
//! notices of a time limit dropped, of an answer misread and of a request lost
//! with its backlog. Which reader is asked, and when a run starts and ends, is
//! `processes`'.

mod ending;
mod out;
mod pair;
mod question;
mod run;
#[cfg(test)]
mod tests;

pub(crate) use ending::{Ended, Ending, Given, Gone, Halt, Probes, Reply};
pub(crate) use out::{Backlog, Owner, PingEnds, StepsFor, Unended, Unsent, Watcher};
pub(crate) use pair::{Pair, Paired};
pub(crate) use question::{Posed, Replied, Turned, Unsendable};
pub(crate) use run::{Holds, RunRequests, Sent};
