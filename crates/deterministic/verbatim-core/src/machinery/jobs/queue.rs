//! Core's one queue: its records, `Queue`, in Core, and its jobs,
//! `Jobs`, in the reducer's `Shared`: the waiting entries, the one at the
//! front, and the jobs paused under it (ADR 0007, "The rewrite", "How a feature's control flow is written"). Core's records change only in a job at the front.

mod run;
mod turn;

use std::collections::VecDeque;
use std::sync::mpsc::Sender;

use verbatim_model::{KeySeq, Origin, TraceId, TraceIds};
use verbatim_protocol::cause::{Began, Cause, SeenKey};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::{Backwards, PeerGeneration, Time};

use super::tickets::{Awaited, Due, TimerNumber};
use crate::core::NotSend;
use crate::features::Job;
use crate::machinery::commands_and_events::job_kinds::{Kind, Stands};
use crate::machinery::commands_and_events::msaa_events::internal_win_event_handler::{
    Defer, DeferTries, Deferral, InFront,
};
use crate::machinery::commands_and_events::msaa_events::ordered_win_event_limiter::{
    Added, Heard, Limiter,
};
use crate::machinery::commands_and_events::pump::{By, Order, Pump, Unsorted, Urgency};
use crate::machinery::reducer::{Busy, InUse};

use crate::machinery::focus::last_queued_focus::LastQueuedFocus;

use run::Round;
pub(crate) use run::{Arrival, Awaiting, EntryId, Placed, Task, Waiting};
pub use run::{Entry, Running, WaitPoint};
pub(in crate::machinery) use run::{Pause, Waits};
pub(in crate::machinery) use turn::ReadsTold;
pub(crate) use turn::{Front, SharedTurn, Turn};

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
    /// pump of its watch. `before` is the round it widened, set back as
    /// the job resumes.
    Of { of: Awaited, before: Round },
}

impl Runs {
    /// Whether `entry` is one this pause runs, the round running to `last`.
    fn takes(self, entry: &Waiting, last: Option<EntryId>) -> bool {
        let in_round = last.is_some_and(|last| entry.id <= last);
        match self {
            Self::Round => entry.placed == Placed::Front || in_round,
            Self::Of { of, .. } => {
                let result = entry.arrival.awaits.is_result_of(of);
                entry.placed == Placed::Back && in_round && result
            }
        }
    }
}

/// Tells a paused job to go on.
#[derive(Debug)]
pub(in crate::machinery) struct Resume(pub(super) Sender<()>);

/// A job of [`Cx::run_ahead_after`](crate::machinery::cx::Cx::run_ahead_after), NVDA's
/// `wx.CallLater`, in the direct table: it runs at its time, at the next
/// point where no job runs, ahead of the waiting entries.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Direct {
    /// Before its time, which `due` holds, put there by the trace `asked`.
    Timed { due: Due, job: Job, asked: TraceId },
    /// Its time came at the step of `ready`, which began its trace, in the
    /// order `order` among the inputs that ask for a pump.
    Ready {
        job: Job,
        cause: Cause,
        ready: Time,
        order: Order,
    },
}

/// The queue's records: what it knows of arrivals, the pump's request, the
/// round and the direct table. Its jobs are [`Jobs`].
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Queue {
    last: EntryId,
    /// The ids of the traces Core begins
    /// (ADR 0011, "Logging and latency").
    traces: TraceIds,
    /// The round: none of it is replaced, and a paused job waits for all
    /// of it.
    round: Round,
    /// The pump's request, with the MSAA events it will sort.
    pump: Pump,
    /// The order of the next input that asks for a pump or makes a direct
    /// job ready.
    order: Order,
    /// NVDA's last queued focus.
    pub(in crate::machinery) last_focus: LastQueuedFocus,
    /// The direct table, its ready jobs in the order their times came.
    direct: Vec<Direct>,
    /// The newest press Core took, by its number; none before the first.
    newest_press: Option<(KeySeq, Time)>,
    _not_send: NotSend,
}

