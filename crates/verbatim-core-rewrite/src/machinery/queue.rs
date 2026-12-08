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

use verbatim_model::KeySeq;
use verbatim_model::peer::{AbortedBy, RequestNumber, Time};

use super::cx::{Cx, Worked};
use super::failure::GaveUp;
use super::keys::HeldKey;
use super::kinds::Kind;
use super::tickets::Awaited;
use crate::core::NotSend;
use crate::features::Job;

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

/// A started entry's job, which its entry holds at the front or paused, so
/// that no entry is there without its job. The reducer polls it through a
/// second handle, outside Core's records, since the job uses them as it
/// runs; that handle is the last, so the job goes with the records free.
#[derive(Clone)]
pub(crate) struct Task(Rc<RefCell<Running>>);

impl Task {
    /// The task of `job`'s future.
    pub(super) fn new(running: Running) -> Self {
        Self(Rc::new(RefCell::new(running)))
    }

    /// Runs its job to its next wait or its end.
    pub(super) fn poll(&self, context: &mut Context<'_>) -> Poll<Result<(), GaveUp>> {
        self.0.borrow_mut().as_mut().poll(context)
    }

    /// Takes its job out, to be let go of before its entry ends, since what
    /// the job holds may use its entry; an ended job is left in its place.
    pub(super) fn end(&self) -> Running {
        let ended: Running = Box::pin(std::future::ready(Ok(())));
        std::mem::replace(&mut *self.0.borrow_mut(), ended)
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
    /// The answer of this request, which watches the caret: a command or a
    /// focus that waits ends it.
    CaretWatch { number: RequestNumber, began: Time },
    /// Blocking work.
    Work {
        number: RequestNumber,
        began: Time,
        deliver: Worked,
    },
}

impl Waits {
    /// What a job waits for once the request it awaited has its answer:
    /// nothing, its chain kept for its next request.
    pub(super) const fn answered(&self) -> Option<Self> {
        match *self {
            Self::Answer { began, .. } | Self::CaretWatch { began, .. } => {
                Some(Self::Nothing { chain: Some(began) })
            }
            Self::Nothing { .. } | Self::Work { .. } => None,
        }
    }

    /// Ends a polled job's chain, as it pauses: a job pauses only from its
    /// own poll, so no other wait is touched.
    pub(super) const fn end_chain(&mut self) {
        if let Self::Nothing { chain } = self {
            *chain = None;
        }
    }
}

impl std::fmt::Debug for Run {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self.waits {
            Waits::Nothing { .. } => "Run",
            Waits::Answer { .. } | Waits::CaretWatch { .. } => "Run(awaits an answer)",
            Waits::Work { .. } => "Run(awaits blocking work)",
        })
    }
}

/// The entry at the front, or one paused under it.
#[derive(Debug)]
pub(crate) struct Front {
    pub(super) latest_key: KeySeq,
    pub(super) key: Option<HeldKey>,
    pub(super) job: &'static str,
    /// Where it last waited, `None` until it has.
    pub(super) at: Option<&'static Location<'static>>,
    pub(super) run: Run,
    /// Its job.
    pub(super) task: Task,
}

impl Front {
    /// Where it waits, `None` until it has.
    pub(super) fn point(&self) -> Option<WaitPoint> {
        let job = self.job;
        self.at.map(|at| WaitPoint { job, at })
    }
}

/// A job paused while what was pending runs.
#[derive(Debug)]
struct Paused {
    front: Front,
    resume: Resume,
    runs: Runs,
}

/// What a paused job waits to run.
#[derive(Clone, Copy, Debug)]
enum Runs {
    /// Every entry of the round: `Cx::run_pending`.
    Round,
    /// Only the results of `of` in the round, in their order: the focus job's
    /// pump of its watch. `before` is the round it replaced, set back as the
    /// job resumes.
    Of { of: Awaited, before: EntryId },
}

impl Runs {
    /// Whether `entry` is one this pause runs, in the round `round`.
    fn takes(self, entry: &Waiting, round: EntryId) -> bool {
        match self {
            Self::Round => entry.id <= round,
            Self::Of { of, .. } => entry.id <= round && entry.of == Some(of),
        }
    }
}

/// Tells a paused job to go on.
#[derive(Debug)]
pub(super) struct Resume(pub(super) Sender<()>);

/// The queue and what it knows of arrivals.
#[derive(Debug, Default)]
pub struct Queue {
    last: EntryId,
    /// The last entry of the current round: what was queued when an entry
    /// past the round before it started, or when a job last paused. None of
    /// it is replaced, and a paused job waits for all of it.
    round: EntryId,
    waiting: VecDeque<Waiting>,
    front: Option<Front>,
    paused: Vec<Paused>,
    newest_key: KeySeq,
    _not_send: NotSend,
}

impl Queue {
    /// Queues `job` behind every entry, with its press's key and what it is a
    /// result of.
    pub(super) fn join(&mut self, kind: Kind, job: Job, key: Option<HeldKey>, of: Option<Awaited>) {
        self.last = EntryId(self.last.0.saturating_add(1));
        self.waiting.push_back(Waiting {
            id: self.last,
            kind,
            latest_key: self.newest_key,
            key,
            of,
            job,
        });
    }

