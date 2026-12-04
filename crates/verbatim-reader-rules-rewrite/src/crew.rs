//! A reader's workers: one job at a time each, the rest waiting at its
//! slot in order.

use std::collections::{BTreeMap, VecDeque};

use verbatim_model::peer::RequestNumber;

use crate::reader::Effect;
use crate::run::Run;
use crate::worker::{Job, Outcome};

/// A place for a worker, which keeps its jobs when its worker is replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Slot(u64);

/// A worker, never numbered twice in a reader's life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WorkerId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Idle,
    /// Its job is this request's, or no request's.
    Busy(Option<RequestNumber>),
}

#[derive(Debug)]
struct Post<E> {
    worker: WorkerId,
    stage: Stage,
    jobs: VecDeque<Job<E>>,
    /// Whether its worker ends once its jobs are done.
    closing: bool,
}

/// A reader's workers.
#[derive(Debug)]
pub struct Crew<E> {
    next: u64,
    posts: BTreeMap<Slot, Post<E>>,
    /// Those whose calls have not returned, with the slots they were at.
    abandoned: BTreeMap<WorkerId, Slot>,
}

impl<E> Default for Crew<E> {
    fn default() -> Self {
        Self {
            next: 0,
            posts: BTreeMap::new(),
            abandoned: BTreeMap::new(),
        }
    }
}

const fn request<E>(job: &Job<E>) -> Option<RequestNumber> {
    match job {
        Job::Steps(run) | Job::Look(run, _) => Some(run.number),
        _ => None,
    }
}

impl<E> Crew<E> {
    fn start(&mut self, effects: &mut Vec<Effect<E>>) -> WorkerId {
        let worker = WorkerId(self.next);
        self.next += 1;
        effects.push(Effect::Start(worker));
        worker
    }

    /// A slot with a new worker.
    pub(crate) fn open(&mut self, effects: &mut Vec<Effect<E>>) -> Slot {
        let worker = self.start(effects);
        // No two slots begin with one worker.
        let slot = Slot(worker.0);
        let post = Post {
            worker,
            stage: Stage::Idle,
            jobs: VecDeque::new(),
            closing: false,
        };
        self.posts.insert(slot, post);
        slot
    }

    /// Ends a slot's worker once the jobs it has are done.
    pub(crate) fn close(&mut self, slot: Slot) {
        if let Some(post) = self.posts.get_mut(&slot) {
            post.closing = true;
        }
    }

    /// The worker at a slot.
    pub(crate) fn worker(&self, slot: Slot) -> Option<WorkerId> {
        self.posts.get(&slot).map(|post| post.worker)
    }

    /// Gives a slot a job, the rest of a batch that has begun before the
    /// others.
    pub(crate) fn give(&mut self, slot: Slot, job: Job<E>) {
        if let Some(post) = self.posts.get_mut(&slot) {
            if matches!(&job, Job::Steps(run) if run.has_begun()) {
                post.jobs.push_front(job);
            } else {
                post.jobs.push_back(job);
            }
        }
    }

    /// Takes back a request's job that waits, and its slot.
    pub(crate) fn take(&mut self, number: RequestNumber) -> Option<(Slot, Run<E>)> {
        self.posts.iter_mut().find_map(|(slot, post)| {
            let mut jobs = post.jobs.iter();
            let place = jobs.position(|job| request(job) == Some(number))?;
            match post.jobs.remove(place)? {
                Job::Steps(run) | Job::Look(run, _) => Some((*slot, run)),
                _ => None,
            }
        })
    }

    /// The slot whose worker runs this request.
    pub(crate) fn running(&self, number: RequestNumber) -> Option<Slot> {
        let mut posts = self.posts.iter();
        let found = posts.find(|(_, post)| post.stage == Stage::Busy(Some(number)));
        found.map(|(slot, _)| *slot)
    }

    /// Replaces a slot's worker, whose call has not returned. The jobs
    /// waiting go to the new one.
    pub(crate) fn abandon(&mut self, slot: Slot, effects: &mut Vec<Effect<E>>) -> Option<WorkerId> {
        let worker = self.start(effects);
        let post = self.posts.get_mut(&slot)?;
        post.stage = Stage::Idle;
        let old = std::mem::replace(&mut post.worker, worker);
        self.abandoned.insert(old, slot);
        Some(old)
    }

    /// How many workers are abandoned, in all or of one slot.
    pub(crate) fn abandoned(&self, of: Option<Slot>) -> usize {
        let slots = self.abandoned.values();
        slots
            .filter(|slot| of.is_none_or(|of| of == **slot))
            .count()
    }

    /// What a worker's job gave. An abandoned worker releases it and ends.
    pub(crate) fn completed(
        &mut self,
        worker: WorkerId,
        outcome: Outcome<E>,
        effects: &mut Vec<Effect<E>>,
    ) -> Option<(Slot, Outcome<E>)> {
        let mut posts = self.posts.iter_mut();
        if let Some((slot, post)) = posts.find(|(_, post)| post.worker == worker) {
            post.stage = Stage::Idle;
            return Some((*slot, outcome));
        }
        self.abandoned.remove(&worker);
        effects.push(Effect::End(worker, outcome));
        None
    }

    /// Gives each idle worker its next job, which `ready` readies.
    pub(crate) fn dispatch(
        &mut self,
        effects: &mut Vec<Effect<E>>,
        mut ready: impl FnMut(&mut Run<E>),
    ) {
        self.posts.retain(|_, post| {
            if post.stage != Stage::Idle {
                return true;
            }
            if let Some(mut job) = post.jobs.pop_front() {
                if let Job::Steps(run) | Job::Look(run, _) = &mut job {
                    ready(run);
                }
                post.stage = Stage::Busy(request(&job));
                effects.push(Effect::Job(post.worker, job));
            } else if post.closing {
                effects.push(Effect::End(post.worker, Outcome::Done));
                return false;
            }
            true
        });
    }
}
