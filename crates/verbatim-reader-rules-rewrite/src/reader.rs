//! What both readers' roots are made of: their workers, the objects Core
//! holds ids of, and their messages to Core.

use verbatim_model::Pid;
use verbatim_model::peer::batch::{Results, Vitals};
use verbatim_model::peer::{Answer, HeldView, Id, Item, Minted, Outcome as Ending, RequestNumber};

use crate::arena::Made;
use crate::crew::{Crew, Slot, WorkerId};
use crate::ids::Ids;
use crate::outbox::Outbox;
use crate::platform::Transit;
use crate::run::Run;
use crate::worker::{Job, Outcome};

/// What a root asks of its process.
#[derive(Debug)]
pub enum Effect<E> {
    /// Send Core a message.
    Send(Answer),
    /// Start a worker.
    Start(WorkerId),
    /// Give an idle worker a job.
    Job(WorkerId, Job<E>),
    /// End a worker, which releases this and then all it keeps.
    End(WorkerId, Outcome<E>),
    /// Report when a process exits.
    Await(Pid),
    /// Log something that was dropped.
    Log(&'static str),
}

/// A root's state, as a simulation checks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    /// The ids Core may hold, with whether each one's object is lost.
    pub ids: Vec<(Id, bool)>,
    /// How its process is.
    pub vitals: Vitals,
}

/// The parts of a reader's root.
#[derive(Debug)]
pub struct Reader<E> {
    /// The objects Core holds ids of.
    pub ids: Ids<E>,
    /// Whether a thread of the process that must not stall has.
    pub stalled: bool,
    crew: Crew<E>,
    outbox: Outbox,
    effects: Vec<Effect<E>>,
}

impl<E> Default for Reader<E> {
    fn default() -> Self {
        Self {
            ids: Ids::default(),
            stalled: false,
            crew: Crew::default(),
            outbox: Outbox::default(),
            effects: Vec::new(),
        }
    }
}

impl<E: Clone> Reader<E> {
    /// Takes what Core holds, as each of its messages says.
    pub fn held(&mut self, view: &HeldView) {
        self.outbox.handled(view.handled);
        self.ids.view(view);
    }

    /// Tells Core an item of a standing request.
    pub fn tell(&mut self, number: RequestNumber, item: Item) {
        self.outbox.item(number, item, &mut self.ids);
    }

    /// Gives a request its one ending.
    pub fn end(&mut self, number: RequestNumber, outcome: Ending) {
        self.outbox.end(number, outcome, &mut self.ids);
    }

    /// Answers a batch whose every step has its outcome.
    pub fn answer(&mut self, slot: Slot, run: Run<E>) {
        let number = run.number;
        let (made, steps) = run.finish();
        let ids = made.into_iter().map(|made| self.bring(slot, made));
        let ids = ids.collect();
        self.end(number, Ending::Result(Results { ids, steps }));
    }

    /// The id of an object a slot's worker made.
    pub fn bring(&mut self, slot: Slot, made: Made) -> Minted {
        self.ids.bring(slot, self.crew.worker(slot), made)
    }

    /// Drops what waits to be sent of a request Core awaits no more.
    pub fn forget(&mut self, number: RequestNumber) {
        self.outbox.cancel(number, &mut self.ids);
    }

    /// Its state.
    #[must_use]
    pub fn dump(&self) -> Dump {
        Dump {
            ids: self.ids.all().collect(),
            vitals: self.vitals(),
        }
    }

    /// What a `Barrier` answers.
    #[must_use]
    pub fn vitals(&self) -> Vitals {
        Vitals {
            stalled: self.stalled,
            abandoned: u32::try_from(self.crew.abandoned(None)).unwrap_or(u32::MAX),
        }
    }

    /// A slot with a new worker.
    pub fn open(&mut self) -> Slot {
        self.crew.open(&mut self.effects)
    }

    /// Ends a slot's worker once its jobs are done.
    pub fn close(&mut self, slot: Slot) {
        self.crew.close(slot);
    }

    /// Gives a slot a job.
    pub fn give(&mut self, slot: Slot, job: Job<E>) {
        self.crew.give(slot, job);
    }

    /// Takes back a request's job that waits, and its slot.
    pub fn take(&mut self, number: RequestNumber) -> Option<(Slot, Run<E>)> {
        self.crew.take(number)
    }

    /// The slot whose worker runs a request now.
    #[must_use]
    pub fn running(&self, number: RequestNumber) -> Option<Slot> {
        self.crew.running(number)
    }

    /// Abandons a slot's worker to its call. What it keeps is lost.
    pub fn abandon(&mut self, slot: Slot) {
        if let Some(worker) = self.crew.abandon(slot, &mut self.effects) {
            self.ids.lose_worker(worker);
        }
    }

    /// How many of a slot's workers are abandoned.
    #[must_use]
    pub fn abandoned(&self, slot: Slot) -> usize {
        self.crew.abandoned(Some(slot))
    }

    /// What a worker's job gave, `None` from an abandoned worker.
    pub fn completed(
        &mut self,
        worker: WorkerId,
        outcome: Outcome<E>,
    ) -> Option<(Slot, Outcome<E>)> {
        let completed = self.crew.completed(worker, outcome, &mut self.effects);
        if completed.is_none() {
            self.log("an abandoned worker's answer");
        }
        completed
    }

    /// Releases all that a batch holds, which is not to be answered.
    pub fn discard(&mut self, slot: Slot, run: Run<E>) {
        let (keys, elements) = run.leavings();
        let worker = self.crew.worker(slot);
        let keys = keys.into_iter();
        let keys = keys.filter(|key| Some(key.worker()) == worker).collect();
        self.give(slot, Job::Release(keys, elements));
    }

    /// Releases an element no one keeps.
    pub fn release(&mut self, slot: Slot, element: Transit<E>) {
        self.give(slot, Job::Release(Vec::new(), vec![element]));
    }

    /// Reports when a process exits.
    pub fn await_exit(&mut self, process: Pid) {
        self.effects.push(Effect::Await(process));
    }

    /// Logs something dropped.
    pub fn log(&mut self, what: &'static str) {
        self.effects.push(Effect::Log(what));
    }

    /// Ends a step: sends what there is room for, releases what is let go,
    /// and gives each idle worker its next job.
    pub fn finish(&mut self) -> Vec<Effect<E>> {
        while let Some(answer) = self.outbox.next(&mut self.ids) {
            self.effects.push(Effect::Send(answer));
        }
        for (slot, release) in self.ids.take_released() {
            self.crew.give(slot, release);
        }
        let ids = &self.ids;
        self.crew.dispatch(&mut self.effects, |run| {
            let named = run.batch.ids().iter();
            let named = named.filter_map(|(place, id)| Some((*place, ids.name(*id)?)));
            run.names = named.collect();
        });
        std::mem::take(&mut self.effects)
    }
}