    /// Drops the waiting results of `of`, whose ticket was dropped.
    pub(super) fn forget(&mut self, of: Awaited) {
        self.waiting.retain(|entry| entry.of != Some(of));
    }

    /// Drops the waiting jobs that one of kind `newer` replaces, none of them
    /// of the current round; how many there were.
    pub(super) fn replace(&mut self, newer: &Kind) -> usize {
        let before = self.waiting.len();
        let round = self.round;
        self.waiting
            .retain(|entry| entry.id <= round || !newer.replaces(&entry.kind));
        before.saturating_sub(self.waiting.len())
    }

    /// What the waiting entries end a caret watch as. A command is named
    /// before a focus, as NVDA checks it first (`editableText.py`, 94 and
    /// 97).
    pub(super) fn ends_watch(&self) -> Option<AbortedBy> {
        let waiting = self.waiting.iter();
        let waiting = waiting.filter_map(|entry| entry.kind.ends_watch());
        let pumping = self.focus_pumps().then_some(AbortedBy::Focus);
        waiting.chain(pumping).min()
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

    /// Takes the first entry, the current round's alone under a paused job,
    /// beginning a round if it is past the current one.
    pub(super) fn next(&mut self) -> Option<Waiting> {
        let runs = self.paused.last().map(|paused| paused.runs);
        let round = self.round;
        let taken = |entry: &Waiting| runs.is_none_or(|runs| runs.takes(entry, round));
        let next = self.waiting.iter().position(taken)?;
        let next = self.waiting.remove(next)?;
        if next.id > self.round {
            self.round = self.last;
        }
        Some(next)
    }

    /// Puts an entry at the front.
    pub(super) fn begin(&mut self, front: Front) {
        self.front = Some(front);
    }

    /// Ends the front.
    pub(super) fn end_front(&mut self) {
        self.front = None;
    }

    /// Takes the front and every paused entry out, to be dropped with the
    /// records free as the reducer goes: each holds its job, which holds the
    /// records.
    pub(super) fn take_started(&mut self) -> Vec<Front> {
        let paused = std::mem::take(&mut self.paused).into_iter();
        let paused = paused.map(|paused| paused.front);
        self.front.take().into_iter().chain(paused).collect()
    }

    /// Pauses the front, to run what waits now and nothing that arrives
    /// later, which is a round.
    pub(super) fn pause(&mut self, resume: Resume) {
        self.round = self.last;
        self.hold(resume, Runs::Round);
    }

    /// Pauses the front, to run the waiting results of `of` that arrived
    /// before now, and nothing else. The round widens to reach them, and is
    /// set back as the job resumes.
    pub(super) fn pause_for(&mut self, of: super::focus::WatchPump, resume: Resume) {
        let of = of.of();
        let before = self.round;
        self.round = self.last;
        self.hold(resume, Runs::Of { of, before });
    }

    fn hold(&mut self, resume: Resume, runs: Runs) {
        let paused = self.front.take().map(|front| Paused {
            front,
            resume,
            runs,
        });
        self.paused.extend(paused);
    }

    /// Brings the last paused job back to the front once none of what it
    /// waits for is queued; whether it did. A job paused inside a pump began
    /// a later round, which held what the outer one waits for too.
    pub(super) fn resume(&mut self) -> bool {
        let Some(runs) = self.paused.last().map(|paused| paused.runs) else {
            return false;
        };
        let round = self.round;
        if self.waiting.iter().any(|entry| runs.takes(entry, round)) {
            return false;
        }
        let Some(paused) = self.paused.pop() else {
            return false;
        };
        if let Runs::Of { before, .. } = paused.runs {
            self.round = before;
        }
        // The job waits at its pause, holding the receiver.
        let _ = paused.resume.0.send(());
        self.front = Some(paused.front);
        true
    }

    /// What the world-change check judges the front job's reads by: Core
    /// without the waiting line, which a pump exists to run.
    #[cfg(feature = "sim")]
    pub(super) const fn line(&mut self) -> &mut VecDeque<Waiting> {
        &mut self.waiting
    }

    /// How many entries wait.
    pub(super) fn len(&self) -> usize {
        self.waiting.len()
    }

    /// The number of the running job's key, if the hook held it.
    pub(crate) fn key(&self) -> Option<KeySeq> {
        let front = self.front.as_ref()?;
        front.key.as_ref().map(HeldKey::number)
    }

    pub(super) const fn front(&self) -> Option<&Front> {
        self.front.as_ref()
    }

    pub(super) const fn front_mut(&mut self) -> Option<&mut Front> {
        self.front.as_mut()
    }

    /// Where the paused jobs wait, the first to resume first.
    pub(super) fn paused(&self) -> Vec<WaitPoint> {
        let paused = self.paused.iter().rev();
        paused.filter_map(|paused| paused.front.point()).collect()
    }

    /// A key was pressed: what arrives from now on is fenced by it.
    pub(super) fn pressed(&mut self, key: KeySeq) {
        self.newest_key = self.newest_key.max(key);
    }
}
