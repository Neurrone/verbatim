//! What an utterance's path to speech holds: its saying job's figures, which
//! Core counts and speech tells in its latency records
//! (ADR 0011, "Logging and latency").

use verbatim_model::TraceId;

use crate::cause::Cause;
use crate::peer::{Backwards, Spent, Time};

/// The figures of a running job's asks and waits, each derived from a time
/// the reducer holds already, so no time is held twice
/// (ADR 0011, "Logging and latency"). Only requests the job
/// awaits itself count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Asks {
    answered: u32,
    calls: u32,
    starting_us: u64,
    to_readers_us: u64,
    reads_us: u64,
    from_readers_us: u64,
    unanswered: u32,
    unanswered_us: u64,
    work_us: u64,
    sleeping_us: u64,
    running_others_us: u64,
}

impl Asks {
    /// The requests answered.
    #[must_use]
    pub const fn answered(&self) -> u32 {
        self.answered
    }

    /// The calls into applications their worker jobs made.
    #[must_use]
    pub const fn calls(&self) -> u32 {
        self.calls
    }

    /// The time waiting for a reader to start before a request could be
    /// sent.
    #[must_use]
    pub const fn starting_us(&self) -> u64 {
        self.starting_us
    }

    /// The time from each asking step, its own remaining work included, to
    /// its reader's worker job; the whole time of an answer no worker gave.
    #[must_use]
    pub const fn to_readers_us(&self) -> u64 {
        self.to_readers_us
    }

    /// The worker jobs' own time.
    #[must_use]
    pub const fn reads_us(&self) -> u64 {
        self.reads_us
    }

    /// The time from each worker job's end to the step that took its
    /// answer.
    #[must_use]
    pub const fn from_readers_us(&self) -> u64 {
        self.from_readers_us
    }

    /// The requests that ended with no answer.
    #[must_use]
    pub const fn unanswered(&self) -> u32 {
        self.unanswered
    }

    /// Their time.
    #[must_use]
    pub const fn unanswered_us(&self) -> u64 {
        self.unanswered_us
    }

    /// Blocking work's time.
    #[must_use]
    pub const fn work_us(&self) -> u64 {
        self.work_us
    }

    /// The time the job slept, its timed waits.
    #[must_use]
    pub const fn sleeping_us(&self) -> u64 {
        self.sleeping_us
    }

    /// The time a drain ran the queue inside the job's turn.
    #[must_use]
    pub const fn running_others_us(&self) -> u64 {
        self.running_others_us
    }

    /// Takes the ending of a request asked at `asked` and ended at `now`,
    /// with what its reader spent on it if it answered.
    ///
    /// The figures here and below are saturating sums because the
    /// arithmetic lint refuses a plain `+`: each sums lengths within one
    /// job's turn on the run's clock, or counts of its asks and calls, far
    /// below the largest value, so none saturates.
    ///
    /// # Errors
    ///
    /// [`Backwards`], here and below, for two stamps out of order.
    pub fn delivered(
        &mut self,
        asked: Time,
        now: Time,
        spent: Option<Spent>,
    ) -> Result<(), Backwards> {
        match spent {
            Some(Spent::Worker(worked)) => {
                let to = worked.began().since(asked)?;
                let back = now.since(worked.ended())?;
                self.to_readers_us = self.to_readers_us.saturating_add(to);
                self.reads_us = self.reads_us.saturating_add(worked.took_us());
                self.from_readers_us = self.from_readers_us.saturating_add(back);
                self.answered = self.answered.saturating_add(1);
                self.calls = self.calls.saturating_add(worked.calls());
            }
            Some(Spent::NoWorker) => {
                let whole = now.since(asked)?;
                self.to_readers_us = self.to_readers_us.saturating_add(whole);
                self.answered = self.answered.saturating_add(1);
            }
            None => {
                let whole = now.since(asked)?;
                self.unanswered_us = self.unanswered_us.saturating_add(whole);
                self.unanswered = self.unanswered.saturating_add(1);
            }
        }
        Ok(())
    }

    /// Takes the wait from `asked` to `now` for a reader to start.
    ///
    /// # Errors
    ///
    /// [`Backwards`], for the two out of order.
    pub fn started_reader(&mut self, asked: Time, now: Time) -> Result<(), Backwards> {
        self.starting_us = self.starting_us.saturating_add(now.since(asked)?);
        Ok(())
    }

