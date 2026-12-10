//! Core's one queue: the waiting entries, the one at the front, and the
//! jobs paused under it (`docs/design/rewrite/design.md`, "Core's queue and
//! its async rules"). Core's records change only in a job at the front.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::Location;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::task::{Context, Poll};

use verbatim_model::cause::{Began, Cause, TraceNumber};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{AbortedBy, Backwards, PeerGeneration, RequestNumber, Spent, Time};
use verbatim_model::{KeySeq, WindowHandle};

use super::cx::{Cx, Worked};
use super::failure::GaveUp;
use super::keys::HeldKey;
use super::kinds::Kind;
use super::pump::{Added, By, Defer, Deferral, Heard, Limiter, Order, Pump, Unsorted, Urgency};
use super::tickets::{Awaited, Due, TimerNumber};
use crate::core::NotSend;
use crate::features::Job;

pub(crate) mod last_focus;

use last_focus::LastQueuedFocus;

/// Where a job waits: its name, and the line of code.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WaitPoint {
    job: &'static str,
    at: &'static Location<'static>,
}

impl WaitPoint {
    /// The job's name.
    #[must_use]
    pub const fn job(&self) -> &'static str {
        self.job
    }

    /// The line of code.
    #[must_use]
    pub const fn at(&self) -> &'static Location<'static> {
        self.at
    }
}

impl std::fmt::Debug for WaitPoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} at {}", self.job, self.at)
    }
}

/// An entry's number, counted up as entries arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) struct EntryId(u64);

/// A job's future. One that gives up says nothing, and its key goes.
pub type Running = Pin<Box<dyn Future<Output = Result<(), GaveUp>>>>;

/// A started entry's job, which its entry holds at the front, as it is
/// polled or paused, so that no entry is there without its job. The reducer
/// polls it with its entry taken out of the queue, outside Core's records,
/// since the job uses them as it runs.
pub(crate) struct Task(Running);

impl Task {
    /// The task of `job`'s future.
    pub(super) fn new(running: Running) -> Self {
        Self(running)
    }

    /// Runs its job to its next wait or its end.
    pub(super) fn poll(&mut self, context: &mut Context<'_>) -> Poll<Result<(), GaveUp>> {
        self.0.as_mut().poll(context)
    }
}

impl std::fmt::Debug for Task {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Task")
    }
}

/// An entry: its name and its job.
pub trait Entry: Sized {
    /// Its name in logs and dumps.
    fn name(&self) -> &'static str;

    /// Its job.
    fn run(self, cx: Cx) -> Running;
}

// So a waiting job holds no `Cx`.
const _: () = {
    const fn sent<T: Send>() {}
    sent::<Job>();
};

/// An entry in the line.
#[derive(Debug)]
pub(crate) struct Waiting {
    pub(super) id: EntryId,
    pub(super) kind: Kind,
    pub(super) latest_key: KeySeq,
    /// Its press's, if the hook held it.
    pub(super) key: Option<HeldKey>,
    /// What it is a result of, if its ticket can take it out of the line.
    pub(super) of: Option<Awaited>,
    pub(super) job: Job,
    /// What began its trace.
    pub(super) cause: Cause,
    /// The step that queued it.
    pub(super) joined: Time,
    /// Where it joined.
    pub(super) placed: Placed,
}

/// Where an entry joined: behind every entry, or, a desktop switch, ahead
/// of them, where NVDA handles it inside its drain
/// (`docs/design/jobs-and-pump.md`, "The desktop switch at the front").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placed {
    Back,
    Front,
}

/// The round: the entries one pump runs, none of which is replaced
/// (`docs/design/jobs-and-pump.md`, "When a round starts").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Round {
    /// The round that runs, to its last entry: none past it runs before a
    /// pump.
    Open { last: EntryId },
    /// Entries joined while nothing ran, claimed for the coming round,
    /// which begins at the pump: none of them is replaced meanwhile.
    Claimed { last: EntryId },
    /// The pump job is the front: the round closes at its end, holding
    /// what it queued and what joined while it ran.
    Pumping,
}

impl Default for Round {
    fn default() -> Self {
        Self::Open {
            last: EntryId::default(),
        }
    }
}

impl Round {
    /// Its last entry that runs, `None` while none of it may run yet.
    const fn runs_to(self) -> Option<EntryId> {
        match self {
            Self::Open { last } => Some(last),
            Self::Claimed { .. } | Self::Pumping => None,
        }
    }

    /// Whether a newer entry may replace `entry`: only one past it.
    fn past(self, entry: &Waiting) -> bool {
        match self {
            Self::Open { last } | Self::Claimed { last } => entry.id > last,
            Self::Pumping => false,
        }
    }
}

/// The running job.
pub(crate) struct Run {
    pub(super) waits: Waits,
    #[cfg(feature = "sim")]
    pub(super) reads: super::reads::Reads,
}

