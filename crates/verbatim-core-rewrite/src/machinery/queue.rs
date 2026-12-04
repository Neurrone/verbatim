//! Core's one queue: the waiting entries, the one at the front, and the
//! jobs paused under it (`docs/design/rewrite/design.md`, "Core's queue and
//! its async rules"). Core's records change only in a job at the front.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::mpsc::Sender;

use verbatim_model::KeySeq;
use verbatim_model::peer::{RequestNumber, Time};

use super::cx::{Cx, Worked};
use super::keys::HeldKey;
use super::tickets::Wake;
use crate::core::NotSend;
use crate::features::{Job, Stage};

/// How a job ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It did what it does.
    Done,
}

/// An entry's number, counted up as entries arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) struct EntryId(u64);

/// Where an entry stands in the waiting line: behind every one that arrived
/// before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// When it arrived.
    pub(super) arrived: Time,
}

/// What becomes of an arriving entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// It joins the line.
    Join(Place),
    /// It is dropped, for this reason.
    Drop(&'static str),
}

/// What a job is to the jobs around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    /// A command, or a key that a script sending its own key has queued.
    Command,
    /// A focus that counts as pending.
    Focus,
    /// The mouse's move.
    MouseMove,
}

/// What a job does, as it arrives, to the queued jobs with its tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// It keeps them all.
    KeepAll,
    /// It replaces those that are not of the current round, taking its own
    /// place at the back of the line.
    SupersedeQueued,
}

/// A job's future, which may hold no fact of a record's.
pub type Running = Pin<Box<dyn Future<Output = Ended> + Send>>;

/// A kind of entry: its hooks, judged by the driver as things arrive, and
/// its job.
pub trait Entry: Sized {
    /// What it is to the jobs around it, read from it; `None` for a job
    /// that aborts and replaces none.
    fn tag(&self) -> Option<Tag> {
        None
    }

    /// What it does to the queued jobs with its tag.
    fn policy(&self) -> Policy {
        Policy::KeepAll
    }

    /// What becomes of it as it arrives, the jobs it replaces still queued.
    fn arrive(&self, queue: &QueueView<'_>) -> Arrival {
        Arrival::Join(queue.back())
    }

    /// Its job.
    fn run(self, cx: Cx) -> Running;
}

/// What a waiting entry runs.
#[derive(Debug)]
pub(crate) enum Work {
    /// A feature's job.
    Job(Job),
    /// A record's wake, which no hook sees.
    Wake(Wake),
}

/// An entry in the line.
#[derive(Debug)]
pub(crate) struct Waiting {
    pub(super) id: EntryId,
    pub(super) place: Place,
    pub(super) fence: KeySeq,
    /// Its press's, if the hook held it.
    pub(super) key: Option<HeldKey>,
    pub(super) work: Work,
}

/// The running job.
pub(crate) struct Run {
    pub(super) future: Running,
    pub(super) waits: Waits,
    /// When its blocking work or its chain of requests began, from which the
    /// chain's one due time is counted (ADR 0003). Another kind of wait ends
    /// the chain (Claude, 2026-12-04).
    pub(super) began: Option<Time>,
    #[cfg(feature = "sim")]
    pub(super) reads: super::reads::Reads,
}

/// What the running job awaits.
pub(super) enum Waits {
    /// Nothing: it can be polled.
    Nothing,
    /// The answer of this request.
    Answer(RequestNumber),
    /// Blocking work.
    Work(RequestNumber, Worked),
}

impl std::fmt::Debug for Run {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self.waits {
            Waits::Nothing => "Run",
            Waits::Answer(_) => "Run(awaits an answer)",
            Waits::Work(..) => "Run(awaits blocking work)",
        })
    }
}

/// The entry at the front, or one paused under it.
#[derive(Debug)]
pub(crate) struct Front {
    pub(super) fence: KeySeq,
    pub(super) key: Option<HeldKey>,
    pub(super) stage: Option<Stage>,
    pub(super) run: Run,
}

