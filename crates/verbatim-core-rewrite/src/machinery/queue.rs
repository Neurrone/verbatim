//! Core's one queue: the waiting entries, the one at the front, and the
//! jobs paused under it (`docs/design/rewrite/design.md`, "Core's queue and
//! its async rules"). Core's records change only in a job at the front.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::mpsc::Sender;

use verbatim_model::peer::{EndCause, PeerGeneration, RequestNumber, Time};
use verbatim_model::request::NodeWindow;
use verbatim_model::{KeySeq, WindowHandle};
use verbatim_names_ids::NamesIds;

use super::cx::{Cx, Worked};
use super::ids::{EntryIds, NotSend};
use super::tickets::Wake;
use super::turn::EndCx;
use crate::features::{Job, Stage};

/// How a job ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It did what it does.
    Done,
}

/// An entry's number, counted up as entries arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EntryId(u64);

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
    /// It replaces this waiting entry, in its place.
    Merge(EntryId),
    /// It is dropped, for this reason.
    Drop(&'static str),
}

/// What becomes of a waiting entry as the foreground changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stay {
    /// It stays.
    Stay,
    /// It ends, for this reason.
    End(&'static str),
}

/// Why a waiting entry ended without running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndedWaiting {
    /// The foreground changed.
    Foreground(&'static str),
    /// It named an id of a peer's generation that ended.
    PeerEnded(PeerGeneration),
}

/// A job's future, which may hold no fact of a record's.
pub type Running = Pin<Box<dyn Future<Output = Ended> + Send>>;

/// A kind of entry: its hooks, judged by the driver as things arrive, and
/// its job.
pub trait Entry: Sized {
    /// What becomes of it as it arrives.
    fn arrive(&self, queue: &QueueView<'_>) -> Arrival {
        Arrival::Join(queue.back())
    }

    /// Whether it stays as `foreground` comes to the front.
    fn foreground_changed(&self, _foreground: &Foreground) -> Stay {
        Stay::Stay
    }

    /// What its ending without running does.
    fn ended_waiting(self, _why: EndedWaiting, _cx: &mut EndCx<'_>) {}

    /// Its job.
    fn run(self, cx: Cx) -> Running;
}

/// The newest foreground window told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foreground {
    /// The window.
    pub(super) window: WindowHandle,
    /// Its owners, nearest first.
    pub(super) owners: Vec<WindowHandle>,
}

impl Foreground {
    /// Whether a window lies in the foreground window's tree or its owner
    /// chain's.
    #[must_use]
    pub fn holds(&self, window: &NodeWindow) -> bool {
        self.window == window.top_level || self.owners.contains(&window.top_level)
    }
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
#[derive(Debug, NamesIds)]
pub(crate) struct Waiting {
    pub(super) id: EntryId,
    pub(super) place: Place,
    pub(super) fence: KeySeq,
    pub(super) ids: EntryIds,
    pub(super) work: Work,
}

/// The running job.
pub(crate) struct Run {
    pub(super) future: Running,
    pub(super) waits: Waits,
    /// The stages whose causes ended a request since it last waited for
    /// something outside.
    pub(super) withdrawn: Vec<Stage>,
    /// When its chain of requests is given up, from the first of them (ADR
    /// 0003). Another kind of wait ends the chain (Claude, 2026-12-04).
    pub(super) due: Option<Time>,
}

/// What the running job awaits.
pub(super) enum Waits {
    /// Nothing: it can be polled.
    Nothing,
    /// The answer of this request.
    Answer(RequestNumber),
    /// Blocking work, with the foreground window it began under.
    Work(RequestNumber, Option<WindowHandle>, Worked),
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
#[derive(Debug, NamesIds)]
pub(crate) struct Front {
    pub(super) fence: KeySeq,
    pub(super) ids: EntryIds,
    pub(super) stage: Option<Stage>,
    pub(super) run: Run,
}

/// A job paused while what was pending runs.
#[derive(Debug, NamesIds)]
struct Paused {
    front: Front,
    /// How many entries may still run under it.
    runs: usize,
    resume: Resume,
}

/// Tells a paused job to go on.
#[derive(Debug)]
pub(super) struct Resume(pub(super) Sender<()>);

/// The queue and what it knows of arrivals.
#[derive(Debug, Default, NamesIds)]
pub struct Queue {
    last: u64,
    waiting: VecDeque<Waiting>,
    front: Option<Front>,
    paused: Vec<Paused>,
    newest_key: KeySeq,
    foreground: Option<Foreground>,
    not_send: NotSend,
}

verbatim_model::names_no_ids!(EntryId, Foreground, Place, Resume, Run, Work);

impl Queue {
    /// The line as `arrive` hooks and jobs see it at `now`.
    pub(crate) const fn view(&self, now: Time) -> QueueView<'_> {
        QueueView { queue: self, now }
    }