/// The queue's jobs, beside Core's records, which they hold while they run:
/// the waiting entries, the one at the front and those paused under it.
#[derive(Debug, Default)]
pub(crate) struct Jobs {
    waiting: VecDeque<Waiting>,
    front: Option<Front>,
    paused: Vec<Paused>,
}

impl Queue {
    /// An empty queue, the traces it begins of `origin`.
    pub(crate) fn new(origin: Origin) -> Self {
        Self {
            last: EntryId::default(),
            traces: TraceIds::new(origin),
            round: Round::default(),
            pump: Pump::default(),
            order: Order::default(),
            last_focus: LastQueuedFocus::default(),
            direct: Vec::new(),
            newest_press: None,
            _not_send: NotSend::default(),
        }
    }

    /// NVDA's last queued focus.
    #[cfg(test)]
    pub(crate) const fn last_focus(&self) -> &LastQueuedFocus {
        &self.last_focus
    }

    /// Begins a trace, at the step of `now`, as `began` says: its cause.
    pub(in crate::machinery) fn begin_trace(&mut self, began: Began, now: Time) -> Cause {
        Cause::new(self.traces.next(), began, now)
    }

    /// What began the trace of the oldest event a pump will sort, `None`
    /// when none waits unsorted.
    pub(in crate::machinery) fn oldest_unsorted(&self) -> Option<Cause> {
        match &self.pump {
            Pump::Asked {
                unsorted: Unsorted::Heard { limiter, .. },
                ..
            } => limiter.oldest(),
            Pump::Asked { .. } | Pump::Idle => None,
        }
    }

