//! A test's side of a reader's root with no world: it takes the root's
//! effects for the test to assert, and holds the jobs the root gives its
//! workers and what it asks of its process, for the test to answer with the
//! messages a worker or the registration thread would send.
//! No call is made: a reducer test feeds the root its
//! messages. Beside it, what the readers' programs ask, for the API matrix.

// The one module-level exemption: this module is a test's side of a reader,
// and a failed expectation fails the test by panicking.
#![expect(
    clippy::panic,
    reason = "a test's side of a reader: a failed expectation fails its test by panicking"
)]

use std::cell::Cell;
use std::collections::{BTreeSet, VecDeque};
use std::fmt::Debug;

use verbatim_model::FormatSet;
use verbatim_protocol::peer::fixtures::text;
use verbatim_protocol::peer::recording::ToReader;
use verbatim_protocol::peer::{FromListener, FromOutpost, Id};
use verbatim_windows_calls::api::uia::{UiaAttributeId, UiaPropertyId};

use crate::arena::Names;
use crate::crew::WorkerId;
use crate::execute::attributes;
use crate::facts::header_text;
use crate::platform::{Opens, UnopenedElement};
use crate::reader::Effect;
use crate::role::{ListenerAsks, OutpostAsks, Role};
use crate::worker::{Job, OutpostJob};

thread_local! {
    /// How many element references have been released on this thread.
    static RELEASED: Cell<u64> = const { Cell::new(0) };
    /// How many unopened elements were dropped on their way on this
    /// thread ([`count_stray`]).
    static STRAYED: Cell<u64> = const { Cell::new(0) };
}

/// Counts an unopened element dropped on its way, for [`unstrayed`]: the
/// stray of a platform whose elements hold no reference.
pub(crate) fn count_stray() {
    // The count is modular by intent: only whether it moved is read.
    STRAYED.set(STRAYED.get().wrapping_add(1));
}

/// Runs `run`, checking that it drops no unopened element on its way: the
/// test hook of [`UnopenedElement`]'s drop, which a root's step
/// ([`stepping`]) and the test's workers and registration thread are run
/// under. A test's end drops what its reader holds, as a reader's process
/// ends without releasing anything, and is not checked.
///
/// # Panics
///
/// When it dropped one.
#[track_caller]
pub fn unstrayed<T>(run: impl FnOnce() -> T) -> T {
    let before = STRAYED.get();
    let ran = run();
    // The count is modular by intent: only its change is read.
    let strayed = STRAYED.get().wrapping_sub(before);
    assert_eq!(strayed, 0, "unopened elements were dropped on their way");
    ran
}

/// Steps a root, on whose thread no element reference may be let go: a
/// release can wait for its application. So every element a root takes, in
/// an `UnopenedElement` or a copy it lends, ends in a worker's job.
///
/// # Panics
///
/// When the step released one, or dropped one unopened.
#[track_caller]
pub fn stepping<T>(step: impl FnOnce() -> T) -> T {
    let before = RELEASED.get();
    let stepped = unstrayed(step);
    // The count is modular by intent: only its change is read.
    let released = RELEASED.get().wrapping_sub(before);
    assert_eq!(released, 0, "elements were released on the main thread");
    stepped
}

/// The counts [`stepping`] checks, read before a step whose panic the
/// replay catches, so that it checks them only after a step that returned:
/// what an unwind drops strays, as it does live, and a failed check is
/// never caught as the step's own panic.
#[derive(Debug)]
#[must_use = "a step's checks are made by `stepped`"]
pub struct Steps {
    released: u64,
    strayed: u64,
}

impl Steps {
    /// The counts now, before a step.
    pub fn before() -> Self {
        Self {
            released: RELEASED.get(),
            strayed: STRAYED.get(),
        }
    }