    fn entry(&mut self, work: Work, ids: EntryIds, now: Time) -> Waiting {
        self.last = self.last.saturating_add(1);
        Waiting {
            id: EntryId(self.last),
            place: Place { arrived: now },
            fence: self.newest_key,
            ids,
            work,
        }
    }

    /// Queues a wake behind every entry.
    pub(super) fn wake(&mut self, wake: Wake, ids: EntryIds, now: Time) {
        let entry = self.entry(Work::Wake(wake), ids, now);
        self.waiting.push_back(entry);
    }

    /// Queues `job` at `place`.
    pub(super) fn join(&mut self, job: Job, ids: EntryIds, place: Place) {
        let entry = self.entry(Work::Job(job), ids, place.arrived);
        self.waiting.push_back(entry);
    }

    /// Puts `job` in the place of the waiting entry `with`; gives both back
    /// when it does not wait.
    pub(super) fn merge(
        &mut self,
        job: Job,
        ids: EntryIds,
        with: EntryId,
    ) -> Result<(), (Job, EntryIds)> {
        let fence = self.newest_key;
        match self.waiting.iter_mut().find(|entry| entry.id == with) {
            Some(entry) => {
                entry.fence = fence;
                entry.ids = ids;
                entry.work = Work::Job(job);
                Ok(())
            }
            None => Err((job, ids)),
        }
    }

    /// Takes every waiting job that `ends` gives an ending, each with it.
    pub(super) fn end_waiting<R>(
        &mut self,
        ends: impl Fn(&Job, &EntryIds) -> Option<R>,
    ) -> Vec<(Job, R)> {
        let mut ended = Vec::new();
        for entry in std::mem::take(&mut self.waiting) {
            match entry.work {
                Work::Job(job) => match ends(&job, &entry.ids) {
                    Some(why) => ended.push((job, why)),
                    None => self.waiting.push_back(Waiting {
                        work: Work::Job(job),
                        ..entry
                    }),
                },
                Work::Wake(_) => self.waiting.push_back(entry),
            }
        }
        ended
    }

    /// Takes the head of the line, one of the runs the paused job has left.
    pub(super) fn next(&mut self) -> Option<Waiting> {
        let next = self.waiting.pop_front()?;
        if let Some(paused) = self.paused.last_mut() {
            paused.runs = paused.runs.saturating_sub(1);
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

    /// Pauses the front, to run what waits and one entry more, as NVDA's
    /// `flushQueue` does.
    pub(super) fn pause(&mut self, resume: Resume) {
        let runs = self.waiting.len().saturating_add(1);
        let paused = self.front.take().map(|front| Paused {
            front,
            runs,
            resume,
        });
        self.paused.extend(paused);
    }

    /// Brings the last paused job back to the front once its runs are spent
    /// or nothing waits; whether it did.
    pub(super) fn resume(&mut self) -> bool {
        let empty = self.waiting.is_empty();
        let Some(paused) = self.paused.pop_if(|paused| paused.runs == 0 || empty) else {
            return false;
        };
        // The job waits at its pause, holding the receiver.
        let _ = paused.resume.0.send(());
        self.front = Some(paused.front);
        true
    }

    /// How many entries wait.
    pub(super) fn len(&self) -> usize {
        self.waiting.len()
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

    pub(super) fn foreground_told(&mut self, foreground: Foreground) {
        self.foreground = Some(foreground);
    }

    pub(super) const fn foreground(&self) -> Option<&Foreground> {
        self.foreground.as_ref()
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
    pub fn waiting(
        &self,
    ) -> impl DoubleEndedIterator<Item = (EntryId, &'a Place, &'a Job)> + use<'a> {
        self.queue
            .waiting
            .iter()
            .filter_map(|entry| match &entry.work {
                Work::Job(job) => Some((entry.id, &entry.place, job)),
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

    /// Whether a waiting entry makes `cause` hold for the front entry; the
    /// foreground's leaving is judged by the request's window instead.
    #[must_use]
    pub fn raises(&self, cause: EndCause) -> bool {
        self.waiting().any(|(_, _, job)| job.raises(cause))
    }
}
