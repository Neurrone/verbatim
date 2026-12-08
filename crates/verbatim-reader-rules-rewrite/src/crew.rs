//! A reader's workers: one job at a time each, the rest waiting at its
//! slot in order. It alone knows where a request's job is.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Debug;

use verbatim_model::peer::batch::MOST_ABANDONED;
use verbatim_model::peer::{CancelReason, FromListener, RequestNumber};

use crate::arena::Names;
use crate::event::EventCheck;
use crate::platform::UnopenedElement;
use crate::reader::Effect;
use crate::role::Role;
use crate::run::Run;
use crate::worker::{Job, Outcome};

/// A place for a worker, which keeps its jobs when its worker is replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Slot(u64);

pub use verbatim_model::peer::WorkerId;

/// A worker the crew gives a job: one at a post, never one it has
/// abandoned, which it has taken from its post. Only the crew makes one, as
/// it gives the job, and none is kept or copied, so a job can name no
/// abandoned worker.
#[derive(Debug, PartialEq, Eq)]
pub struct Posted(WorkerId);

impl Posted {
    /// The worker.
    #[must_use]
    pub const fn worker(&self) -> WorkerId {
        self.0
    }

    /// The same, made by a test to compare a root's effects with.
    #[cfg(test)]
    pub(crate) const fn at(worker: WorkerId) -> Self {
        Self(worker)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Idle,
    /// Its job is no request's.
    Busy,
    /// Its job is this request's.
    Running(RequestNumber),
    /// Its job is this request's, which Core awaits no more.
    Withdrawn(RequestNumber),
}

#[derive(Debug)]
struct Post<E: Debug, M: Role<E>> {
    worker: WorkerId,
    stage: Stage,
    jobs: VecDeque<Job<E, M>>,
    /// Whether its worker ends once its jobs are done.
    closing: bool,
}

/// A reader's workers, of a reader whose role is `M`.
#[derive(Debug)]
pub struct Crew<E: Debug, M: Role<E>> {
    /// How many workers of a slot may be abandoned, for a reader of many
    /// applications, which one of them must not end. `None` for a reader
    /// that Core replaces once it has abandoned [`MOST_ABANDONED`].
    pub most_abandoned: Option<usize>,
    next: u64,
    /// The slots that have a worker.
    posts: BTreeMap<Slot, Post<E, M>>,
    /// Those whose calls have not returned, with the slots they were at.
    abandoned: BTreeMap<WorkerId, Slot>,
    pub(crate) effects: Vec<Effect<E, M>>,
}

impl<E: Debug, M: Role<E>> Default for Crew<E, M> {
    fn default() -> Self {
        Self {
            most_abandoned: None,
            next: 0,
            posts: BTreeMap::new(),
            abandoned: BTreeMap::new(),
            effects: Vec::new(),
        }
    }
}

fn request<E: Debug, M: Role<E>>(job: &Job<E, M>) -> Option<RequestNumber> {
    match job {
        Job::Steps(run) => Some(run.number),
        Job::Own(own) => M::request(own),
        Job::Release(..) => None,
    }
}

impl<E: Debug, M: Role<E>> Crew<E, M> {
    fn start(&mut self) -> WorkerId {
        let worker = WorkerId::mint(self.next);
        // Each worker's number is unique: a u64 counted once per worker
        // started never wraps in practice.
        self.next = self.next.wrapping_add(1);
        self.effects.push(Effect::Start(worker));
        worker
    }

    fn man(&mut self, slot: Slot, worker: WorkerId, closing: bool) {
        let post = Post {
            worker,
            stage: Stage::Idle,
            jobs: VecDeque::new(),
            closing,
        };
        self.posts.insert(slot, post);
    }

    /// A slot with a new worker.
    pub fn open(&mut self) -> Slot {
        let worker = self.start();
        // No two slots begin with one worker.
        let slot = Slot(worker.get());
        self.man(slot, worker, false);
        slot
    }

    /// Ends a slot's worker once the jobs it has are done.
    pub fn close(&mut self, slot: Slot) {
        if let Some(post) = self.posts.get_mut(&slot) {
            post.closing = true;
        }
    }

    /// The worker at a slot.
    pub(crate) fn worker(&self, slot: Slot) -> Option<WorkerId> {
        self.posts.get(&slot).map(|post| post.worker)
    }

    /// Gives a slot a job, the rest of a batch that has begun before the
    /// others. One whose worker has ended gets another for it.
    pub fn give(&mut self, slot: Slot, job: Job<E, M>) {
        if !self.posts.contains_key(&slot) {
            let worker = self.start();
            self.man(slot, worker, true);
        }
        if let Some(post) = self.posts.get_mut(&slot) {
            if matches!(&job, Job::Steps(run) if run.has_begun()) {
                post.jobs.push_front(job);
            } else {
                post.jobs.push_back(job);
            }
        }
    }

    /// Releases elements no one keeps.
    pub fn release(&mut self, slot: Slot, elements: Vec<UnopenedElement<E>>) {
        self.give(slot, Job::Release(Vec::new(), elements));
    }

    /// Releases all that a batch holds, which is not to be answered.
    pub fn discard(&mut self, slot: Slot, run: Run) {
        let ids = run.leavings();
        if !ids.is_empty() {
            self.give(slot, Job::Release(ids, Vec::new()));
        }
    }