    /// Checks the step that returned since [`before`](Self::before), as
    /// [`stepping`] does.
    ///
    /// # Panics
    ///
    /// When it released an element, or dropped one unopened.
    #[track_caller]
    pub fn stepped(self) {
        // The counts are modular by intent: only their change is read.
        let strayed = STRAYED.get().wrapping_sub(self.strayed);
        assert_eq!(strayed, 0, "unopened elements were dropped on their way");
        let released = RELEASED.get().wrapping_sub(self.released);
        assert_eq!(released, 0, "elements were released on the main thread");
    }
}

/// The count [`unstrayed`] checks, read before a worker's or the
/// registration thread's run whose panic the replay catches, so that it is
/// checked only after a run that returned.
#[derive(Debug)]
#[must_use = "a run's check is made by `none`"]
pub struct Strays {
    strayed: u64,
}

impl Strays {
    /// The count now, before a run.
    pub fn before() -> Self {
        Self {
            strayed: STRAYED.get(),
        }
    }

    /// Checks the run that returned since [`before`](Self::before), as
    /// [`unstrayed`] does.
    ///
    /// # Panics
    ///
    /// When it dropped an element unopened.
    #[track_caller]
    pub fn none(self) {
        // The count is modular by intent: only its change is read.
        let strayed = STRAYED.get().wrapping_sub(self.strayed);
        assert_eq!(strayed, 0, "unopened elements were dropped on their way");
    }
}

/// One reference to an element, as a COM interface pointer is: each copy
/// is its own, made by an `AddRef` and let go by a `Release`, which
/// [`stepping`] counts.
#[derive(Debug)]
pub(crate) struct Reference;

impl Clone for Reference {
    fn clone(&self) -> Self {
        Self
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        // The count is modular by intent: only its change is read.
        RELEASED.set(RELEASED.get().wrapping_add(1));
    }
}

/// An element a test names, as a reader holds one: each copy a reference
/// of its own.
#[derive(Clone, Debug)]
pub struct Element {
    /// What the test calls it.
    pub name: &'static str,
    _reference: Reference,
}

impl Element {
    /// The element the test calls `name`.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            _reference: Reference,
        }
    }
}

/// A test's worker thread, which may block.
#[derive(Clone, Copy, Debug)]
pub struct MayBlock;

impl Opens<Element> for MayBlock {}

/// The element `name` on its way to a root, as a callback posts it: one
/// dropped unopened is counted for [`unstrayed`].
#[must_use]
pub fn unopened(name: &'static str) -> UnopenedElement<Element> {
    UnopenedElement::straying(Element::new(name), |element| {
        count_stray();
        // Kept, as no thread here may release it.
        std::mem::forget(element);
    })
}

