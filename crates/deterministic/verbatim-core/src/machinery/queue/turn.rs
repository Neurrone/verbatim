//! What each turn at the front did and waited for, which its trace tells.

use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use verbatim_model::{KeySeq, TraceId};
use verbatim_protocol::cause::Cause;
use verbatim_protocol::peer::{Backwards, Spent, Time};

use super::Resume;
use super::run::{Arrival, Awaiting, Entry, EntryId, Pause, Run, Task, WaitPoint, Waiting, Waits};
use crate::features::Job;
use crate::handlers::iaccessible_handler::ordered_win_event_limiter::Heard;
use crate::machinery::keys::HeldKey;

/// A started entry's whole state but its job, which the job, through its
/// context, and the reducer, through the entry or a request the job awaits,
/// share: so a job's calls act on its own turn, and no lookup of the front
/// can miss it.
#[derive(Debug)]
pub(crate) struct Turn {
    /// Its entry's, by which it is told from one that joined after another.
    pub(in crate::machinery) id: EntryId,
    /// The key what it says belongs to: the newest as its entry joined, or a
    /// later one whose effect it read ([`Cx::saw_later_keys`]).
    ///
    /// [`Cx::saw_later_keys`]: crate::machinery::cx::Cx::saw_later_keys
    pub(in crate::machinery) latest_key: KeySeq,
    /// Its press's, if the hook held it.
    pub(in crate::machinery) key: Option<HeldKey>,
    pub(in crate::machinery) job: &'static str,
    /// Where it last waited, `None` until it has.
    pub(in crate::machinery) at: Option<&'static Location<'static>>,
    pub(in crate::machinery) run: Run,
    /// What began its trace.
    pub(in crate::machinery) cause: Cause,
    /// The event that told of the focus its job reads and has not committed: at a
    /// check it gives way to a newer one too ([`Jobs::newer_focus_waits`]). `None`
    /// for a job that reads for anything else, such as a change, what a committed
    /// focus says, or the focus as Core finds it of its own accord. A focus's job
    /// begins with its own event, which its commit takes; the pump's has each
    /// candidate's while it reads that one ([`ReadsTold`]). Written by those three
    /// alone.
    ///
    /// [`Jobs::newer_focus_waits`]: super::Jobs::newer_focus_waits
    uncommitted: Option<Cause>,
    /// The step that queued it.
    pub(in crate::machinery) joined: Time,
    /// The step it began running.
    pub(in crate::machinery) ran: Time,
    /// Its asks' figures, which the reducer alone writes as it delivers to
    /// the job; spoiled once two stamps came out of order
    /// (ADR 0011, "Logging and latency").
    pub(in crate::machinery) asks: Result<Asks, Backwards>,
}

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
    pub(super) running_others_us: u64,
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
    fn delivered(&mut self, asked: Time, now: Time, spent: Option<Spent>) -> Result<(), Backwards> {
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
}

/// While a job reads a focus that another event told: until this is dropped, with the
/// read or before its end, a check judges the job's waits by that event. Then the job's
/// own is back.
#[must_use = "dropping it ends the read"]
pub(in crate::machinery) struct ReadsTold<'a> {
    turn: &'a SharedTurn,
    own: Option<Cause>,
}

impl<'a> ReadsTold<'a> {
    /// The job of `turn` reads the focus that `heard` told.
    pub(in crate::machinery) fn begins(turn: &'a SharedTurn, heard: &Heard) -> Self {
        let own = turn.borrow_mut().uncommitted.replace(heard.cause());
        Self { turn, own }
    }
}

impl Drop for ReadsTold<'_> {
    fn drop(&mut self) {
        self.turn.borrow_mut().uncommitted = self.own;
    }
}