    /// The next entry's id.
    fn next_id(&mut self) -> EntryId {
        self.last = EntryId(self.last.0.saturating_add(1));
        self.last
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
    /// end when one `runs` ([`Jobs::round_runs`]). A later delayed request
    /// moves no due.
    pub(in crate::machinery) fn ask_pump(
        &mut self,
        asks: Urgency,
        runs: bool,
        timer: impl FnOnce() -> Due,
    ) {
        let (by, unsorted) = self.asked(asks, runs, timer);
        self.pump = Pump::Asked { by, unsorted };
    }

    /// When the pump runs once `asks` asked for it, a round running as
    /// `runs` says, and the unsorted events, taken from the pump, which is
    /// left idle for the caller to set.
    fn asked(&mut self, asks: Urgency, runs: bool, timer: impl FnOnce() -> Due) -> (By, Unsorted) {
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
    pub(in crate::machinery) fn pump_due(&mut self, by: TimerNumber) {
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
    pub(in crate::machinery) fn round_ended(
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
    pub(in crate::machinery) fn start_pump(&mut self) -> bool {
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

    /// Adds `heard`, an MSAA tell of the listener `of`, to the unsorted
    /// events, asking for the pump `asks` says first, a round running as
    /// `runs` says, as NVDA's callback adds it to the limiter and then asks
    /// (`internalWinEventHandler.py` 164 to 193): a foreground sets #3831's
    /// deferral on its window.
    pub(in crate::machinery) fn add_unsorted(
        &mut self,
        (of, heard): (PeerGeneration, Heard),
        (asks, runs): (Urgency, bool),
        timer: impl FnOnce() -> Due,
    ) -> Added {
        let (by, unsorted) = self.asked(asks, runs, timer);
        let (of, mut limiter, mut defer) = match unsorted {
            Unsorted::Empty => (of, Limiter::default(), Defer::None),
            Unsorted::Heard { of, limiter, defer } => (of, limiter, defer),
        };
        if heard.tell().event.kind() == EventKind::Foreground {
            defer = Defer::Until {
                window: heard.tell().ids.window,
                tries: DeferTries::Never,
            };
        }
        let added = limiter.add(heard);
        let unsorted = Unsorted::Heard { of, limiter, defer };
        self.pump = Pump::Asked { by, unsorted };
        added
    }

    /// What a drain does first about #3831's deferral.
    pub(in crate::machinery) const fn deferral(&self) -> Deferral {
        match &self.pump {
            Pump::Asked {
                unsorted: Unsorted::Heard { defer, .. },
                ..
            } => defer.deferral(),
            Pump::Asked { .. } | Pump::Idle => Deferral::Take,
        }
    }

    /// The deferral judged with `front` in front ([`Defer::judged`]).
    pub(in crate::machinery) fn judge_defer(&mut self, front: InFront) -> Deferral {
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
    pub(in crate::machinery) fn drop_unsorted_of(&mut self, of: PeerGeneration) -> Vec<Cause> {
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
    pub(in crate::machinery) fn take_unsorted(&mut self) -> Unsorted {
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

    /// Puts `job` in the direct table, until `due`, for the job of trace
    /// `asked`.
    pub(in crate::machinery) fn run_ahead(&mut self, due: Due, job: Job, asked: TraceId) {
        self.direct.push(Direct::Timed { due, job, asked });
    }

    /// The time of the direct job of timer `by` came at the step of `now`,
    /// which began its trace, `cause`: it is ready, behind those ready
    /// before it. Gives the trace that put it in the table.
    pub(in crate::machinery) fn direct_due(
        &mut self,
        by: TimerNumber,
        cause: Cause,
        now: Time,
    ) -> Option<TraceId> {
        let order = self.stamp();
        let at = self.direct.iter().position(|direct| match direct {
            Direct::Timed { due, .. } => due.timer() == by,
            Direct::Ready { .. } => false,
        });
        // Its timer leaves the table only with it.
        let Some(Direct::Timed { job, asked, .. }) = at.map(|at| self.direct.remove(at)) else {
            return None;
        };
        self.direct.push(Direct::Ready {
            job,
            cause,
            ready: now,
            order,
        });
        Some(asked)
    }

    /// Takes the first ready direct job, as an entry to be begun: the
    /// runner's at a point where no job runs, and the drain's.
    pub(in crate::machinery) fn take_ready_direct(&mut self) -> Option<Waiting> {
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
        Some(Waiting {
            id: self.next_id(),
            latest_key: self.newest_key(),
            arrival: Arrival {
                kind: Kind::Other,
                job,
                awaits: Awaiting::Nothing,
                cause,
            },
            joined: ready,
            placed: Placed::Back,
        })
    }

    /// The pump job's entry, `job`, on the trace of `cause`.
    pub(in crate::machinery) fn pump_entry(
        &mut self,
        job: Job,
        cause: Cause,
        now: Time,
    ) -> Waiting {
        Waiting {
            id: self.next_id(),
            latest_key: self.newest_key(),
            arrival: Arrival {
                kind: Kind::Other,
                job,
                awaits: Awaiting::Nothing,
                cause,
            },
            joined: now,
            placed: Placed::Back,
        }
    }

    /// The order of the first ready direct job, if one is ready.
    pub(in crate::machinery) fn ready_direct_order(&self) -> Option<Order> {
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

    /// The last entry that joined.
    pub(in crate::machinery) const fn last(&self) -> EntryId {
        self.last
    }

    /// Key `key` was pressed at `at`: what arrives from now on is fenced by
    /// it, and what is said from now on is timed from it.
    pub(in crate::machinery) fn pressed(&mut self, key: KeySeq, at: Time) {
        if key >= self.newest_key() {
            self.newest_press = Some((key, at));
        }
    }

    /// The newest key press Core took, which what arrives now is fenced by.
    pub(in crate::machinery) fn newest_key(&self) -> KeySeq {
        self.newest_press.map_or(KeySeq::NONE_YET, |(key, _)| key)
    }

    /// The same press, as the latency line has it.
    pub(in crate::machinery) fn last_key(&self) -> SeenKey {
        self.newest_press
            .map_or(SeenKey::NoneYet, |(_, at)| SeenKey::Pressed(at))
    }
}

impl Jobs {
    /// Queues `arrival` at the step of `now`, and drops the waiting jobs that
    /// it replaces, none of them of `queue`'s current round; the traces of
    /// those it dropped. It stands behind every entry, or where the first it
    /// replaced stood ([`Kind::stands`]); either way it is the newer job, with
    /// the newest key, so a key pressed between the two does not cut what it
    /// says.
    pub(in crate::machinery) fn join(
        &mut self,
        queue: &mut Queue,
        arrival: Arrival,
        placed: Placed,
        now: Time,
    ) -> Vec<TraceId> {
        let round = queue.round;
        let kind = &arrival.kind;
        let replaced = |entry: &Waiting| round.past(entry) && kind.replaces(&entry.arrival.kind);
        // What waits is not looked through for a kind that merges with nothing,
        // and only once for an arrival that finds nothing to replace.
        let mut entries = self.waiting.iter().enumerate();
        let first = if kind.merges() {
            entries.find(|(_, entry)| replaced(entry))
        } else {
            None
        };
        let kept = match kind.stands() {
            Stands::InItsPlace => first.map(|(at, entry)| (at, entry.id)),
            Stands::Behind => None,
        };
        let mut traces = Vec::new();
        if first.is_some() {
            let dropped = self.waiting.iter().filter(|entry| replaced(entry));
            traces.extend(dropped.map(|entry| entry.arrival.cause.trace()));
            self.waiting.retain(|entry| !replaced(entry));
        }
        let waiting = Waiting {
            id: kept.map_or_else(|| queue.next_id(), |(_, id)| id),
            latest_key: queue.newest_key(),
            arrival,
            joined: now,
            placed,
        };
        // One that joins while nothing runs is claimed for the coming round,
        // as an idle queue began its round at once, so the pump's delay adds
        // no merging.
        if placed == Placed::Back && !self.round_runs(queue) {
            queue.round = Round::Claimed { last: queue.last };
        }
        match (kept, placed) {
            // Every entry before it stayed, so its place is the same.
            (Some((at, _)), _) => self.waiting.insert(at, waiting),
            (None, Placed::Front) => self.waiting.push_front(waiting),
            (None, Placed::Back) => self.waiting.push_back(waiting),
        }
        traces
    }

    /// Whether a round of `queue` runs: a job at the front or paused, the
    /// pump job's, or an entry of the open round waiting.
    pub(in crate::machinery) fn round_runs(&self, queue: &Queue) -> bool {
        let open = queue.round.runs_to();
        let waits = |last| self.waiting.iter().any(|entry: &Waiting| entry.id <= last);
        self.front.is_some()
            || !self.paused.is_empty()
            || queue.round == Round::Pumping
            || open.is_some_and(waits)
    }

    /// The pump job ended: its round opens on what it queued and what
    /// joined while it ran.
    pub(in crate::machinery) fn pump_ended(&self, queue: &mut Queue) {
        if queue.round == Round::Pumping && self.front.is_none() {
            queue.round = Round::Open { last: queue.last };
        }
    }

    /// Drops the waiting results of `of`, whose ticket was dropped.
    pub(in crate::machinery) fn forget(&mut self, of: Awaited) {
        self.waiting
            .retain(|entry| !entry.arrival.awaits.is_result_of(of));
    }

    /// Whether the job of an event that `asked` accepts waits, for
    /// [`Cx::event_waits`](crate::machinery::cx::Cx::event_waits), which asks it.
    pub(in crate::machinery) fn event_waits(
        &self,
        asked: impl Fn(&crate::machinery::commands_and_events::events::Job) -> bool,
    ) -> bool {
        let mut waiting = self.waiting.iter();
        waiting.any(|entry| matches!(&entry.arrival.job, Job::Event(job) if asked(job)))
    }

    /// Whether a desktop switch waits, the one entry the drain places at
    /// the front.
    pub(crate) fn switch_waits(&self) -> bool {
        let mut waiting = self.waiting.iter();
        waiting.any(|entry| entry.placed == Placed::Front)
    }

    /// Whether a focus waits: one queued, or the focus job paused while it
    /// runs its watch's items, as NVDA's queue holds the focus behind those
    /// changes. A desktop switch counts, since it is queued as a focus.
    pub(crate) fn focus_waits(&self) -> bool {
        let queued = self
            .waiting
            .iter()
            .any(|entry| entry.arrival.kind == Kind::Focus);
        queued || self.focus_pumps()
    }

    /// Whether a focus or a foreground that Core took after the event of `read`,
    /// told of a window that `in_use` holds, waits: heard and not sorted yet in
    /// `queue`, or queued. One that would be refused at its turn counts too.
    /// Entries are numbered as they join, which an older event can do later, so
    /// their numbers do not say which is newer.
    pub(in crate::machinery) fn newer_focus_waits(
        &self,
        queue: &Queue,
        read: Cause,
        in_use: &InUse,
    ) -> bool {
        let unsorted = match &queue.pump {
            Pump::Asked {
                unsorted: Unsorted::Heard { limiter, .. },
                ..
            } => limiter.focus_told_after(read.stepped(), |tell| in_use.holds_event(tell)),
            Pump::Asked { .. } | Pump::Idle => false,
        };
        let queued = |entry: &Waiting| {
            entry.arrival.cause.stepped() > read.stepped()
                && matches!(&entry.arrival.job, Job::Focus(job)
                    if job.told_in().is_some_and(|window| in_use.holds(&window)))
        };
        unsorted || self.waiting.iter().any(queued)
    }

    /// Whether a command's job waits, NVDA's `isScriptWaiting`.
    pub(crate) fn command_waits(&self) -> bool {
        self.waiting
            .iter()
            .any(|entry| entry.arrival.kind == Kind::Command)
    }

    /// Whether the focus job is paused in its pump, the only `Runs::Of`.
    fn focus_pumps(&self) -> bool {
        let mut paused = self.paused.iter();
        paused.any(|paused| matches!(paused.runs, Runs::Of { .. }))
    }

    /// Takes the first entry of `queue`'s open round, or a desktop switch
    /// placed at the front, as a paused job's pause takes them. Only a pump
    /// begins a round.
    pub(in crate::machinery) fn next(&mut self, queue: &Queue) -> Option<Waiting> {
        let runs = self.paused.last().map_or(Runs::Round, |paused| paused.runs);
        let last = queue.round.runs_to();
        let taken = |entry: &Waiting| runs.takes(entry, last);
        let next = self.waiting.iter().position(taken)?;
        self.waiting.remove(next)
    }

    /// Puts an entry at the front: one begun, or one polled that waits.
    pub(in crate::machinery) fn begin(&mut self, front: Front) {
        self.front = Some(front);
    }

    /// Takes the front out, to be polled, if its job can go on.
    pub(in crate::machinery) fn take_polled(&mut self) -> Option<Front> {
        let front = self.front.as_ref()?;
        let goes = matches!(front.turn.borrow().run.waits, Waits::Nothing { .. });
        if goes { self.front.take() } else { None }
    }

    /// Takes the front and every paused entry out, to be dropped with the
    /// records free as the reducer goes: each holds its job, which holds the
    /// records.
    pub(in crate::machinery) fn take_started(&mut self) -> Vec<Front> {
        let paused = std::mem::take(&mut self.paused).into_iter();
        let paused = paused.map(|paused| paused.front);
        self.front.take().into_iter().chain(paused).collect()
    }

    /// Pauses `front`, polled, to run what its pause runs: for
    /// [`Pause::Round`], what waits now and nothing that arrives later,
    /// which is a round of `queue`; for [`Pause::Of`], the waiting results
    /// of its watch that arrived before now, and nothing else, the round
    /// widened to reach them and set back as the job resumes. Nothing
    /// arrives between its pause call and the end of its poll, as the job
    /// awaits its pause at once.
    pub(in crate::machinery) fn hold(
        &mut self,
        queue: &mut Queue,
        (front, resume, pause): (Front, Resume, Pause),
        now: Time,
    ) {
        let runs = match pause {
            Pause::Round => Runs::Round,
            Pause::Of(of) => Runs::Of {
                of: of.of(),
                before: queue.round,
            },
        };
        queue.round = Round::Open { last: queue.last };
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
    /// began a later round of `queue`, which held what the outer one waits
    /// for too.
    pub(in crate::machinery) fn resume(
        &mut self,
        queue: &mut Queue,
        now: Time,
    ) -> (bool, Option<(TraceId, Backwards)>) {
        let Some(runs) = self.paused.last().map(|paused| paused.runs) else {
            return (false, None);
        };
        let last = queue.round.runs_to();
        if self.waiting.iter().any(|entry| runs.takes(entry, last)) {
            return (false, None);
        }
        let Some(paused) = self.paused.pop() else {
            return (false, None);
        };
        if let Runs::Of { before, .. } = paused.runs {
            queue.round = before;
        }
        let spoiled = {
            let mut turn = paused.front.turn.borrow_mut();
            let counted = turn.count(|asks| asks.ran_others(paused.since, now));
            counted.err().map(|backwards| (turn.trace(), backwards))
        };
        // The job waits at its pause, holding the receiver.
        let _ = paused.resume.0.send(());
        self.front = Some(paused.front);
        (true, spoiled)
    }

    /// How many entries wait, the ready direct jobs of `queue` among them.
    pub(crate) fn len(&self, queue: &Queue) -> usize {
        self.waiting.len().saturating_add(queue.ready_direct())
    }

    /// The entry at the front between polls, which waits for something
    /// outside: what reaches Core from outside may come with none.
    pub(in crate::machinery) const fn front(&self) -> Option<&Front> {
        self.front.as_ref()
    }

    /// Where the paused jobs wait, the first to resume first.
    pub(in crate::machinery) fn paused(&self) -> Vec<WaitPoint> {
        let paused = self.paused.iter().rev();
        paused.filter_map(|paused| paused.front.point()).collect()
    }

    /// Every entry, the front first, then the paused jobs, the first to
    /// resume first, then those waiting: each one's job, and where a job
    /// started waits.
    pub(in crate::machinery) fn entries(&self) -> Vec<(&'static str, Option<WaitPoint>)> {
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
            .map(|waiting| (waiting.arrival.job.name(), None));
        started.chain(waiting).collect()
    }

    /// Whether a ready direct job of `queue` runs next: one is ready, and no
    /// pump asked for before it is due with nothing left to run before it.
    pub(in crate::machinery) fn direct_first(&self, queue: &Queue) -> bool {
        let Some(direct) = queue.ready_direct_order() else {
            return false;
        };
        let runs = self.paused.last().map_or(Runs::Round, |paused| paused.runs);
        let last = queue.round.runs_to();
        let runnable = self.waiting.iter().any(|entry| runs.takes(entry, last));
        let pump_first = matches!(
            queue.pump,
            Pump::Asked { by: By::Now { since }, .. } if since < direct
        );
        !(self.paused.is_empty() && !runnable && pump_first)
    }

    /// What of its jobs is under way: each paused, the one at the front,
    /// and each waiting.
    pub(in crate::machinery) fn under_way(&self) -> Vec<Busy> {
        let paused = self.paused.iter().map(|_| Busy::Paused);
        let front = self.front.iter().map(|_| Busy::Running);
        let waiting = self.waiting.iter().map(|_| Busy::Queued);
        paused.chain(front).chain(waiting).collect()
    }

    /// Whether a job is paused.
    pub(in crate::machinery) fn any_paused(&self) -> bool {
        !self.paused.is_empty()
    }
}
