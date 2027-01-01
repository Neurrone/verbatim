//! The questions out to readers: each asked once, and ended once.
//!
//! What a job asks is [`Posed`], which is turned to the run of a reader it goes
//! to as an [`Unsent`]. Until that run is up it is one of its [`Waiting`]; from
//! then on it is one of its [`RunRequests`]. Both tables are private: a request
//! leaves one only by a call that is given its [`Ending`], or the end of the
//! whole run, and gives back an [`Ended`], which says what its awaiter is given,
//! or by the call that lets go of one nobody awaits any more.
//!
//! Nothing here sends, logs or queues. Each call is given the time, and gives
//! back what is to be written ([`Sent`], [`Holds`]) and what is to be logged, as
//! values; `reducer::requests` does both. Which reader is asked, and when a run
//! starts and ends, is `processes`'.

mod ending;
mod out;
mod question;
mod run;
#[cfg(test)]
mod tests;

pub(crate) use ending::{Ended, Ending, Given, Gone, Halt, Probes, Reply};
pub(crate) use out::{Awaited, Limit, Owner, Unsent, Waiting, Watcher};
pub(crate) use question::{Posed, Replied, Turned};
pub(crate) use run::{Holds, RunRequests, Sent};