    /// The requests at a slot that Core awaits.
    #[must_use]
    pub fn requests(&self, slot: Slot) -> Vec<RequestNumber> {
        let Some(post) = self.posts.get(&slot) else {
            return Vec::new();
        };
        let running = match post.stage {
            Stage::Running(number) => Some(number),
            Stage::Idle | Stage::Busy | Stage::Withdrawn(_) => None,
        };
        running
            .into_iter()
            .chain(post.jobs.iter().filter_map(request))
            .collect()
    }

    /// Takes a request's job back, or leaves it to its worker to finish for
    /// no one. A foreground stop, of a request withdrawn before too, abandons
    /// that worker to its call, and gives it.
    pub(crate) fn withdraw(
        &mut self,
        number: RequestNumber,
        reason: CancelReason,
    ) -> Option<WorkerId> {
        let mut posts = self.posts.iter_mut();
        let (slot, waiting) = posts.find_map(|(slot, post)| {
            if matches!(post.stage, Stage::Running(own) | Stage::Withdrawn(own) if own == number) {
                post.stage = Stage::Withdrawn(number);
                return Some((*slot, None));
            }
            let mut jobs = post.jobs.iter();
            let place = jobs.position(|job| request(job) == Some(number))?;
            Some((*slot, post.jobs.remove(place)))
        })?;
        // A job taken back before it ran, which only a request's is: its
        // batch is discarded.
        if let Some(job) = waiting {
            let run = match job {
                Job::Steps(run) => Some(run),
                Job::Own(own) => M::taken_back(own),
                Job::Release(..) => None,
            };
            if let Some(run) = run {
                self.discard(slot, run);
            }
            return None;
        }
        // A running job, which only a foreground stop abandons.
        if reason != CancelReason::ForegroundStop || !self.may_abandon(slot) {
            return None;
        }
        let worker = self.start();
        let post = self.posts.get_mut(&slot)?;
        post.stage = Stage::Idle;
        let old = std::mem::replace(&mut post.worker, worker);
        self.abandoned.insert(old, slot);
        Some(old)
    }

    fn may_abandon(&self, slot: Slot) -> bool {
        self.most_abandoned.is_none_or(|most| {
            let of_slot = self.abandoned.values().filter(|of| **of == slot);
            of_slot.count() < most && self.abandoned().saturating_add(1) < MOST_ABANDONED
        })
    }

    /// Whether it has work that a `Barrier` waits for: a job begun, or one
    /// waiting that does more than release. A cancelled request's is none.
    #[must_use]
    pub fn unfinished(&self) -> bool {
        self.posts.values().any(|post| {
            let begun = matches!(post.stage, Stage::Busy | Stage::Running(_));
            let mut jobs = post.jobs.iter();
            begun || jobs.any(|job| !matches!(job, Job::Release(..)))
        })
    }

    /// How many workers are abandoned.
    pub(crate) fn abandoned(&self) -> u32 {
        u32::try_from(self.abandoned.len()).unwrap_or(u32::MAX)
    }

    /// What a worker's job gave, `None` when no one awaits it. An abandoned
    /// worker releases it and ends.
    pub fn completed(
        &mut self,
        worker: WorkerId,
        outcome: Outcome<E, M>,
    ) -> Option<(Slot, Outcome<E, M>)> {
        let mut posts = self.posts.iter_mut();
        let Some((slot, post)) = posts.find(|(_, post)| post.worker == worker) else {
            self.abandoned.remove(&worker);
            self.effects.push(Effect::End(worker, outcome));
            self.effects
                .push(Effect::Log("an abandoned worker's answer"));
            return None;
        };
        let slot = *slot;
        let stage = std::mem::replace(&mut post.stage, Stage::Idle);
        match outcome {
            Outcome::Ran(run) if matches!(stage, Stage::Withdrawn(_)) => {
                self.discard(slot, run);
                None
            }
            outcome @ (Outcome::Ran(_) | Outcome::Own(_) | Outcome::Done) => Some((slot, outcome)),
        }
    }

    /// Gives each idle worker its next job, with what `names` says it is
    /// lent.
    pub(crate) fn dispatch(&mut self, names: impl Fn(&Job<E, M>) -> Names<E>) {
        let effects = &mut self.effects;
        self.posts.retain(|_, post| {
            if post.stage != Stage::Idle {
                return true;
            }
            if let Some(job) = post.jobs.pop_front() {
                post.stage = request(&job).map_or(Stage::Busy, Stage::Running);
                let names = names(&job);
                effects.push(Effect::Job(Posted(post.worker), job, names));
            } else if post.closing {
                effects.push(Effect::End(post.worker, Outcome::Done));
                return false;
            }
            true
        });
    }
}

impl<E: Debug> Crew<E, FromListener> {
    /// Gives a slot the calls of an event, in place of those that wait of an
    /// event it replaces.
    pub fn check(&mut self, slot: Slot, check: EventCheck<E>) {
        let key = check.merge_key();
        if key.is_some() {
            let jobs = self.posts.get_mut(&slot).map(|post| &mut post.jobs);
            let older = jobs.and_then(|jobs| {
                let older = |job: &Job<E, FromListener>| {
                    matches!(job, Job::Own(older) if older.merge_key() == key)
                };
                let place = jobs.iter().position(older)?;
                jobs.remove(place)
            });
            if let Some(Job::Own(older)) = older {
                self.release(slot, vec![older.element]);
            }
        }
        self.give(slot, Job::Own(Box::new(check)));
    }
}