/// An effect, which a test compares by its text: a message holds references,
/// which cannot be compared.
#[derive(Debug)]
pub enum Did<M> {
    /// A message went to Core.
    Sent(M),
    /// This worker started.
    Started(u64),
    /// This worker was given a job.
    Gave(u64, Given),
    /// This worker was ended.
    Ended(u64),
    /// This worker was abandoned to its call.
    Abandoned(u64),
    /// The desktop's registration was asked for.
    RegistersDesktop,
    /// The desktop's hooks were asked for.
    SetsHooks,
    /// The hook thread was sent the refusals of this generation.
    ChangesRefusals(u64),
    /// This follow's registration was asked for.
    Registers(u64),
    /// This follow's registration was asked to end.
    Unregisters(u64),
    /// This many elements were given to the registration thread to release.
    ReleasesOnRegistration(usize),
    /// Recording was started or stopped.
    Recording(ToReader),
    /// This was logged.
    Logged(&'static str),
    /// This defect was logged.
    Defect(&'static str),
    /// A worker's job was logged to have panicked.
    JobPanicked,
}

impl<M: Debug> PartialEq for Did<M> {
    fn eq(&self, other: &Self) -> bool {
        text(self) == text(other)
    }
}

/// A job, as a test compares it.
#[derive(Debug, PartialEq, Eq)]
pub enum Given {
    /// The steps of this request.
    Steps(u64),
    /// The calls for an event.
    Check,
    /// The opening of this follow.
    Open(u64),
    /// The release of this many objects the worker keeps, and of this many
    /// elements the root kept.
    Release(usize, usize),
}

impl Given {
    /// A job, as a test compares it.
    pub fn of<E: Debug, M: Shown<E>>(job: &Job<E, M>) -> Self {
        match job {
            Job::Steps(run) => Self::Steps(run.number.0.get()),
            Job::Own(own) => M::given(own),
            Job::Release(ids, elements) => Self::Release(ids.len(), elements.len()),
        }
    }
}

/// How a test shows what a reader's role alone does.
pub trait Shown<E: Debug>: Role<E> {
    /// A job of its own, as a test compares it.
    fn given(job: &Self::Job) -> Given;

    /// What its root asked of its process alone, as a test compares it.
    fn asked(asks: &Self::Asks) -> Did<Self>;
}

impl<E: Debug> Shown<E> for FromOutpost {
    fn given(job: &OutpostJob) -> Given {
        match job {
            OutpostJob::Open(opening) => Given::Open(opening.number.0.get()),
        }
    }

    fn asked(asks: &OutpostAsks) -> Did<Self> {
        match asks {
            OutpostAsks::Register(following) => Did::Registers(following.number.0.get()),
            OutpostAsks::Unregister(number) => Did::Unregisters(number.0.get()),
        }
    }
}

impl<E: Debug> Shown<E> for FromListener {
    fn given(_: &Self::Job) -> Given {
        Given::Check
    }

    fn asked(asks: &ListenerAsks) -> Did<Self> {
        match asks {
            ListenerAsks::RegisterDesktop => Did::RegistersDesktop,
            ListenerAsks::SetHooks(_) => Did::SetsHooks,
            ListenerAsks::ChangeRefusals(refusals) => {
                Did::ChangesRefusals(refusals.generation().get())
            }
        }
    }
}

/// A job the root gave a worker, which the test answers.
#[derive(Debug)]
pub struct Taken<M: Role<Element>> {
    /// The worker it was given.
    pub worker: WorkerId,
    /// The job.
    pub job: Job<Element, M>,
    /// The ids of the elements the root lent it, opened and let go as the
    /// worker lets them go at its job's end.
    pub lent: Vec<Id>,
}

/// A reader's root's process, with no world: its workers' jobs and what its
/// root asks of it, held for the test to answer, and every effect, for the
/// test to assert. A test's end fails on an effect it never took.
#[derive(Debug)]
pub struct Desk<M: Shown<Element>> {
    /// The workers started and not ended.
    workers: BTreeSet<WorkerId>,
    jobs: VecDeque<(WorkerId, Job<Element, M>, Names<Element>)>,
    /// What the root asked of its process alone, not yet answered.
    asks: VecDeque<M::Asks>,
    did: Vec<Did<M>>,
}

impl<M: Shown<Element>> Default for Desk<M> {
    fn default() -> Self {
        Self {
            workers: BTreeSet::new(),
            jobs: VecDeque::new(),
            asks: VecDeque::new(),
            did: Vec::new(),
        }
    }
}

impl<M: Shown<Element>> Drop for Desk<M> {
    /// The test's end: every effect was taken and asserted.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        assert!(
            std::thread::panicking() || self.did.is_empty(),
            "effects never taken: {:?}",
            self.did
        );
    }
}

impl<M: Shown<Element>> Desk<M> {
    /// Does what a root asked, dropping no element on its way.
    #[track_caller]
    pub fn take(&mut self, effects: Vec<Effect<Element, M>>) {
        unstrayed(|| {
            for effect in effects {
                let did = self.take_one(effect);
                self.did.push(did);
            }
        });
    }

