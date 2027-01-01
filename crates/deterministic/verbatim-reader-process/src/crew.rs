//! A reader's workers: one job at a time each, the rest waiting at its
//! slot in order. It alone knows where a request's job is.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Debug;
use std::sync::Arc;

use verbatim_protocol::peer::batch::MOST_ABANDONED;
use verbatim_protocol::peer::{CancelReason, Failure, FromListener, RequestNumber};
use verbatim_rule_types::{RulesGeneration, WindowRules};

use crate::job::{Completed, Job, Outcome};
use crate::quiet::{NotQuiet, Quiet};
use crate::reader::Effect;
use crate::role::Role;
use verbatim_reading::arena::Names;
use verbatim_reading::event::EventCheck;
use verbatim_reading::platform::UnopenedElement;
use verbatim_reading::run::Run;

/// A place for a worker, which keeps its jobs when its worker is replaced.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct Slot(u64);

pub use verbatim_protocol::peer::WorkerId;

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

/// Why a worker is retired ([`Crew::retire`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retired {
    /// Its job panicked: it is ended, uncounted, so no number of panics
    /// brings a reader to the abandonment limit (Dickson, 2026-12-15).
    Panicked,
    /// A foreground stop's: it is abandoned to the call it is in, counted.
    Stuck,
}

/// What a retirement did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Retirement {
    /// The worker was at a post, which a new worker now holds; `answered`
    /// is the request its panicked job ran, which Core awaits.
    AtPost { answered: Option<RequestNumber> },
    /// The worker was at no post: nothing of the crew's changed but
    /// `abandoned`.
    AtNoPost,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Idle,
    /// Its job is no request's. An event's check judges by the rules of this
    /// generation.
    Busy(Option<RulesGeneration>),
    /// Its job is this request's, and judges by these rules if it is a
    /// run, which gives back only their number: held here, they last until the
    /// run comes back, whatever its root is given meanwhile.
    Running(RequestNumber, Option<Arc<WindowRules>>),
    /// Its job is this request's, which Core awaits no more.
    Withdrawn(RequestNumber),
}

/// A slot's worker and its jobs. Its stage says what its worker is doing
/// now, and `closing` how long the slot lasts: whether it ends once its
/// queue is empty, as a slot given work after its worker ended or one its
/// reader closed does. The two are separate facts, so every pair is valid:
/// a closing slot finishes the job it runs, running, withdrawn or no
/// request's, then the jobs that wait, and ends only when it is idle with
/// none ([`Crew::dispatch`]); a worker replaced after it was abandoned
/// keeps the slot's closing. The test
/// `a_closing_slot_ends_only_when_idle_with_no_jobs_in_every_stage` takes a
/// closing slot through each stage, and
/// `a_closing_slots_new_worker_after_an_abandon_ends_when_idle` through an
/// abandon.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Post<E: Debug, M: Role<E>> {
    worker: WorkerId,
    /// Saved as nothing: a quiet crew's posts are idle.
    #[serde(with = "crate::quiet::untaken")]
    stage: Stage,
    /// Saved as nothing: a quiet crew's posts hold no job.
    #[serde(with = "crate::quiet::untaken")]
    jobs: VecDeque<Job<E, M>>,
    /// Whether its worker ends once its jobs are done.
    closing: bool,
}

/// A reader's workers, of a reader whose role is `M`. Its saved form, made
/// only at a quiet turn ([`Crew::quiet`]), holds its posts, each idle with
/// no job, and its abandoned workers by id with the slots they were at,
/// whose count [`Vitals`](verbatim_protocol::peer::batch::Vitals) reports.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Crew<E: Debug, M: Role<E>> {
    /// How many workers of a slot may be abandoned, for a reader of many
    /// applications, which one of them must not end. `None` for a reader
    /// that Core replaces once it has abandoned [`MOST_ABANDONED`].
    pub most_abandoned: Option<usize>,
    next: u64,
    /// The slots that have a worker.
    #[serde(with = "verbatim_reading::saved::pairs")]
    posts: BTreeMap<Slot, Post<E, M>>,
    /// Those whose calls have not returned, with the slots they were at:
    /// they hold no post, so they neither keep the crew from being quiet
    /// nor have a part of their own.
    #[serde(with = "verbatim_reading::saved::pairs")]
    abandoned: BTreeMap<WorkerId, Slot>,
    /// Saved as nothing: a quiet crew's effects are taken.
    #[serde(with = "crate::quiet::untaken")]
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

