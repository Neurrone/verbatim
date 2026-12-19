//! What both readers' roots are made of: their workers, the objects Core
//! holds ids of, and their messages to Core.

use std::fmt::Debug;

use verbatim_model::TraceId;
use verbatim_protocol::peer::batch::{Results, Vitals};
use verbatim_protocol::peer::{
    CancelReason, HeldView, Id, NamesIds, Outcome as Ending, ReaderRef, RequestNumber, Spent, Token,
};

use crate::arena::Names;
use crate::crew::{Crew, Posted, Slot, WorkerId};
use crate::ids::{Ids, Kept, Released};
use crate::outbox::Outbox;
use crate::platform::UnopenedElement;
use crate::role::Role;
use crate::run::Run;
use crate::worker::{Job, Outcome};

/// What a root asks of its process, which writes Core messages `M`, its
/// role.
#[derive(Debug)]
pub enum Effect<E: Debug, M: Role<E>> {
    /// Send Core a message.
    Send(M),
    /// Start a worker.
    Start(WorkerId),
    /// Give an idle worker a job, with the elements the root lends it.
    Job(Posted, Job<E, M>, Names<E>),
    /// End a worker, which lets go of this and then all it keeps.
    End(WorkerId, Outcome<E, M>),
    /// The root has abandoned this worker to a call that has not returned:
    /// once that call returns, its job makes no further call into the
    /// application. Its `End` still follows, and no job.
    Abandon(WorkerId),
    /// Ask what only this reader asks of its process.
    Own(M::Asks),
    /// Have the registration thread release elements that no worker keeps
    /// and no worker of their application can take: it may block, and is
    /// never abandoned.
    ReleaseOnRegistration(Vec<UnopenedElement<E>>),
    /// Log something that was dropped, with the trace it was of.
    Log(Option<TraceId>, &'static str),
    /// Log a defect: something only a bug in the reader brings about, which
    /// is dropped, with the trace it was of.
    Defect(Option<TraceId>, &'static str),
}

/// A root's state, as a simulation checks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    /// The ids Core may hold, with whether each one's object is lost.
    pub ids: Vec<(Id, bool)>,
    /// How its process is.
    pub vitals: Vitals,
}

/// The parts of a reader's root, which writes Core messages `M`, its role.
#[derive(Debug)]
pub struct Reader<E: Debug, M: Role<E>> {
    /// The objects Core holds ids of.
    pub ids: Ids<E>,
    /// Its workers.
    pub crew: Crew<E, M>,
    outbox: Outbox<M>,
}

impl<E: Debug, M: Role<E>> Default for Reader<E, M> {
    fn default() -> Self {
        Self {
            ids: Ids::default(),
            crew: Crew::default(),
            outbox: Outbox::default(),
        }
    }
}

impl<E: Clone + Debug, M: Role<E>> Reader<E, M> {
    /// Takes what Core holds, as each of its messages says.
    pub fn held(&mut self, view: &HeldView) {
        self.outbox.handled(view.handled);
        self.ids.view(view);
    }

    /// Tells Core `message`, in place of the event it supersedes.
    pub fn send(&mut self, message: M) {
        self.outbox.add(message, &mut self.ids);
    }

    /// Sends the message that tells `kept`, made from its reference.
    pub fn send_kept(&mut self, kept: Kept<E>, message: impl FnOnce(ReaderRef<Token>) -> M) {
        let token = self.ids.hold(kept);
        self.send(message(token));
    }

    /// Gives a request of steps its one ending, with what was spent on it
    /// (`books/dev/src/reference/adr/0011-logging-and-latency.md`, "Decisions").
    pub fn end(&mut self, number: RequestNumber, outcome: Ending<Results>, spent: Spent) {
        self.send(M::steps(number, outcome, spent));
    }

    /// Answers a batch whose every step has its outcome, with what was spent
    /// on it: the worker job that gave the last of them, or none when the
    /// root answered every step. Core now has what it names, and `slot`,
    /// whose worker it ran on, releases the rest.
    pub fn answer(&mut self, slot: Slot, mut run: Run, spent: Spent) {
        let number = run.number;
        let unnamed = run.unnamed();
        if !unnamed.is_empty() {
            self.crew.give(slot, Job::Release(unnamed, Vec::new()));
        }
        let mut steps = run.finish();
        let at = (slot, self.crew.worker(slot));
        steps.names_ids(&mut |named| self.ids.bring(at, (named.id(), named.window())));
        self.end(number, Ending::Result(Results { steps }), spent);
    }