/// What the running job awaits. Each wait holds when its chain of requests,
/// or its blocking work, began, from which the chain's one due time is
/// counted (ADR 0003); another kind of wait ends the chain (Claude,
/// 2026-12-04).
pub(super) enum Waits {
    /// Nothing: it can be polled. `chain` is when its chain of requests
    /// began, if it has one, which its next request keeps.
    Nothing { chain: Option<Time> },
    /// The answer of this request.
    Answer { number: RequestNumber, began: Time },
    /// The answer of this request, a caret key's pass's read: a command
    /// that joins ends it (Dickson, 2026-12-09).
    CaretPass { number: RequestNumber, began: Time },
    /// Blocking work, begun at `began`, the work's own start.
    Work {
        number: RequestNumber,
        began: Time,
        deliver: Worked,
    },
    /// A timed wait, [`Cx::sleep`](super::cx::Cx::sleep), NVDA's
    /// `time.sleep` on its main thread: the job stays the front, and only
    /// its timer's firing ends the wait, which `due` holds, so dropping the
    /// job drops the timer. `slept_at` is the step it began sleeping, for
    /// its figure (`docs/design/logging-latency.md`, section 4.2).
    Sleep {
        due: Due,
        slept_at: Time,
        wake: Sender<()>,
    },
    /// To leave the front, paused, as its poll ends: set by its pause call
    /// alone, and taken by the reducer as the poll ends, before the entry
    /// goes back in the queue. The type does not keep it out of the queue,
    /// so the matches there name it, though it cannot occur.
    Paused { resume: Resume, runs: Pause },
}

impl Waits {
    /// What a job waits for once the request it awaited has its answer:
    /// nothing, its chain kept for its next request.
    pub(super) const fn answered(&self) -> Option<Self> {
        match *self {
            Self::Answer { began, .. } | Self::CaretPass { began, .. } => {
                Some(Self::Nothing { chain: Some(began) })
            }
            Self::Nothing { .. } | Self::Work { .. } | Self::Sleep { .. } | Self::Paused { .. } => {
                None
            }
        }
    }

    /// Takes the sleep the job sleeps, when its timer is `by`: when it began
    /// and what wakes the job, which then waits for nothing, its chain of
    /// requests ended.
    pub(super) fn take_sleep(&mut self, by: TimerNumber) -> Option<(Time, Sender<()>)> {
        match std::mem::replace(self, Self::Nothing { chain: None }) {
            Self::Sleep {
                due,
                slept_at,
                wake,
            } if due.timer() == by => Some((slept_at, wake)),
            waits @ (Self::Sleep { .. }
            | Self::Nothing { .. }
            | Self::Answer { .. }
            | Self::CaretPass { .. }
            | Self::Work { .. }
            | Self::Paused { .. }) => {
                *self = waits;
                None
            }
        }
    }

    /// Takes the blocking work the job awaits, with its number and its
    /// start, if `ends` says its number and when it began end it: the job
    /// then waits for nothing, and the caller hands the work's ending to
    /// what it gives.
    pub(super) fn take_work(
        &mut self,
        ends: impl Fn(RequestNumber, Time) -> bool,
    ) -> Option<(RequestNumber, Time, Worked)> {
        match std::mem::replace(self, Self::Nothing { chain: None }) {
            Self::Work {
                number,
                began,
                deliver,
            } if ends(number, began) => Some((number, began, deliver)),
            waits @ (Self::Work { .. }
            | Self::Nothing { .. }
            | Self::Answer { .. }
            | Self::CaretPass { .. }
            | Self::Sleep { .. }
            | Self::Paused { .. }) => {
                *self = waits;
                None
            }
        }
    }
}

impl std::fmt::Debug for Run {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self.waits {
            Waits::Nothing { .. } => "Run",
            Waits::Answer { .. } | Waits::CaretPass { .. } => "Run(awaits an answer)",
            Waits::Work { .. } => "Run(awaits blocking work)",
            Waits::Sleep { .. } => "Run(sleeps)",
            Waits::Paused { .. } => "Run(pauses)",
        })
    }
}

/// What a pause runs before its job goes on.
#[derive(Clone, Copy, Debug)]
pub(super) enum Pause {
    /// Every entry of the round: `Cx::drain(Drain::Flush)`.
    Round,
    /// Only the waiting results of this watch: the focus job's pump.
    Of(super::focus::WatchPump),
}

/// A started entry's whole state but its job, which the job, through its
/// context, and the reducer, through the entry or a request the job awaits,
/// share: so a job's calls act on its own turn, and no lookup of the front
/// can miss it.
#[derive(Debug)]
pub(crate) struct Turn {
    pub(super) latest_key: KeySeq,
    pub(super) key: Option<HeldKey>,
    pub(super) job: &'static str,
    /// Where it last waited, `None` until it has.
    pub(super) at: Option<&'static Location<'static>>,
    pub(super) run: Run,
    /// What began its trace.
    pub(super) cause: Cause,
    /// The step that queued it.
    pub(super) joined: Time,
    /// The step it began running.
    pub(super) ran: Time,
    /// Its asks' figures, which the reducer alone writes as it delivers to
    /// the job; spoiled once two stamps came out of order
    /// (`docs/design/logging-latency.md`, section 4.2).
    pub(super) asks: Result<Asks, Backwards>,
}

