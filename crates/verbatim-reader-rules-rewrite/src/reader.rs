//! What both readers' roots are made of: their workers, the objects Core
//! holds ids of, and their messages to Core.

use verbatim_model::peer::batch::{Results, Vitals};
use verbatim_model::peer::{
    Answer, CancelReason, HeldView, Id, Item, Minted, Outcome as Ending, ProcessKey, RequestNumber,
};

use crate::arena::{Made, Names};
use crate::crew::{Crew, Slot, WorkerId};
use crate::ids::Ids;
use crate::outbox::Outbox;
use crate::run::Run;
use crate::worker::{Job, Outcome};

/// What a root asks of its process.
#[derive(Debug)]
pub enum Effect<E> {
    /// Send Core a message.
    Send(Answer),
    /// Start a worker.
    Start(WorkerId),
    /// Give an idle worker a job, with what its batch names.
    Job(WorkerId, Job<E>, Names<E>),
    /// End a worker, which releases this and then all it keeps.
    End(WorkerId, Outcome<E>),
    /// Report when a process exits: at once for one that has, even when its
    /// id is another's now.
    Await(ProcessKey),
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
    /// Its workers.
    pub crew: Crew<E>,
    outbox: Outbox,
}

impl<E> Default for Reader<E> {
    fn default() -> Self {
        Self {
            ids: Ids::default(),
            stalled: false,
            crew: Crew::default(),
            outbox: Outbox::default(),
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

    /// Takes back a request Core awaits no more, with what waits to be sent
    /// of it.
    pub fn cancel(&mut self, number: RequestNumber, reason: CancelReason) {
        self.outbox.cancel(number, &mut self.ids);
        if let Some(worker) = self.crew.withdraw(number, reason) {
            self.ids.lose_worker(worker);
        }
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
            abandoned: self.crew.abandoned(),
        }
    }

    /// Asks something of its process.
    pub fn effect(&mut self, effect: Effect<E>) {
        self.crew.effects.push(effect);
    }

    /// Ends a step: sends what there is room for, releases what is let go,
    /// and gives each idle worker its next job.
    pub fn finish(&mut self) -> Vec<Effect<E>> {
        while let Some(answer) = self.outbox.next(&mut self.ids) {
            self.effect(Effect::Send(answer));
        }
        for (slot, release) in self.ids.take_released() {
            self.crew.give(slot, release);
        }
        let ids = &self.ids;
        self.crew.dispatch(|run| {
            let named = run.batch.ids().iter();
            let named = named.filter_map(|(place, id)| Some((*place, ids.name(*id)?)));
            named.collect()
        });
        std::mem::take(&mut self.crew.effects)
    }
}