impl Turn {
    /// The started turn of `waiting`, which began running at `ran`, and its
    /// job.
    pub(in crate::machinery) fn started(waiting: Waiting, ran: Time) -> (Self, Job) {
        let Arrival {
            job, awaits, cause, ..
        } = waiting.arrival;
        let is_told_focus = matches!(&job, Job::Focus(focus) if focus.is_told());
        let turn = Self {
            id: waiting.id,
            latest_key: waiting.latest_key,
            key: match awaits {
                Awaiting::Key(key) => Some(key),
                // A ticket takes a result back only while it waits.
                Awaiting::Nothing | Awaiting::Result(_) => None,
            },
            job: job.name(),
            at: None,
            run: Run {
                waits: Waits::Nothing { chain: None },
                #[cfg(feature = "sim")]
                reads: crate::machinery::reads::Reads::default(),
            },
            cause,
            uncommitted: is_told_focus.then_some(cause),
            joined: waiting.joined,
            ran,
            asks: Ok(Asks::default()),
        };
        (turn, job)
    }

    /// The event that told of the focus its job reads and has not committed.
    pub(in crate::machinery) const fn uncommitted(&self) -> Option<Cause> {
        self.uncommitted
    }

    /// Its job committed a focus: what it reads from here on is no longer to be
    /// committed.
    pub(in crate::machinery) const fn committed(&mut self) {
        self.uncommitted = None;
    }

    /// Counts what `count` adds to its figures, unless they are spoiled;
    /// the two stamps out of order that spoil them, the first time.
    pub(super) fn count(
        &mut self,
        count: impl FnOnce(&mut Asks) -> Result<(), Backwards>,
    ) -> Result<(), Backwards> {
        let Ok(asks) = &mut self.asks else {
            return Ok(());
        };
        let mut counted = *asks;
        match count(&mut counted) {
            Ok(()) => {
                *asks = counted;
                Ok(())
            }
            Err(backwards) => {
                self.asks = Err(backwards);
                Err(backwards)
            }
        }
    }

    /// Counts a request of its own asked at `asked`, which ended at `now`,
    /// with what its reader spent on it if it answered.
    pub(in crate::machinery) fn delivered(
        &mut self,
        asked: Time,
        now: Time,
        spent: Option<Spent>,
    ) -> Result<(), Backwards> {
        self.count(|asks| asks.delivered(asked, now, spent))
    }

    /// Counts the wait from `asked` to `now` for its reader to start, before
    /// its request could be sent.
    pub(in crate::machinery) fn started_reader(
        &mut self,
        asked: Time,
        now: Time,
    ) -> Result<(), Backwards> {
        self.count(|asks| {
            asks.starting_us = asks.starting_us.saturating_add(now.since(asked)?);
            Ok(())
        })
    }

    /// Counts blocking work begun at `began` that ended at `now`.
    pub(in crate::machinery) fn worked(&mut self, began: Time, now: Time) -> Result<(), Backwards> {
        self.count(|asks| {
            asks.work_us = asks.work_us.saturating_add(now.since(began)?);
            Ok(())
        })
    }

    /// Counts a sleep begun at `slept_at` that ended at `now`.
    pub(in crate::machinery) fn slept(
        &mut self,
        slept_at: Time,
        now: Time,
    ) -> Result<(), Backwards> {
        self.count(|asks| {
            asks.sleeping_us = asks.sleeping_us.saturating_add(now.since(slept_at)?);
            Ok(())
        })
    }

    /// What it has to say with, as it says.
    pub(in crate::machinery) const fn unsaid(&self) -> Unsaid {
        Unsaid {
            cause: self.cause,
            joined: self.joined,
            ran: self.ran,
            asks: self.asks,
        }
    }

    /// The number of its press's key, `None` when the hook held none.
    pub(in crate::machinery) fn key(&self) -> Option<KeySeq> {
        self.key.as_ref().map(HeldKey::number)
    }

    /// Where it waits, `None` until it has.
    pub(in crate::machinery) fn point(&self) -> Option<WaitPoint> {
        let job = self.job;
        self.at.map(|at| WaitPoint { job, at })
    }