/// A stage is empty when idle, as a quiet crew's posts are.
impl crate::quiet::untaken::Empty for Stage {
    fn empty(&self) -> bool {
        *self == Self::Idle
    }
}

fn request<E: Debug, M: Role<E>>(job: &Job<E, M>) -> Option<RequestNumber> {
    match job {
        Job::Steps(run) => Some(run.number),
        Job::Own(own) => M::request(own),
        Job::Release(..) => None,
    }
}

/// Starts a new worker, numbered from `next`: the crew's start, apart from
/// its posts, so a post held for its new worker is found first.
fn start<E: Debug, M: Role<E>>(next: &mut u64, effects: &mut Vec<Effect<E, M>>) -> WorkerId {
    let worker = WorkerId::mint(*next);
    // Each worker's number is unique: a u64 counted once per worker
    // started never wraps in practice.
    *next = next.wrapping_add(1);
    effects.push(Effect::Start(worker));
    worker
}

impl<E: Debug, M: Role<E>> Crew<E, M> {
    fn start(&mut self) -> WorkerId {
        start(&mut self.next, &mut self.effects)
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

    /// The slot a worker is at, none for one at no post.
    #[cfg(test)]
    pub(crate) fn posted(&self, worker: WorkerId) -> Option<Slot> {
        let mut posts = self.posts.iter();
        posts
            .find(|(_, post)| post.worker == worker)
            .map(|(slot, _)| *slot)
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
    pub fn discard<R>(&mut self, slot: Slot, run: Run<R>) {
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
            Stage::Running(number, _) => Some(number),
            Stage::Idle | Stage::Busy(_) | Stage::Withdrawn(_) => None,
        };
        running
            .into_iter()
            .chain(post.jobs.iter().filter_map(request))
            .collect()
    }

    /// Takes a request's job back, or leaves it to its worker to finish for
    /// no one. A foreground stop of a running request, withdrawn before too,
    /// gives its worker, for the reader to retire as stuck
    /// ([`Crew::retire`]), while its slot may abandon one more.
    pub(crate) fn withdraw(
        &mut self,
        number: RequestNumber,
        reason: CancelReason,
    ) -> Option<WorkerId> {
        let mut posts = self.posts.iter_mut();
        let (slot, waiting) = posts.find_map(|(slot, post)| {
            if matches!(post.stage, Stage::Running(own, _) | Stage::Withdrawn(own) if own == number)
            {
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
        // A running job, whose worker only a foreground stop abandons.
        if reason != CancelReason::ForegroundStop || !self.may_abandon(slot) {
            return None;
        }
        self.worker(slot)
    }

    /// Retires `worker` for `why`, acting only on the worker a post holds
    /// now (`books/dev/src/explanation/design/containment.md`, "A panic in a
    /// reader"). At its post, a new worker takes its slot and the slot's jobs;
    /// `Panicked` ends it uncounted and gives the request its job ran, which
    /// Core awaits, to be answered `Ended`; `Stuck` abandons it, counted. A
    /// worker at no post, one already abandoned, whose job then panicked,
    /// takes the path of an abandoned worker's answer: it leaves `abandoned`
    /// and ends, and nothing is answered.
    pub(crate) fn retire(&mut self, worker: WorkerId, why: Retired) -> Retirement {
        let mut posts = self.posts.iter_mut();
        let Some((&slot, post)) = posts.find(|(_, post)| post.worker == worker) else {
            if why == Retired::Panicked && self.abandoned.remove(&worker).is_some() {
                self.effects.push(Effect::End(worker, Outcome::Done));
            } else {
                // Only a foreground stop's `withdraw`, which found the
                // worker at its post in the same step, retires one stuck.
                let what = "a worker retired that is neither at a post nor abandoned";
                self.effects.push(Effect::Defect(None, what));
            }
            return Retirement::AtNoPost;
        };
        post.worker = start(&mut self.next, &mut self.effects);
        let stage = std::mem::replace(&mut post.stage, Stage::Idle);
        match why {
            Retired::Panicked => {
                self.effects.push(Effect::End(worker, Outcome::Done));
                let answered = match stage {
                    Stage::Running(number, _) => Some(number),
                    Stage::Idle | Stage::Busy(_) | Stage::Withdrawn(_) => None,
                };
                Retirement::AtPost { answered }
            }
            Retired::Stuck => {
                self.abandoned.insert(worker, slot);
                self.effects.push(Effect::Abandon(worker));
                Retirement::AtPost { answered: None }
            }
        }
    }

    fn may_abandon(&self, slot: Slot) -> bool {
        self.most_abandoned.is_none_or(|most| {
            let of_slot = self.abandoned.values().filter(|of| **of == slot);
            of_slot.count() < most && self.abandoned().saturating_add(1) < MOST_ABANDONED
        })
    }

    /// Whether it has work that a `Barrier` waits for: a job begun, or one
    /// waiting that does more than release. A cancelled request's is none, and
    /// an event still inside a Windows callback is not known of here.
    #[must_use]
    pub fn unfinished(&self) -> bool {
        self.posts.values().any(|post| {
            let begun = matches!(post.stage, Stage::Busy(_) | Stage::Running(..));
            let mut jobs = post.jobs.iter();
            begun || jobs.any(|job| !matches!(job, Job::Release(..)))
        })
    }

    /// The token a root is saved with: given only when no post holds a
    /// job, running or waiting, and no effect waits to be taken. An
    /// abandoned worker holds no post, so it does not keep the crew from
    /// being quiet.
    ///
    /// # Errors
    ///
    /// [`NotQuiet`]: a post holds a job, or effects wait.
    pub fn quiet(&self) -> Result<Quiet<'_>, NotQuiet> {
        let mut posts = self.posts.values();
        if posts.any(|post| post.stage != Stage::Idle || !post.jobs.is_empty()) {
            return Err(NotQuiet::Job);
        }
        if !self.effects.is_empty() {
            return Err(NotQuiet::Effects);
        }
        Ok(Quiet::minted())
    }

    /// The number of the next worker it starts, each one's greater than the last.
    #[must_use]
    pub const fn next_worker(&self) -> u64 {
        self.next
    }

    /// The abandoned workers, whose calls had not returned.
    pub fn abandoned_workers(&self) -> impl Iterator<Item = WorkerId> {
        self.abandoned.keys().copied()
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
    ) -> Option<(Slot, Completed<E, M>)> {
        let mut posts = self.posts.iter_mut();
        let Some((slot, post)) = posts.find(|(_, post)| post.worker == worker) else {
            self.abandoned.remove(&worker);
            let trace = outcome.trace();
            self.effects.push(Effect::End(worker, outcome));
            self.effects
                .push(Effect::Log(trace, "an abandoned worker's answer"));
            return None;
        };
        let slot = *slot;
        let stage = std::mem::replace(&mut post.stage, Stage::Idle);
        let run = match outcome {
            Outcome::Ran(run) => run,
            Outcome::Own(done) => return Some((slot, Completed::Own(done))),
            Outcome::Done => return Some((slot, Completed::Done)),
            // A live worker's gate is never dead, so its calls are never
            // refused: its steps still to run fail as its defect.
            Outcome::Abandoned(mut run) => {
                let trace = Some(run.trace);
                self.effects
                    .push(Effect::Defect(trace, "a live worker's call was refused"));
                run.fail_rest(Failure::Defect);
                run
            }
        };
        let rules = match stage {
            Stage::Withdrawn(_) => {
                self.discard(slot, run);
                return None;
            }
            Stage::Running(_, rules) => rules,
            // No worker gives back a batch it was not given.
            Stage::Idle | Stage::Busy(_) => None,
        };
        Some((slot, Completed::Ran(Box::new(run), rules)))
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
                post.stage = match (&job, request(&job)) {
                    (Job::Steps(run), _) => Stage::Running(run.number, Some(run.rules().clone())),
                    (_, Some(number)) => Stage::Running(number, None),
                    (Job::Own(own), None) => Stage::Busy(M::judged_by(own)),
                    (Job::Release(..), None) => Stage::Busy(None),
                };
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
    /// The oldest generation of rules an event's check judges by, under way or
    /// waiting: `None` with no check. An abandoned worker's is none, since what
    /// it gives is told to no one.
    #[must_use]
    pub fn oldest_check(&self) -> Option<RulesGeneration> {
        let each = self.posts.values().flat_map(|post| {
            let under_way = match post.stage {
                Stage::Busy(rules) => rules,
                Stage::Idle | Stage::Running(..) | Stage::Withdrawn(_) => None,
            };
            let waiting = post.jobs.iter().filter_map(|job| match job {
                Job::Own(check) => Some(check.rules.windows.generation),
                Job::Steps(_) | Job::Release(..) => None,
            });
            under_way.into_iter().chain(waiting)
        });
        each.min()
    }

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

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::batch::{Batch, BatchStep, MOST_ABANDONED, Op, Read, ReadSet};
    use verbatim_protocol::peer::fixtures::focus_subject;
    use verbatim_protocol::peer::fixtures::{TRACE, request, text};
    use verbatim_protocol::peer::{CancelReason, FromOutpost};

    use super::{Crew, Posted, Retired, Retirement, Slot, WorkerId};
    use crate::job::{Completed, Job, Outcome};
    use crate::reader::Effect;
    use verbatim_reading::arena::Names;
    use verbatim_reading::run::Run;

    type Outposts = Crew<String, FromOutpost>;
    type Effects = [Effect<String, FromOutpost>];
    /// A job, made afresh for each use.
    type Make = fn(u64) -> Job<String, FromOutpost>;

    fn run(number: u64) -> Run {
        let read = Read {
            subject: focus_subject(),
            set: ReadSet::new(),
        };
        let batch =
            Batch::new(vec![Op::Read(BatchStep::boxed(read))], Vec::new()).expect("one step");
        Run::of_test(number, batch)
    }

    fn steps(number: u64) -> Job<String, FromOutpost> {
        Job::Steps(run(number))
    }

    fn release(_: u64) -> Job<String, FromOutpost> {
        Job::Release(Vec::new(), Vec::new())
    }

    /// Dispatches, and gives the effects since last asked as text.
    fn dispatched(crew: &mut Outposts) -> String {
        crew.dispatch(|_| Names::new());
        text(&std::mem::take(&mut crew.effects))
    }

    const FIRST: WorkerId = WorkerId::mint(0);

    fn given(job: Job<String, FromOutpost>) -> String {
        let effects: &Effects = &[Effect::Job(Posted::at(FIRST), job, Names::new())];
        text(&effects)
    }

    fn ended() -> String {
        let effects: &Effects = &[Effect::End(FIRST, Outcome::Done)];
        text(&effects)
    }

    /// A slot opened, with its start taken.
    fn opened(crew: &mut Outposts) -> Slot {
        let slot = crew.open();
        let started: &Effects = &[Effect::Start(FIRST)];
        assert_eq!(dispatched(crew), text(&started));
        slot
    }

    /// A closing slot ends only once it is idle with no job waiting, in
    /// whichever stage it was closed: idle with none or with a job waiting,
    /// busy with no request's job, running a request's, or running one Core
    /// awaits no more. Closing changes no job it runs or holds.
    #[test]
    fn a_closing_slot_ends_only_when_idle_with_no_jobs_in_every_stage() {
        // Idle, with no job.
        let mut crew = Outposts::default();
        let slot = opened(&mut crew);
        crew.close(slot);
        assert_eq!(dispatched(&mut crew), ended());
        // Idle with a job waiting, busy with no request's job, and running
        // a request's: the job is given and finished first.
        let jobs: [(Make, bool, bool); 3] = [
            (steps, true, false),
            (release, false, true),
            (steps, true, true),
        ];
        for (job, of_request, close_running) in jobs {
            let case = (of_request, close_running);
            let mut crew = Outposts::default();
            let slot = opened(&mut crew);
            crew.give(slot, job(1));
            if !close_running {
                crew.close(slot);
            }
            assert_eq!(dispatched(&mut crew), given(job(1)), "{case:?}");
            if close_running {
                crew.close(slot);
                assert_eq!(dispatched(&mut crew), "[]", "{case:?}");
            }
            assert_eq!(
                crew.requests(slot).len(),
                usize::from(of_request),
                "{case:?}"
            );
            let ran = crew.completed(FIRST, Outcome::Done);
            let back = format!("{:?}", Some((slot, Completed::<String, FromOutpost>::Done)));
            assert_eq!(format!("{ran:?}"), back, "{case:?}");
            assert_eq!(dispatched(&mut crew), ended(), "{case:?}");
        }
        // Running a request Core awaits no more: its batch is discarded,
        // and the slot ends.
        let mut crew = Outposts::default();
        let slot = opened(&mut crew);
        crew.give(slot, steps(3));
        assert_eq!(dispatched(&mut crew), given(steps(3)));
        assert_eq!(crew.withdraw(request(3), CancelReason::Withdrawn), None);
        crew.close(slot);
        assert_eq!(dispatched(&mut crew), "[]");
        let ran = crew.completed(FIRST, Outcome::Ran(run(3).returned()));
        assert_eq!(format!("{ran:?}"), "None");
        assert_eq!(dispatched(&mut crew), ended());
    }

    /// A closing slot whose running worker a foreground stop abandons keeps
    /// its closing: its new worker, idle with no job, ends, and what the
    /// abandoned worker gives late goes to no one, the worker ending with it:
    /// its answer, or its run stopped at a refused call, which no step
    /// answers.
    #[test]
    fn a_closing_slots_new_worker_after_an_abandon_ends_when_idle() {
        for late in [Outcome::Ran, Outcome::Abandoned] {
            let mut crew = Outposts::default();
            let slot = opened(&mut crew);
            crew.give(slot, steps(3));
            assert_eq!(dispatched(&mut crew), given(steps(3)));
            crew.close(slot);
            let abandoned = crew.withdraw(request(3), CancelReason::ForegroundStop);
            assert_eq!(abandoned, Some(FIRST));
            let retired = crew.retire(FIRST, Retired::Stuck);
            assert_eq!(retired, Retirement::AtPost { answered: None });
            let next = WorkerId::mint(1);
            let replaced: &Effects = &[
                Effect::Start(next),
                Effect::Abandon(FIRST),
                Effect::End(next, Outcome::Done),
            ];
            assert_eq!(dispatched(&mut crew), text(&replaced));
            let ran = crew.completed(FIRST, late(run(3).returned()));
            assert_eq!(format!("{ran:?}"), "None");
            // The abandoned worker ends, its outcome let go with it.
            let ends: &Effects = &[
                Effect::End(FIRST, late(run(3).returned())),
                Effect::Log(Some(TRACE), "an abandoned worker's answer"),
            ];
            assert_eq!(dispatched(&mut crew), text(&ends));
        }
    }

    /// A reader with a limit for each slot, the listener, abandons one worker
    /// fewer over all its slots than the number at which Core replaces it; the
    /// one past that goes on.
    #[test]
    fn a_reader_with_a_limit_abandons_one_fewer_than_core_replaces_it_at() {
        let mut crew = Outposts {
            most_abandoned: Some(2),
            ..Outposts::default()
        };
        let each = 1..=u64::from(MOST_ABANDONED);
        for number in each.clone() {
            let slot = crew.open();
            crew.give(slot, steps(number));
        }
        dispatched(&mut crew);
        let abandoned = each.map(|number| {
            let worker = crew.withdraw(request(number), CancelReason::ForegroundStop)?;
            crew.retire(worker, Retired::Stuck);
            Some(worker)
        });
        let abandoned: Vec<_> = abandoned.map(|worker| worker.is_some()).collect();
        let mut expected = vec![true; abandoned.len()];
        expected[abandoned.len() - 1] = false;
        assert_eq!(abandoned, expected);
        assert_eq!(crew.abandoned(), MOST_ABANDONED - 1);
    }

    /// A batch taken back as it waits leaves those before and behind it, in order.
    #[test]
    fn a_batch_withdrawn_as_it_waits_leaves_the_others_waiting() {
        let mut crew = Outposts::default();
        let slot = opened(&mut crew);
        for number in 1..=4 {
            crew.give(slot, steps(number));
        }
        assert_eq!(dispatched(&mut crew), given(steps(1)));
        assert_eq!(crew.withdraw(request(3), CancelReason::Withdrawn), None);
        assert_eq!(crew.requests(slot), [request(1), request(2), request(4)]);
    }

    /// A live worker's gate is never dead, so a refused run from one is a
    /// defect: logged, and the steps it had still to run fail as one.
    #[test]
    fn a_live_workers_refused_run_is_a_defect_whose_steps_fail() {
        let mut crew = Outposts::default();
        let slot = opened(&mut crew);
        crew.give(slot, steps(3));
        assert_eq!(dispatched(&mut crew), given(steps(3)));
        let Some((_, Completed::Ran(run, _))) =
            crew.completed(FIRST, Outcome::Abandoned(run(3).returned()))
        else {
            panic!("the run is passed on");
        };
        assert_eq!(format!("{:?}", run.finish()), "[Failed(Defect)]");
        let defect: &Effects = &[Effect::Defect(
            Some(TRACE),
            "a live worker's call was refused",
        )];
        assert_eq!(dispatched(&mut crew), text(&defect));
    }
}