    /// Takes blocking work begun at `began` that ended at `now`.
    ///
    /// # Errors
    ///
    /// [`Backwards`], for the two out of order.
    pub fn worked(&mut self, began: Time, now: Time) -> Result<(), Backwards> {
        self.work_us = self.work_us.saturating_add(now.since(began)?);
        Ok(())
    }

    /// Takes a sleep begun at `slept_at` that ended at `now`.
    ///
    /// # Errors
    ///
    /// [`Backwards`], for the two out of order.
    pub fn slept(&mut self, slept_at: Time, now: Time) -> Result<(), Backwards> {
        self.sleeping_us = self.sleeping_us.saturating_add(now.since(slept_at)?);
        Ok(())
    }

    /// Takes a pause from `paused_at` to `now`, in which other jobs ran.
    ///
    /// # Errors
    ///
    /// [`Backwards`], for the two out of order.
    pub fn ran_others(&mut self, paused_at: Time, now: Time) -> Result<(), Backwards> {
        self.running_others_us = self.running_others_us.saturating_add(now.since(paused_at)?);
        Ok(())
    }
}

/// What a saying job hands speech with its utterance: its cause, when it
/// joined the queue and began running, and its figures so far. Only
/// [`Unsaid::said`], called by Core's shell as it applies the `Say`, makes
/// it a [`Path`] (ADR 0011, "Logging and latency").
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Unsaid {
    cause: Cause,
    joined: Time,
    ran: Time,
    asks: Result<Asks, Backwards>,
}

impl Unsaid {
    /// What a job of `cause` that joined at `joined` and began running at `ran`
    /// hands speech, with its figures so far.
    #[must_use]
    pub const fn new(
        cause: Cause,
        (joined, ran): (Time, Time),
        asks: Result<Asks, Backwards>,
    ) -> Self {
        Self {
            cause,
            joined,
            ran,
            asks,
        }
    }

    /// What a job of `cause` that joined at `joined` and ran at `ran`
    /// hands speech, having had `answered` requests answered by worker jobs
    /// that made `calls` calls, with the three times of their crossings;
    /// `unanswered` requests end with no answer after `unanswered_us`; and
    /// having spent the four times given waiting for a reader to start, on
    /// blocking work, sleeping and running other jobs, for a test of what
    /// reads a path.
    #[cfg(any(test, feature = "fixtures"))]
    #[must_use]
    pub fn fixture(
        cause: Cause,
        (joined, ran): (Time, Time),
        (answered, calls, (to, reads, back)): (u32, u32, (u64, u64, u64)),
        (unanswered, unanswered_us): (u32, u64),
        [starting_us, work_us, sleeping_us, running_others_us]: [u64; 4],
    ) -> Self {
        let asks = Asks {
            answered,
            calls,
            to_readers_us: to,
            reads_us: reads,
            from_readers_us: back,
            unanswered,
            unanswered_us,
            starting_us,
            work_us,
            sleeping_us,
            running_others_us,
        };
        Self::new(cause, (joined, ran), Ok(asks))
    }

    /// The path of the utterance said at `said`.
    #[must_use]
    pub const fn said(self, said: Time) -> Path {
        Path { unsaid: self, said }
    }

    /// Its trace.
    #[must_use]
    pub const fn trace(&self) -> TraceId {
        self.cause.trace()
    }
}

/// An utterance's path: its saying job's cause, times and figures, and when
/// Core's shell handed it to speech.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Path {
    unsaid: Unsaid,
    said: Time,
}

impl Path {
    /// What began its trace.
    #[must_use]
    pub const fn cause(&self) -> Cause {
        self.unsaid.cause
    }

    /// The step that queued its job.
    #[must_use]
    pub const fn joined(&self) -> Time {
        self.unsaid.joined
    }

    /// The step its job began running.
    #[must_use]
    pub const fn ran(&self) -> Time {
        self.unsaid.ran
    }

    /// Its job's figures, or the two stamps out of order that spoiled them.
    ///
    /// # Errors
    ///
    /// [`Backwards`], when they are spoiled.
    pub const fn asks(&self) -> Result<Asks, Backwards> {
        self.unsaid.asks
    }

    /// When Core's shell handed it to speech.
    #[must_use]
    pub const fn said(&self) -> Time {
        self.said
    }
}