/// A job paused while what was pending runs.
#[derive(Debug)]
struct Paused {
    front: Front,
    resume: Resume,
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
    /// The line as `arrive` hooks and jobs see it at `now`.
    pub(crate) const fn view(&self, now: Time) -> QueueView<'_> {
        QueueView { queue: self, now }
    }

    fn entry(&mut self, work: Work, key: Option<HeldKey>, now: Time) -> Waiting {
        self.last = EntryId(self.last.0.saturating_add(1));
        Waiting {
            id: self.last,
            place: Place { arrived: now },
            fence: self.newest_key,
            key,
            work,
        }
    }

    /// Queues a wake behind every entry.
    pub(super) fn wake(&mut self, wake: Wake, now: Time) {
        let entry = self.entry(Work::Wake(wake), None, now);
        self.waiting.push_back(entry);
    }

    /// Queues `job` at `place`, with its press's key.
    pub(super) fn join(&mut self, job: Job, key: Option<HeldKey>, place: Place) {
        let entry = self.entry(Work::Job(job), key, place.arrived);
        self.waiting.push_back(entry);
    }

    /// Drops the queued jobs with this tag that are not of the current
    /// round; how many there were.
    pub(super) fn supersede(&mut self, tag: Tag) -> usize {
        let before = self.waiting.len();
        let round = self.round;
        self.waiting.retain(|entry| match &entry.work {
            Work::Job(job) => entry.id <= round || job.tag() != Some(tag),
            Work::Wake(_) => true,
        });
        before.saturating_sub(self.waiting.len())
    }

    /// Takes the first entry, the current round's alone under a paused job,
    /// beginning a round if it is past the current one.
    pub(super) fn next(&mut self) -> Option<Waiting> {
        let runs = |entry: &Waiting| self.paused.is_empty() || entry.id <= self.round;
        let next = self.waiting.iter().position(runs)?;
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

    /// Pauses the front, to run what waits now and nothing that arrives
    /// later, which is a round.
    pub(super) fn pause(&mut self, resume: Resume) {
        self.round = self.last;
        let paused = self.front.take().map(|front| Paused { front, resume });
        self.paused.extend(paused);
    }

    /// Brings the last paused job back to the front once none of the round
    /// is queued; whether it did. A job paused inside a pump began a later
    /// round, which held what the outer one waits for too.
    pub(super) fn resume(&mut self) -> bool {
        if self.waiting.iter().any(|entry| entry.id <= self.round) {
            return false;
        }
        let Some(paused) = self.paused.pop() else {
            return false;
        };
        // The job waits at its pause, holding the receiver.
        let _ = paused.resume.0.send(());
        self.front = Some(paused.front);
        true
    }

    /// What the simulator's check judges the front job's reads by: Core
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

    pub(super) fn paused_stages(&self) -> Vec<Option<Stage>> {
        self.paused
            .iter()
            .map(|paused| paused.front.stage)
            .collect()
    }

    /// A key was pressed: what arrives from now on is fenced by it.
    pub(super) fn pressed(&mut self, key: KeySeq) {
        self.newest_key = self.newest_key.max(key);
    }
}

/// The waiting line, as an entry's `arrive` and a job see it.
#[derive(Clone, Copy, Debug)]
pub struct QueueView<'a> {
    queue: &'a Queue,
    now: Time,
}

impl<'a> QueueView<'a> {
    /// The waiting entries, oldest first. Wakes are not among them.
    pub fn waiting(&self) -> impl DoubleEndedIterator<Item = (&'a Place, &'a Job)> + use<'a> {
        self.queue
            .waiting
            .iter()
            .filter_map(|entry| match &entry.work {
                Work::Job(job) => Some((&entry.place, job)),
                Work::Wake(_) => None,
            })
    }

    /// The place behind every waiting entry.
    #[must_use]
    pub const fn back(&self) -> Place {
        Place { arrived: self.now }
    }

    /// The stage the front entry waits at.
    #[must_use]
    pub fn front(&self) -> Option<Stage> {
        self.queue.front.as_ref().and_then(|front| front.stage)
    }

    /// Whether a job with this tag is queued.
    #[must_use]
    pub fn queued(&self, tag: Tag) -> bool {
        self.waiting().any(|(_, job)| job.tag() == Some(tag))
    }
}
