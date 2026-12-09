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
            Self::Answer { began, .. } | Self::CaretWatch { began, .. } => {
                Some(Self::Nothing { chain: Some(began) })
            }
            Self::Nothing { .. } | Self::Work { .. } | Self::Paused { .. } => None,
        }
    }

    /// Takes the blocking work the job awaits, with its number, if `ends`
    /// says its number and when it began end it: the job then waits for
    /// nothing, and the caller hands the work's ending to what it gives.
    pub(super) fn take_work(
        &mut self,
        ends: impl Fn(RequestNumber, Time) -> bool,
    ) -> Option<(RequestNumber, Worked)> {
        match std::mem::replace(self, Self::Nothing { chain: None }) {
            Self::Work {
                number,
                began,
                deliver,
            } if ends(number, began) => Some((number, deliver)),
            waits @ (Self::Work { .. }
            | Self::Nothing { .. }
            | Self::Answer { .. }
            | Self::CaretWatch { .. }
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
            Waits::Answer { .. } | Waits::CaretWatch { .. } => "Run(awaits an answer)",
            Waits::Work { .. } => "Run(awaits blocking work)",
            Waits::Paused { .. } => "Run(pauses)",
        })
    }
}

/// What a pause runs before its job goes on.
#[derive(Clone, Copy, Debug)]
pub(super) enum Pause {
    /// Every entry of the round: `Cx::run_pending`.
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
}

impl Turn {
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
    pub(super) fn hold(&mut self, front: Front, resume: Resume, pause: Pause) {
        let runs = match pause {
            Pause::Round => Runs::Round,
            Pause::Of(of) => Runs::Of {
                of: of.of(),
                before: self.round,
            },
        };
        self.round = self.last;
        self.paused.push(Paused {
            front,
            resume,
            runs,
        });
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

    /// A key was pressed: what arrives from now on is fenced by it.
    pub(super) fn pressed(&mut self, key: KeySeq) {
        self.newest_key = self.newest_key.max(key);
    }
}
