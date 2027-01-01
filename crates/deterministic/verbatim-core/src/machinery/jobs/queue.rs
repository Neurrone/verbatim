//! Core's list of its own work: what a job is as it waits and as it runs, and
//! what Core asks of those that wait. Which runs next is [`verbatim_jobs`]'. Its
//! records, [`Queue`], are in Core, and the jobs themselves, [`Jobs`], in the
//! reducer's `Shared` (ADR 0007, "The rewrite", "How a feature's control flow is
//! written"). Core's records change only in a job at the front.

mod run;
mod turn;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use verbatim_model::{KeySeq, Origin, TraceId, TraceIds};
use verbatim_protocol::cause::{Began, Cause, SeenKey};
use verbatim_protocol::peer::{PeerGeneration, Time};

use super::tickets::{Awaited, Due};
use crate::core::NotSend;
use crate::features::Job;
use crate::machinery::commands_and_events::job_kinds::Kind;
use crate::machinery::commands_and_events::msaa_events::internal_win_event_handler::{
    Deferral, InFront,
};
use crate::machinery::commands_and_events::pump::Unsorted;
use crate::machinery::focus::last_queued_focus::LastQueuedFocus;
use crate::machinery::processes::windows_in_use::InUse;
use crate::machinery::reducer::Busy;
use verbatim_jobs::{EntryId, TimerNumber};

pub(crate) use run::{Ahead, Arrival, Awaiting, Outside, Task, Waiting};
pub use run::{Entry, Running, WaitPoint};
pub(in crate::machinery) use turn::ReadsTold;
pub(crate) use turn::{Front, SharedTurn, Turn};

/// A job of [`Cx::run_ahead_after`](crate::machinery::cx::Cx::run_ahead_after), NVDA's
/// `wx.CallLater`, before it is ready. Its one variant is named in the saved
/// form.
#[derive(Debug, Serialize, Deserialize)]
enum Direct {
    /// Before its time, which `due` holds, put there by the trace `asked`.
    Timed { due: Due, job: Job, asked: TraceId },
}

/// The queue's records: which entries run next and when a pump is due, with
/// what Core knows of arrivals. Its jobs are [`Jobs`].
#[derive(Debug)]
pub struct Queue {
    /// Which entries run next, and the pump with the MSAA events it will sort.
    pub(in crate::machinery) order: verbatim_jobs::Queue<Unsorted, Due>,
    /// The ids of the traces Core begins
    /// (ADR 0011, "Logging and latency").
    traces: TraceIds,
    /// NVDA's last queued focus.
    pub(in crate::machinery) last_focus: LastQueuedFocus,
    /// The direct jobs whose time has not come.
    direct: Vec<Direct>,
    /// The newest press Core took, by its number; none before the first.
    newest_press: Option<(KeySeq, Time)>,
    _not_send: NotSend,
}

/// The saved form of a [`Queue`], what it holds of the order of work beside
/// Core's own: each part is borrowed as it is saved and owned as it is restored.
#[derive(Serialize, Deserialize)]
struct Form<Traces, Round, Pump, Order, Focus, Directs> {
    last: EntryId,
    traces: Traces,
    round: Round,
    pump: Pump,
    order: Order,
    last_focus: Focus,
    direct: Directs,
    newest_press: Option<(KeySeq, Time)>,
    _not_send: NotSend,
}

impl Serialize for Queue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (last, round, pump, order) = self.order.parts();
        let form = Form {
            last,
            traces: &self.traces,
            round,
            pump,
            order,
            last_focus: &self.last_focus,
            direct: &self.direct,
            newest_press: self.newest_press,
            _not_send: NotSend::default(),
        };
        form.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Queue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let form = Form::deserialize(deserializer)?;
        Ok(Self {
            order: verbatim_jobs::Queue::from_parts(form.last, form.round, form.pump, form.order),
            traces: form.traces,
            last_focus: form.last_focus,
            direct: form.direct,
            newest_press: form.newest_press,
            _not_send: NotSend::default(),
        })
    }
}