/// The figures of a running job's asks and waits, each derived from a time
/// the reducer holds already, so no time is held twice
/// (`docs/design/logging-latency.md`, section 4.2). Only requests the job
/// awaits itself count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

impl Turn {
    /// The started turn of `waiting`, which began running at `ran`, and its
    /// job.
    pub(super) fn started(waiting: Waiting, ran: Time) -> (Self, Job) {
        let turn = Self {
            latest_key: waiting.latest_key,
            key: waiting.key,
            job: waiting.job.name(),
            at: None,
            run: Run {
                waits: Waits::Nothing { chain: None },
                #[cfg(feature = "sim")]
                reads: super::reads::Reads::default(),
            },
            cause: waiting.cause,
            joined: waiting.joined,
            ran,
            asks: Ok(Asks::default()),
        };
        (turn, waiting.job)
    }

    /// Counts what `count` adds to its figures, unless they are spoiled;
    /// the two stamps out of order that spoil them, the first time.
    fn count(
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
    pub(super) fn delivered(
        &mut self,
        asked: Time,
        now: Time,
        spent: Option<Spent>,
    ) -> Result<(), Backwards> {
        self.count(|asks| asks.delivered(asked, now, spent))
    }

    /// Counts the wait from `asked` to `now` for its reader to start, before
    /// its request could be sent.
    pub(super) fn started_reader(&mut self, asked: Time, now: Time) -> Result<(), Backwards> {
        self.count(|asks| {
            asks.starting_us = asks.starting_us.saturating_add(now.since(asked)?);
            Ok(())
        })
    }

    /// Counts blocking work begun at `began` that ended at `now`.
    pub(super) fn worked(&mut self, began: Time, now: Time) -> Result<(), Backwards> {
        self.count(|asks| {
            asks.work_us = asks.work_us.saturating_add(now.since(began)?);
            Ok(())
        })
    }

    /// Counts a sleep begun at `slept_at` that ended at `now`.
    pub(super) fn slept(&mut self, slept_at: Time, now: Time) -> Result<(), Backwards> {
        self.count(|asks| {
            asks.sleeping_us = asks.sleeping_us.saturating_add(now.since(slept_at)?);
            Ok(())
        })
    }

    /// What it has to say with, as it says.
    pub(super) const fn unsaid(&self) -> Unsaid {
        Unsaid {
            cause: self.cause,
            joined: self.joined,
            ran: self.ran,
            asks: self.asks,
        }
    }

    /// The number of its press's key, `None` when the hook held none.
    pub(super) fn key(&self) -> Option<KeySeq> {
        self.key.as_ref().map(HeldKey::number)
    }

    /// Where it waits, `None` until it has.
    pub(super) fn point(&self) -> Option<WaitPoint> {
        let job = self.job;
        self.at.map(|at| WaitPoint { job, at })
    }

    /// Its job pauses at `at` while what `pause` runs runs, and goes on
    /// when `resume` is told: the entry leaves the front as the job's poll
    /// ends, which it awaits at once.
    pub(super) fn pause(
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

/// The trace number at which Core's numbers would reach the earcons' trace
/// ids, which start at Core's process id times 2^32: one Core run's
/// 2^32nd trace, logged as a defect (`docs/design/logging-latency.md`,
/// section 4.1).
const TRACE_BOUND: u64 = 1 << 32;

/// What a saying job hands speech with its utterance: its cause, when it
/// joined the queue and began running, and its figures so far. Only
/// [`Unsaid::said`], called by Core's shell as it applies the `Say`, makes
/// it a [`Path`] (`docs/design/logging-latency.md`, section 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsaid {
    cause: Cause,
    joined: Time,
    ran: Time,
    asks: Result<Asks, Backwards>,
}

impl Unsaid {
    /// What a job of `cause` that joined at `joined` and ran at `ran`
    /// hands speech, having had `answered` requests answered by worker jobs
    /// that made `calls` calls, with the three times of their crossings, for
    /// a test of what reads a path.
    #[cfg(feature = "sim")]
    #[must_use]
    pub fn fixture(
        cause: Cause,
        (joined, ran): (Time, Time),
        (answered, calls, (to, reads, back)): (u32, u32, (u64, u64, u64)),
    ) -> Self {
        let asks = Asks {
            answered,
            calls,
            to_readers_us: to,
            reads_us: reads,
            from_readers_us: back,
            ..Asks::default()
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
    pub const fn trace(&self) -> TraceNumber {
        self.cause.trace()
    }
}

/// An utterance's path: its saying job's cause, times and figures, and when
/// Core's shell handed it to speech.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    pub(super) task: Task,
    /// Written out, not as `SharedTurn`, so that the shared-state ratchet
    /// counts it.
    pub(super) turn: Rc<RefCell<Turn>>,
}

impl Front {
    /// Where it waits, `None` until it has.
    pub(super) fn point(&self) -> Option<WaitPoint> {
        self.turn.borrow().point()
    }
}

/// A job paused while what was pending runs, since the step of
/// `since`.
#[derive(Debug)]
struct Paused {
    front: Front,
    resume: Resume,
    runs: Runs,
    since: Time,
}

/// What a paused job waits to run.
#[derive(Clone, Copy, Debug)]
enum Runs {
    /// Every entry of the round, and a desktop switch placed at the front:
    /// a drain that runs the queue, `Cx::drain(Drain::Flush)`.
    Round,
    /// Only the results of `of` in the round, in their order: the focus job's
    /// pump of its watch. `before` is the last entry of the open round it
    /// widened, set back as the job resumes; the focus job never pumps
    /// under the pump job, so no other round is saved.
    Of { of: Awaited, before: EntryId },
}

impl Runs {
    /// Whether `entry` is one this pause runs, the round running to `last`.
    fn takes(self, entry: &Waiting, last: Option<EntryId>) -> bool {
        let in_round = last.is_some_and(|last| entry.id <= last);
        match self {
            Self::Round => entry.placed == Placed::Front || in_round,
            Self::Of { of, .. } => entry.placed == Placed::Back && in_round && entry.of == Some(of),
        }
    }
}

/// Tells a paused job to go on.
#[derive(Debug)]
pub(super) struct Resume(pub(super) Sender<()>);

/// A job of [`Cx::run_ahead_after`](super::cx::Cx::run_ahead_after), NVDA's
/// `wx.CallLater`, in the direct table: it runs at its time, at the next
/// point where no job runs, ahead of the waiting entries
/// (`docs/design/jobs-and-pump.md`, "The capability").
#[derive(Debug)]
enum Direct {
    /// Before its time, which `due` holds.
    Timed { due: Due, job: Job },
    /// Its time came at the step of `ready`, which began its trace, in the
    /// order `order` among the inputs that ask for a pump.
    Ready {
        job: Job,
        cause: Cause,
        ready: Time,
        order: Order,
    },
}

/// The queue and what it knows of arrivals.
#[derive(Debug, Default)]
pub struct Queue {
    last: EntryId,
    /// The last trace begun, `None` before the first
    /// (`docs/design/logging-latency.md`, section 4.1).
    last_trace: Option<TraceNumber>,
    /// The round: none of it is replaced, and a paused job waits for all
    /// of it.
    round: Round,
    /// The pump's request, with the MSAA events it will sort.
    pump: Pump,
    /// The order of the next input that asks for a pump or makes a direct
    /// job ready.
    order: Order,
    /// NVDA's last queued focus.
    pub(crate) last_focus: LastQueuedFocus,
    waiting: VecDeque<Waiting>,
    front: Option<Front>,
    paused: Vec<Paused>,
    /// The direct table, its ready jobs in the order their times came.
    direct: Vec<Direct>,
    newest_key: KeySeq,
    _not_send: NotSend,
}

impl Queue {
    /// Begins a trace, at the step of `now`, as `began` says: its cause,
    /// with whether its number reached the bound below which Core's numbers
    /// stay apart from the earcons' ids, which is a defect (section 4.1).
    pub(super) fn begin_trace(&mut self, began: Began, now: Time) -> (Cause, bool) {
        let trace = TraceNumber::after(self.last_trace);
        self.last_trace = Some(trace);
        (Cause::new(trace, began, now), trace.get() == TRACE_BOUND)
    }

    /// Queues `job` behind every entry at the step of `now`, with its
    /// press's key, what it is a result of, and what began its trace.
    pub(super) fn join(
        &mut self,
        (kind, job): (Kind, Job),
        (key, of): (Option<HeldKey>, Option<Awaited>),
        (cause, placed): (Cause, Placed),
        now: Time,
    ) {
        self.last = EntryId(self.last.0.saturating_add(1));
        let waiting = Waiting {
            id: self.last,
            kind,
            latest_key: self.newest_key,
            key,
            of,
            job,
            cause,
            joined: now,
            placed,
        };
        match placed {
            Placed::Front => self.waiting.push_front(waiting),
            Placed::Back => {
                // One that joins while nothing runs is claimed for the
                // coming round, as an idle queue began its round at once,
                // so the pump's delay adds no merging.
                if !self.round_runs() {
                    self.round = Round::Claimed { last: self.last };
                }
                self.waiting.push_back(waiting);
            }
        }
    }

    /// Whether a round runs: a job at the front or paused, the pump job's,
    /// or an entry of the open round waiting.
    fn round_runs(&self) -> bool {
        let open = self.round.runs_to();
        let waits = |last| self.waiting.iter().any(|entry: &Waiting| entry.id <= last);
        self.front.is_some()
            || !self.paused.is_empty()
            || self.round == Round::Pumping
            || open.is_some_and(waits)
    }

    /// The next order among the inputs that ask for a pump or make a direct
    /// job ready.
    fn stamp(&mut self) -> Order {
        let order = self.order;
        self.order = order.next();
        order
    }

    /// A pump is asked for, as `asks` says, NVDA's `requestPump`
    /// (`core.py` 1180 to 1199): at once; or, from no request, at the
    /// timer `timer` makes when nothing runs and 10 ms after the round's
    /// end when one runs. A later delayed request moves no due.
    pub(super) fn ask_pump(&mut self, asks: Urgency, timer: impl FnOnce() -> Due) {
        let (by, unsorted) = self.asked(asks, timer);
        self.pump = Pump::Asked { by, unsorted };
    }

    /// When the pump runs once `asks` asked for it, and the unsorted events,
    /// taken from the pump, which is left idle for the caller to set.
    fn asked(&mut self, asks: Urgency, timer: impl FnOnce() -> Due) -> (By, Unsorted) {
        let runs = self.round_runs();
        match std::mem::replace(&mut self.pump, Pump::Idle) {
            Pump::Idle => {
                let by = match asks {
                    Urgency::Now => By::Now {
                        since: self.stamp(),
                    },
                    Urgency::Delayed if runs => By::AfterRound,
                    Urgency::Delayed => By::At(timer()),
                };
                (by, Unsorted::Empty)
            }
            Pump::Asked { by, unsorted } => {
                let by = match (asks, by) {
                    (Urgency::Now, now @ By::Now { .. }) => now,
                    (Urgency::Now, By::At(_) | By::AfterRound | By::Pumping) => By::Now {
                        since: self.stamp(),
                    },
                    // A request during the pump runs another after it, as
                    // NVDA's `Notify` clears its request first (`core.py`
                    // 1003 to 1006).
                    (Urgency::Delayed, By::Pumping) => By::AfterRound,
                    (Urgency::Delayed, by @ (By::Now { .. } | By::At(_) | By::AfterRound)) => by,
                };
                (by, unsorted)
            }
        }
    }

    /// The timer `by` of a delayed pump fired: it is due now.
    pub(super) fn pump_due(&mut self, by: TimerNumber) {
        let since = self.stamp();
        if let Pump::Asked { by: due, .. } = &mut self.pump
            && let By::At(timer) = due
            && timer.timer() == by
        {
            *due = By::Now { since };
        }
    }

    /// The round has run out, with nothing running: a pump asked after it
    /// starts its 10 ms now, by the timer `timer` makes; whether a pump is
    /// due now, ahead of the ready direct job ordered `direct`, if any.
    pub(super) fn round_ended(
        &mut self,
        direct: Option<Order>,
        timer: impl FnOnce() -> Due,
    ) -> bool {
        match &mut self.pump {
            Pump::Asked { by, .. } => match by {
                By::AfterRound => {
                    *by = By::At(timer());
                    false
                }
                By::Now { since } => direct.is_none_or(|direct| *since < direct),
                By::At(_) | By::Pumping => false,
            },
            Pump::Idle => false,
        }
    }

    /// Starts the pump due now: the round becomes the pump job's when
    /// MSAA events wait unsorted, which it then drains, and opens on what
    /// waits otherwise; whether the pump job is to start.
    pub(super) fn start_pump(&mut self) -> bool {
        match std::mem::take(&mut self.pump) {
            Pump::Asked {
                unsorted: unsorted @ Unsorted::Heard { .. },
                ..
            } => {
                self.pump = Pump::Asked {
                    by: By::Pumping,
                    unsorted,
                };
                self.round = Round::Pumping;
                true
            }
            Pump::Asked {
                unsorted: Unsorted::Empty,
                ..
            }
            | Pump::Idle => {
                self.round = Round::Open { last: self.last };
                false
            }
        }
    }

    /// The pump job ended: its round opens on what it queued and what
    /// joined while it ran.
    pub(super) fn pump_ended(&mut self) {
        if self.round == Round::Pumping && self.front.is_none() {
            self.round = Round::Open { last: self.last };
        }
    }

    /// Adds `heard`, an MSAA tell of the listener `of`, to the unsorted
    /// events, asking for the pump `asks` says first, as NVDA's callback
    /// adds it to the limiter and then asks (`internalWinEventHandler.py`
    /// 164 to 193): a foreground sets #3831's deferral on its window.
    pub(super) fn add_unsorted(
        &mut self,
        (of, heard): (PeerGeneration, Heard),
        asks: Urgency,
        timer: impl FnOnce() -> Due,
    ) -> Added {
        let (by, unsorted) = self.asked(asks, timer);
        let (of, mut limiter, mut defer) = match unsorted {
            Unsorted::Empty => (of, Limiter::default(), Defer::None),
            Unsorted::Heard { of, limiter, defer } => (of, limiter, defer),
        };
        if heard.tell.kind == EventKind::Foreground {
            defer = Defer::Until {
                window: heard.ids.window,
                tries: super::pump::DeferTries::Never,
            };
        }
        let added = limiter.add(heard);
        let unsorted = Unsorted::Heard { of, limiter, defer };
        self.pump = Pump::Asked { by, unsorted };
        added
    }

    /// What a drain does first about #3831's deferral.
    pub(super) const fn deferral(&self) -> Deferral {
        match &self.pump {
            Pump::Asked {
                unsorted: Unsorted::Heard { defer, .. },
                ..
            } => defer.deferral(),
            Pump::Asked { .. } | Pump::Idle => Deferral::Take,
        }
    }

    /// The deferral judged with `front` in front ([`Defer::judged`]).
    pub(super) fn judge_defer(&mut self, front: Option<WindowHandle>) -> Deferral {
        match &mut self.pump {
            Pump::Asked {
                unsorted: Unsorted::Heard { defer, .. },
                ..
            } => defer.judged(front),
            Pump::Asked { .. } | Pump::Idle => Deferral::Take,
        }
    }

    /// The listener `of` ended: the unsorted events it told go, each by the
    /// trace it was heard on, so no record names an ended generation's.
    pub(super) fn drop_unsorted_of(&mut self, of: PeerGeneration) -> Vec<Cause> {
        let Pump::Asked { unsorted, .. } = &mut self.pump else {
            return Vec::new();
        };
        match unsorted {
            Unsorted::Heard {
                of: told, limiter, ..
            } if *told == of => {
                let causes = limiter.causes();
                *unsorted = Unsorted::Empty;
                causes
            }
            Unsorted::Heard { .. } | Unsorted::Empty => Vec::new(),
        }
    }

    /// Takes the unsorted events, leaving the pump's due as it was, or no
    /// request when the pump job took them.
    pub(super) fn take_unsorted(&mut self) -> Unsorted {
        match &mut self.pump {
            Pump::Idle => Unsorted::Empty,
            Pump::Asked { by, unsorted } => {
                let taken = std::mem::take(unsorted);
                if matches!(by, By::Pumping) {
                    self.pump = Pump::Idle;
                }
                taken
            }
        }
    }

    /// Drops the waiting results of `of`, whose ticket was dropped.
    pub(super) fn forget(&mut self, of: Awaited) {
        self.waiting.retain(|entry| entry.of != Some(of));
    }

    /// Drops the waiting jobs that one of kind `newer` replaces, none of them
    /// of the current round; the traces of those it dropped.
    pub(super) fn replace(&mut self, newer: &Kind) -> Vec<TraceNumber> {
        let round = self.round;
        let replaced = |entry: &Waiting| round.past(entry) && newer.replaces(&entry.kind);
        let dropped = self.waiting.iter().filter(|entry| replaced(entry));
        let traces = dropped.map(|entry| entry.cause.trace()).collect();
        self.waiting.retain(|entry| !replaced(entry));
        traces
    }

    /// What the waiting entries end a caret watch as. A command is named
    /// before a focus, as NVDA checks it first (`editableText.py`, 94 and
    /// 97).
    pub(super) fn ends_watch(&self) -> Option<AbortedBy> {
        let waiting = self.waiting.iter();
        waiting.filter_map(|entry| entry.kind.ends_watch()).min()
    }

    /// Whether an event of one of `kinds` waits, as NVDA's
    /// `isPendingEvents(name)` asks of its queue (`eventHandler.py` 77 to
    /// 87).
    pub(crate) fn events_waiting(&self, kinds: &[EventKind]) -> bool {
        let mut waiting = self.waiting.iter();
        waiting.any(|entry| matches!(entry.kind, Kind::Event(_, kind, _) if kinds.contains(&kind)))
    }

    /// Whether a desktop switch waits, the one entry the drain places at
    /// the front.
    pub(crate) fn switch_waits(&self) -> bool {
        let mut waiting = self.waiting.iter();
        waiting.any(|entry| entry.placed == Placed::Front)
    }

    /// Whether a focus waits: one queued, or the focus job paused while it
    /// runs its watch's items, as NVDA's queue holds the focus behind those
    /// changes.
    pub(crate) fn focus_waits(&self) -> bool {
        let queued = self.waiting.iter().any(|entry| entry.kind == Kind::Focus);
        queued || self.focus_pumps()
    }

    /// Whether a command's job waits in the line.
    pub(crate) fn command_waits(&self) -> bool {
        self.waiting.iter().any(|entry| entry.kind == Kind::Command)
    }

    /// Whether the focus job is paused in its pump, the only `Runs::Of`.
    fn focus_pumps(&self) -> bool {
        let mut paused = self.paused.iter();
        paused.any(|paused| matches!(paused.runs, Runs::Of { .. }))
    }

    /// Takes the first entry of the open round, or a desktop switch placed
    /// at the front, as a paused job's pause takes them. Only a pump begins
    /// a round.
    pub(super) fn next(&mut self) -> Option<Waiting> {
        let runs = self.paused.last().map_or(Runs::Round, |paused| paused.runs);
        let last = self.round.runs_to();
        let taken = |entry: &Waiting| runs.takes(entry, last);
        let next = self.waiting.iter().position(taken)?;
        self.waiting.remove(next)
    }

    /// Puts an entry at the front: one begun, or one polled that waits.
    pub(super) fn begin(&mut self, front: Front) {
        self.front = Some(front);
    }

    /// Takes the front out, to be polled, if its job can go on.
    pub(super) fn take_polled(&mut self) -> Option<Front> {
        let front = self.front.as_ref()?;
        let goes = matches!(front.turn.borrow().run.waits, Waits::Nothing { .. });
        if goes { self.front.take() } else { None }
    }

    /// Takes the front and every paused entry out, to be dropped with the
    /// records free as the reducer goes: each holds its job, which holds the
    /// records.
    pub(super) fn take_started(&mut self) -> Vec<Front> {
        let paused = std::mem::take(&mut self.paused).into_iter();
        let paused = paused.map(|paused| paused.front);
        self.front.take().into_iter().chain(paused).collect()
    }

    /// Pauses `front`, polled, to run what its pause runs: for
    /// [`Pause::Round`], what waits now and nothing that arrives later,
    /// which is a round; for [`Pause::Of`], the waiting results of its watch
    /// that arrived before now, and nothing else, the round widened to reach
    /// them and set back as the job resumes. Nothing arrives between its
    /// pause call and the end of its poll, as the job awaits its pause at
    /// once.
    pub(super) fn hold(&mut self, front: Front, resume: Resume, pause: Pause, now: Time) {
        let runs = match pause {
            Pause::Round => Runs::Round,
            Pause::Of(of) => Runs::Of {
                of: of.of(),
                // A job runs, so the round is open.
                before: self.round.runs_to().unwrap_or(self.last),
            },
        };
        self.round = Round::Open { last: self.last };
        self.paused.push(Paused {
            front,
            resume,
            runs,
            since: now,
        });
    }

    /// Brings the last paused job back to the front at the step of `now`
    /// once none of what it waits for is queued, counting the time it was
    /// paused in its figures; whether it did, and the stamps out of order
    /// that spoiled its figures, if they did. A job paused inside a pump
    /// began a later round, which held what the outer one waits for too.
    pub(super) fn resume(&mut self, now: Time) -> (bool, Option<(TraceNumber, Backwards)>) {
        let Some(runs) = self.paused.last().map(|paused| paused.runs) else {
            return (false, None);
        };
        let last = self.round.runs_to();
        if self.waiting.iter().any(|entry| runs.takes(entry, last)) {
            return (false, None);
        }
        let Some(paused) = self.paused.pop() else {
            return (false, None);
        };
        if let Runs::Of { before, .. } = paused.runs {
            self.round = Round::Open { last: before };
        }
        let spoiled = {
            let mut turn = paused.front.turn.borrow_mut();
            let counted = turn.count(|asks| {
                let ran = now.since(paused.since)?;
                asks.running_others_us = asks.running_others_us.saturating_add(ran);
                Ok(())
            });
            counted
                .err()
                .map(|backwards| (turn.cause.trace(), backwards))
        };
        // The job waits at its pause, holding the receiver.
        let _ = paused.resume.0.send(());
        self.front = Some(paused.front);
        (true, spoiled)
    }

    /// What the world-change check judges the front job's reads by: Core
    /// without the waiting line, which a pump exists to run.
    #[cfg(feature = "sim")]
    pub(super) const fn line(&mut self) -> &mut VecDeque<Waiting> {
        &mut self.waiting
    }

    /// How many entries wait, the ready direct jobs among them.
    pub(crate) fn len(&self) -> usize {
        self.waiting.len().saturating_add(self.ready_direct())
    }

    /// The entry at the front between polls, which waits for something
    /// outside: what reaches Core from outside may come with none.
    pub(super) const fn front(&self) -> Option<&Front> {
        self.front.as_ref()
    }

    /// Where the paused jobs wait, the first to resume first.
    pub(super) fn paused(&self) -> Vec<WaitPoint> {
        let paused = self.paused.iter().rev();
        paused.filter_map(|paused| paused.front.point()).collect()
    }

    /// Every entry, the front first, then the paused jobs, the first to
    /// resume first, then those waiting: each one's job, and where a job
    /// started waits.
    pub(super) fn entries(&self) -> Vec<(&'static str, Option<WaitPoint>)> {
        let started = self
            .front
            .iter()
            .chain(self.paused.iter().rev().map(|paused| &paused.front));
        let started = started
            .filter_map(Front::point)
            .map(|point| (point.job(), Some(point)));
        let waiting = self
            .waiting
            .iter()
            .map(|waiting| (waiting.job.name(), None));
        started.chain(waiting).collect()
    }

    /// Puts `job` in the direct table, until `due`.
    pub(super) fn run_ahead(&mut self, due: Due, job: Job) {
        self.direct.push(Direct::Timed { due, job });
    }

    /// The time of the direct job of timer `by` came at the step of `now`,
    /// which began its trace, `cause`: it is ready, behind those ready
    /// before it.
    pub(super) fn direct_due(&mut self, by: TimerNumber, cause: Cause, now: Time) {
        let order = self.stamp();
        let at = self.direct.iter().position(|direct| match direct {
            Direct::Timed { due, .. } => due.timer() == by,
            Direct::Ready { .. } => false,
        });
        // Its timer leaves the table only with it.
        let Some(Direct::Timed { job, .. }) = at.map(|at| self.direct.remove(at)) else {
            return;
        };
        self.direct.push(Direct::Ready {
            job,
            cause,
            ready: now,
            order,
        });
    }

    /// Takes the first ready direct job, as an entry to be begun: the
    /// runner's at a point where no job runs, and the drain's.
    pub(super) fn take_ready_direct(&mut self) -> Option<Waiting> {
        let at = self
            .direct
            .iter()
            .position(|direct| matches!(direct, Direct::Ready { .. }))?;
        let Direct::Ready {
            job, cause, ready, ..
        } = self.direct.remove(at)
        else {
            return None;
        };
        self.last = EntryId(self.last.0.saturating_add(1));
        Some(Waiting {
            id: self.last,
            kind: Kind::Other,
            latest_key: self.newest_key,
            key: None,
            of: None,
            job,
            cause,
            joined: ready,
            placed: Placed::Back,
        })
    }

    /// Whether a ready direct job runs next: one is ready, and no pump
    /// asked for before it is due with nothing left to run before it.
    pub(super) fn direct_first(&self) -> bool {
        let Some(direct) = self.ready_direct_order() else {
            return false;
        };
        let runs = self.paused.last().map_or(Runs::Round, |paused| paused.runs);
        let last = self.round.runs_to();
        let runnable = self.waiting.iter().any(|entry| runs.takes(entry, last));
        let pump_first = matches!(
            self.pump,
            Pump::Asked { by: By::Now { since }, .. } if since < direct
        );
        !(self.paused.is_empty() && !runnable && pump_first)
    }

    /// The pump job's entry, `job`, on the trace of `cause`.
    pub(super) fn pump_entry(&mut self, job: Job, cause: Cause, now: Time) -> Waiting {
        self.last = EntryId(self.last.0.saturating_add(1));
        Waiting {
            id: self.last,
            kind: Kind::Other,
            latest_key: self.newest_key,
            key: None,
            of: None,
            job,
            cause,
            joined: now,
            placed: Placed::Back,
        }
    }

    /// Whether a job is paused.
    pub(super) fn any_paused(&self) -> bool {
        !self.paused.is_empty()
    }

    /// The order of the first ready direct job, if one is ready.
    pub(super) fn ready_direct_order(&self) -> Option<Order> {
        self.direct.iter().find_map(|direct| match direct {
            Direct::Ready { order, .. } => Some(*order),
            Direct::Timed { .. } => None,
        })
    }

    /// How many direct jobs are ready.
    fn ready_direct(&self) -> usize {
        let direct = self.direct.iter();
        direct
            .filter(|direct| matches!(direct, Direct::Ready { .. }))
            .count()
    }

    /// A key was pressed: what arrives from now on is fenced by it.
    pub(super) fn pressed(&mut self, key: KeySeq) {
        self.newest_key = self.newest_key.max(key);
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use verbatim_model::cause::{Began, TraceNumber};
    use verbatim_model::peer::Time;

    use super::{Queue, TRACE_BOUND};

    /// The trace at the bound, where Core's numbers would meet the
    /// earcons' ids, is a defect; the one before it is not.
    #[test]
    fn the_trace_at_the_bound_is_said_and_no_other() {
        for (last, bound) in [(TRACE_BOUND - 2, false), (TRACE_BOUND - 1, true)] {
            let mut queue = Queue::default();
            let last = NonZeroU64::new(last).expect("past the first");
            queue.last_trace = Some(TraceNumber::fixture(last));
            let (cause, at_bound) = queue.begin_trace(Began::Core(Time(1)), Time(1));
            assert_eq!(cause.trace().get(), last.get() + 1);
            assert_eq!(at_bound, bound, "{last}");
        }
    }
}