    /// Takes back a request Core awaits no more, with what waits to be sent
    /// of it.
    pub fn cancel(&mut self, number: RequestNumber, reason: CancelReason) {
        self.outbox.cancel(number, &mut self.ids);
        if let Some(worker) = self.crew.withdraw(number, reason) {
            self.ids.lose_worker(worker);
            self.effect(Effect::Abandon(worker));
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

    /// What a `Ping` answers.
    #[must_use]
    pub fn vitals(&self) -> Vitals {
        Vitals {
            abandoned: self.crew.abandoned(),
        }
    }

    /// Asks something of its process.
    pub fn effect(&mut self, effect: Effect<E, M>) {
        self.crew.effects.push(effect);
    }

    /// Ends a step: sends what there is room for, releases what is let go,
    /// and gives each idle worker its next job.
    pub fn finish(&mut self) -> Vec<Effect<E, M>> {
        while let Some(answer) = self.outbox.next(&mut self.ids) {
            self.effect(Effect::Send(answer));
        }
        for (slot, released) in self.ids.take_released() {
            let release = match released {
                Released::Kept(id) => Job::Release(vec![id], Vec::new()),
                Released::Lent(element) => Job::Release(Vec::new(), vec![element]),
            };
            self.crew.give(slot, release);
        }
        let ids = &self.ids;
        self.crew.dispatch(|job| match job {
            Job::Steps(run) => ids.lent(run.ids()),
            Job::Own(own) => M::lent(own, ids),
            Job::Release(..) => Names::new(),
        });
        std::mem::take(&mut self.crew.effects)
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::batch::{Batch, Subject, Visible};
    use verbatim_protocol::peer::fixtures::{TRACE, request, sent, text};
    use verbatim_protocol::peer::{CancelReason, FromOutpost};

    use super::{Effect, Reader};
    use crate::crew::WorkerId;
    use crate::run::Run;
    use crate::worker::Job;

    /// A reader whose slot's worker 0 runs request 1, and has request 2
    /// waiting behind it.
    fn running() -> Reader<String, FromOutpost> {
        let mut reader = Reader::default();
        let slot = reader.crew.open();
        for number in [1, 2] {
            let subject = Subject::from(&sent::<verbatim_protocol::peer::UiaNode>(1, 1));
            let steps = vec![Visible { subject }.into()];
            let batch = Batch::new(steps, Vec::new()).expect("a batch");
            let run = Run::new(request(number), None, batch, TRACE);
            reader.crew.give(slot, Job::Steps(run));
        }
        let effects = reader.finish();
        let [
            Effect::Start(started),
            Effect::Job(posted, Job::Steps(run), _),
        ] = effects.as_slice()
        else {
            panic!("{effects:?}");
        };
        assert_eq!(*started, WorkerId::mint(0));
        assert_eq!(posted.worker(), WorkerId::mint(0));
        assert_eq!(run.number, request(1));
        reader
    }

    #[test]
    fn a_foreground_stop_of_a_running_job_abandons_its_worker() {
        let mut reader = running();
        reader.cancel(request(1), CancelReason::ForegroundStop);
        let effects = reader.finish();
        // The waiting request goes to the new worker, never to the one
        // abandoned.
        let [
            Effect::Start(started),
            Effect::Abandon(abandoned),
            Effect::Job(posted, Job::Steps(waiting), _),
        ] = effects.as_slice()
        else {
            panic!("{effects:?}");
        };
        assert_eq!(
            (*started, *abandoned),
            (WorkerId::mint(1), WorkerId::mint(0))
        );
        assert_eq!(posted.worker(), WorkerId::mint(1));
        assert_eq!(waiting.number, request(2));
    }

    #[test]
    fn a_withdrawn_running_job_and_a_stopped_waiting_one_abandon_nothing() {
        let mut reader = running();
        reader.cancel(request(2), CancelReason::ForegroundStop);
        reader.cancel(request(1), CancelReason::Withdrawn);
        assert_eq!(text(&reader.finish()), "[]");
    }
}