/// The queue's jobs, beside Core's records, which they hold while they run:
/// the waiting entries, the one at the front and those paused under it. What
/// Core asks of them stands below, each a question that looks into what they
/// are.
pub(crate) type Jobs = verbatim_jobs::Jobs<Waiting, Ahead, Front, Outside>;

impl Queue {
    /// An empty queue, the traces it begins of `origin`.
    pub(crate) fn new(origin: Origin) -> Self {
        Self {
            order: verbatim_jobs::Queue::default(),
            traces: TraceIds::new(origin),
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
        self.order.unsorted()?.oldest()
    }

    /// What a drain does first about #3831's deferral.
    pub(in crate::machinery) fn deferral(&self) -> Deferral {
        let unsorted = self.order.unsorted();
        unsorted.map_or(Deferral::Take, Unsorted::deferral)
    }

    /// The deferral judged with `front` in front ([`Unsorted::judge_defer`]).
    pub(in crate::machinery) fn judge_defer(&mut self, front: InFront) -> Deferral {
        let unsorted = self.order.unsorted_mut();
        unsorted.map_or(Deferral::Take, |unsorted| unsorted.judge_defer(front))
    }

    /// The listener `of` ended: the unsorted events it told go, each by the
    /// trace it was heard on, so no record names an ended generation's.
    pub(in crate::machinery) fn drop_unsorted_of(&mut self, of: PeerGeneration) -> Vec<Cause> {
        let gone = self.order.drop_unsorted(|unsorted| unsorted.is_of(of));
        gone.map_or_else(Vec::new, |gone| gone.causes())
    }

    /// Puts `job` in the direct table, until `due`, for the job of trace
    /// `asked`.
    pub(in crate::machinery) fn run_ahead(&mut self, due: Due, job: Job, asked: TraceId) {
        self.direct.push(Direct::Timed { due, job, asked });
    }

    /// Takes the direct job of timer `by`, whose time came, with the trace that
    /// put it in the table.
    pub(in crate::machinery) fn take_direct(&mut self, by: TimerNumber) -> Option<(Job, TraceId)> {
        let of = |Direct::Timed { due, .. }: &Direct| due.timer() == by;
        let at = self.direct.iter().position(of)?;
        let Direct::Timed { job, asked, .. } = self.direct.remove(at);
        Some((job, asked))
    }

    /// Key `key` was pressed at `at`: what arrives from now on is fenced by
    /// it, and what is said from now on is timed from it.
    pub(in crate::machinery) fn pressed(&mut self, key: KeySeq, at: Time) {
        if key >= self.newest_key() {
            self.newest_press = Some((key, at));
        }
    }

    /// The newest key press Core took, which what arrives now is fenced by.
    pub(crate) fn newest_key(&self) -> KeySeq {
        self.newest_press.map_or(KeySeq::NONE_YET, |(key, _)| key)
    }

    /// The same press, as the latency line has it.
    pub(in crate::machinery) fn last_key(&self) -> SeenKey {
        self.newest_press
            .map_or(SeenKey::NoneYet, |(_, at)| SeenKey::Pressed(at))
    }

    /// `arrival` as it waits, from the step of `joined`.
    pub(in crate::machinery) fn waiting(&self, arrival: Arrival, joined: Time) -> Waiting {
        Waiting {
            latest_key: self.newest_key(),
            arrival,
            joined,
        }
    }
}

/// Queues `waiting` in `jobs`, and drops the waiting jobs that it replaces
/// ([`Kind::stands`]); the traces of those it dropped. Either way it is the
/// newer job, with the newest key, so a key pressed between the two does not cut
/// what it says.
pub(in crate::machinery) fn join(
    jobs: &mut Jobs,
    queue: &mut Queue,
    waiting: Waiting,
) -> Vec<TraceId> {
    let kind = waiting.arrival.kind.clone();
    // What waits is not looked through for a kind that merges with nothing.
    if !kind.merges() {
        jobs.join(&mut queue.order, waiting);
        return Vec::new();
    }
    let replaces = |older: &Waiting| kind.replaces(&older.arrival.kind);
    let replaced = jobs.join_over(&mut queue.order, waiting, kind.stands(), replaces);
    let replaced = replaced.into_iter();
    replaced.map(|older| older.arrival.cause.trace()).collect()
}

/// Whether the job of an event that `asked` accepts waits, for
/// [`Cx::event_waits`](crate::machinery::cx::Cx::event_waits), which asks it.
pub(in crate::machinery) fn event_waits(
    jobs: &Jobs,
    asked: impl Fn(&crate::machinery::commands_and_events::events::Job) -> bool,
) -> bool {
    jobs.waiting()
        .any(|waiting| matches!(&waiting.arrival.job, Job::Event(job) if asked(job)))
}

/// Whether a desktop switch waits, the one entry the drain places at
/// the front.
pub(crate) fn switch_waits(jobs: &Jobs) -> bool {
    jobs.first_waits()
}

/// Whether a focus waits: one queued, or the focus job paused while it
/// runs its watch's items, as NVDA's queue holds the focus behind those
/// changes, the one job that pauses for some of what waits alone. A desktop
/// switch counts, since it is queued as a focus.
pub(crate) fn focus_waits(jobs: &Jobs) -> bool {
    jobs.waiting()
        .any(|waiting| waiting.arrival.kind == Kind::Focus)
        || jobs.paused_for_some()
}

/// Whether a command's job waits, NVDA's `isScriptWaiting`.
pub(crate) fn command_waits(jobs: &Jobs) -> bool {
    jobs.waiting()
        .any(|waiting| waiting.arrival.kind == Kind::Command)
}

/// Whether a focus or a foreground that Core took after the event of `read`,
/// told of a window that `in_use` holds, waits: heard and not sorted yet in
/// `queue`, or queued. One that would be refused at its turn counts too.
/// Entries are numbered as they join, which an older event can do later, so
/// their numbers do not say which is newer.
pub(in crate::machinery) fn newer_focus_waits(
    jobs: &Jobs,
    queue: &Queue,
    read: Cause,
    in_use: &InUse,
) -> bool {
    let unsorted = queue.order.unsorted();
    let queued = |waiting: &Waiting| {
        waiting.arrival.cause.stepped() > read.stepped()
            && matches!(&waiting.arrival.job, Job::Focus(job)
                if job.told_in().is_some_and(|window| in_use.holds(&window)))
    };
    unsorted.is_some_and(|unsorted| unsorted.focus_after(read, in_use))
        || jobs.waiting().any(queued)
}

/// The request whose answer the front waits for.
pub(in crate::machinery) fn request_awaited(
    jobs: &Jobs,
) -> Option<verbatim_protocol::peer::RequestNumber> {
    jobs.awaited().and_then(|(on, _)| on.request())
}

/// Drops the waiting results of `of`, whose ticket was dropped.
pub(in crate::machinery) fn forget(jobs: &mut Jobs, of: Awaited) {
    jobs.forget(|waiting| waiting.arrival.awaits.is_result_of(of));
}

/// How many entries wait, the ready direct jobs among them.
pub(crate) fn len(jobs: &Jobs) -> usize {
    let waiting = jobs.waiting().count();
    waiting.saturating_add(jobs.ahead().count())
}

/// Every entry, the front first, then the paused jobs, the first to
/// resume first, then those waiting: each one's job, and where a job
/// started waits.
pub(in crate::machinery) fn entries(jobs: &Jobs) -> Vec<(&'static str, Option<WaitPoint>)> {
    let started = jobs.front().into_iter().chain(jobs.paused());
    let started = started
        .filter_map(Front::point)
        .map(|point| (point.job(), Some(point)));
    let waiting = jobs.waiting();
    let waiting = waiting.map(|waiting| (waiting.arrival.job.name(), None));
    started.chain(waiting).collect()
}

/// What of the jobs is under way: each paused, the one at the front, and each
/// waiting, a ready direct job among them.
pub(in crate::machinery) fn under_way(jobs: &Jobs) -> Vec<Busy> {
    let paused = jobs.paused().map(|_| Busy::Paused);
    let front = jobs.front().into_iter().map(|_| Busy::Running);
    let ahead = jobs.ahead().map(|_| Busy::Queued);
    let waiting = jobs.waiting().map(|_| Busy::Queued);
    paused.chain(front).chain(ahead).chain(waiting).collect()
}