    fn take_one(&mut self, effect: Effect<Element, M>) -> Did<M> {
        match effect {
            Effect::Send(message) => Did::Sent(message),
            Effect::Start(worker) => {
                assert!(self.workers.insert(worker), "{worker:?} started twice");
                Did::Started(worker.get())
            }
            Effect::Job(posted, job, names) => {
                let worker = posted.worker();
                assert!(self.workers.contains(&worker), "a job for {worker:?}");
                let given = Given::of(&job);
                self.jobs.push_back((worker, job, names));
                Did::Gave(worker.get(), given)
            }
            Effect::End(worker, outcome) => {
                // The worker lets go of it, then of all it keeps.
                outcome.let_go(&MayBlock);
                assert!(self.workers.remove(&worker), "{worker:?} ended unstarted");
                Did::Ended(worker.get())
            }
            Effect::Abandon(worker) => Did::Abandoned(worker.get()),
            Effect::Own(asks) => {
                let did = M::asked(&asks);
                self.asks.push_back(asks);
                did
            }
            Effect::ReleaseOnRegistration(elements) => {
                let count = elements.len();
                // The registration thread opens and releases them.
                for element in elements {
                    drop(element.open(&MayBlock));
                }
                Did::ReleasesOnRegistration(count)
            }
            Effect::Recording(message) => Did::Recording(message),
            Effect::Log(_, what) => Did::Logged(what),
            Effect::Defect(_, what) => Did::Defect(what),
            Effect::JobPanicked => Did::JobPanicked,
        }
    }

    /// Every effect since this was last asked, for a test to assert.
    #[must_use = "a test asserts every effect"]
    pub fn did(&mut self) -> Vec<Did<M>> {
        std::mem::take(&mut self.did)
    }

    /// The job given first and not yet taken, for the test to answer.
    ///
    /// # Panics
    ///
    /// When none waits.
    #[track_caller]
    pub fn job(&mut self) -> Taken<M> {
        let Some((worker, job, names)) = self.jobs.pop_front() else {
            panic!("no job was given");
        };
        let lent = names.keys().copied().collect();
        unstrayed(|| {
            for lent in names.into_values() {
                drop(lent.into_element().open(&MayBlock));
            }
        });
        Taken { worker, job, lent }
    }

    /// Runs the release given first, as its worker would.
    ///
    /// # Panics
    ///
    /// When the job given first is not a release.
    #[track_caller]
    pub fn release(&mut self) {
        let taken = self.job();
        let Job::Release(_, elements) = taken.job else {
            panic!("not a release: {:?}", taken.job);
        };
        unstrayed(|| {
            for element in elements {
                drop(element.open(&MayBlock));
            }
        });
    }

    /// How many jobs wait to be taken.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.jobs.len()
    }

    /// What the root asked of its process first and is not yet answered.
    ///
    /// # Panics
    ///
    /// When it asked nothing more.
    #[track_caller]
    pub fn asked(&mut self) -> M::Asks {
        let Some(asks) = self.asks.pop_front() else {
            panic!("nothing was asked of the process");
        };
        asks
    }
}

/// The attributes that a program is asked of each run of a text whose `formats` are
/// read, for the API matrix's counts of what a program executes.
#[must_use]
pub fn attributes_of(formats: FormatSet) -> Vec<UiaAttributeId> {
    attributes::ids(formats)
}

/// What a program caches of each header of a cell, for the same.
#[must_use]
pub fn header_cache() -> Vec<UiaPropertyId> {
    header_text::header_cache()
}

#[cfg(test)]
mod tests {
    use super::{Element, stepping, unopened};

    /// An element dropped on its way strays, and fails the step that dropped it.
    #[test]
    #[should_panic(expected = "unopened elements were dropped on their way")]
    fn an_element_dropped_on_its_way_fails_its_step() {
        stepping(|| drop(unopened("dropped")));
    }

    /// An element's reference let go of on the root's thread fails the step that let
    /// go of it: its release can wait for its application.
    #[test]
    #[should_panic(expected = "elements were released on the main thread")]
    fn an_element_released_by_a_step_fails_it() {
        stepping(|| drop(Element::new("released")));
    }
}
