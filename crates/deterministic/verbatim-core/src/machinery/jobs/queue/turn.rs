//! What each turn at the front did and waited for, which its trace tells.

use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use verbatim_model::{KeySeq, TraceId};
use verbatim_protocol::cause::Cause;
use verbatim_protocol::path::{Asks, Unsaid};
use verbatim_protocol::peer::{Backwards, Spent, Time};

use super::Resume;
use super::run::{Arrival, Awaiting, Entry, EntryId, Pause, Run, Task, WaitPoint, Waiting, Waits};
use crate::features::Job;
use crate::machinery::commands_and_events::keys::HeldKey;
use crate::machinery::commands_and_events::msaa_events::ordered_win_event_limiter::Heard;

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
        self.count(|asks| asks.started_reader(asked, now))
    }

    /// Counts blocking work begun at `began` that ended at `now`.
    pub(in crate::machinery) fn worked(&mut self, began: Time, now: Time) -> Result<(), Backwards> {
        self.count(|asks| asks.worked(began, now))
    }

    /// Counts a sleep begun at `slept_at` that ended at `now`.
    pub(in crate::machinery) fn slept(
        &mut self,
        slept_at: Time,
        now: Time,
    ) -> Result<(), Backwards> {
        self.count(|asks| asks.slept(slept_at, now))
    }

    /// What it has to say with, as it says.
    pub(in crate::machinery) const fn unsaid(&self) -> Unsaid {
        Unsaid::new(self.cause, (self.joined, self.ran), self.asks)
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
    use crate::machinery::commands_and_events::msaa_events::ordered_win_event_limiter::Heard;
    use crate::machinery::jobs::queue::Queue;
    use crate::machinery::settings_apps_and_rules::rules::Generation;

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