    /// Its trace.
    pub(in crate::machinery) const fn trace(&self) -> TraceId {
        self.cause.trace()
    }

    /// Its job pauses at `at` while what `pause` runs runs, and goes on
    /// when `resume` is told: the entry leaves the front as the job's poll
    /// ends, which it awaits at once.
    pub(in crate::machinery) fn pause(
        &mut self,
        at: &'static Location<'static>,
        pause: Pause,
        resume: Sender<()>,
    ) {
        self.at = Some(at);
        self.run.waits = Waits::Paused {
            resume: Resume(resume),
            runs: pause,
        };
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
    /// What a job of `cause` that joined at `joined` and ran at `ran`
    /// hands speech, having had `answered` requests answered by worker jobs
    /// that made `calls` calls, with the three times of their crossings;
    /// `unanswered` requests end with no answer after `unanswered_us`; and
    /// having spent the four times given waiting for a reader to start, on
    /// blocking work, sleeping and running other jobs, for a test of what
    /// reads a path.
    #[cfg(feature = "sim")]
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
        Self {
            cause,
            joined,
            ran,
            asks: Ok(asks),
        }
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

/// An entry's turn, as its job and the reducer share it. No borrow of it is
/// held across a call that can reach a job, as with `Shared`.
pub(crate) type SharedTurn = Rc<RefCell<Turn>>;

/// The entry at the front, polled, or paused under it. Its job is let go of
/// before its turn, since what the job holds may use it.
#[derive(Debug)]
pub(crate) struct Front {
    /// Its job.
    pub(in crate::machinery) task: Task,
    /// Written out, not as `SharedTurn`, so that the shared-state ratchet
    /// counts it.
    pub(in crate::machinery) turn: Rc<RefCell<Turn>>,
}

impl Front {
    /// Where it waits, `None` until it has.
    pub(in crate::machinery) fn point(&self) -> Option<WaitPoint> {
        self.turn.borrow().point()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::num::{NonZeroU32, NonZeroU64};
    use std::rc::Rc;
    use std::sync::Arc;

    use verbatim_model::{Origin, TraceId};
    use verbatim_protocol::cause::{Began, Cause};
    use verbatim_protocol::peer::{Time, WinEvent, fixtures};

    use super::{ReadsTold, Turn};
    use crate::features::probe::Job;
    use crate::handlers::iaccessible_handler::ordered_win_event_limiter::Heard;
    use crate::machinery::queue::Queue;
    use crate::machinery::rules::Generation;

    const CORE: Origin = Origin::Core(NonZeroU32::MIN);

    fn cause(trace: u64) -> Cause {
        let number = NonZeroU64::new(trace).expect("a number");
        Cause::new(TraceId::new(CORE, number), Began::Core(Time(0)), Time(0))
    }

    /// A read of another event's focus that ends before it is done, as one whose job lets
    /// go of it, leaves the job judged by its own event again.
    #[test]
    fn a_read_let_go_of_gives_the_jobs_own_event_back() {
        let job = Job::new("probe", |_cx| async { Ok(()) });
        let entry = Queue::new(CORE).pump_entry(job.into(), cause(1), Time(1));
        let (mut turn, _) = Turn::started(entry, Time(1));
        turn.uncommitted = Some(cause(1));
        let turn = Rc::new(RefCell::new(turn));
        let tell = fixtures::win(WinEvent::Focus, fixtures::client(7));
        let heard = Heard::new(tell, Arc::new(Generation::none()), cause(2));
        let read = async {
            let _reads = ReadsTold::begins(&turn, &heard);
            std::future::pending::<()>().await;
        };
        let mut read = Box::pin(read);
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(read.as_mut().poll(&mut context).is_pending());
        assert_eq!(turn.borrow().uncommitted(), Some(cause(2)));
        drop(read);
        assert_eq!(turn.borrow().uncommitted(), Some(cause(1)));
    }
}
