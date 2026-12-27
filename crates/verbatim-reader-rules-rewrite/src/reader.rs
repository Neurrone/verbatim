//! What both readers' roots are made of: their workers, the objects Core
//! holds ids of, and their messages to Core.

use std::fmt::Debug;

use verbatim_model::TraceId;
use verbatim_protocol::peer::batch::{Results, Vitals};
use verbatim_protocol::peer::recording::ToReader;
use verbatim_protocol::peer::{
    CancelReason, Handled, HeldView, Id, NamesIds, Outcome as Ending, ReaderRef, RequestNumber,
    Spent, Token,
};

use crate::arena::Names;
use crate::crew::{Crew, Posted, Retired, Retirement, Slot, WorkerId};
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
    /// Start or stop recording, as Core says.
    Recording(ToReader),
    /// Log something that was dropped, with the trace it was of.
    Log(Option<TraceId>, &'static str),
    /// Log a defect: something only a bug in the reader brings about, which
    /// is dropped, with the trace it was of.
    Defect(Option<TraceId>, &'static str),
    /// Log that a worker's job panicked, a defect of the worker's, which its catch
    /// told: none that the root found.
    JobPanicked,
}

/// A root's state, as a simulation checks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    /// The ids Core may hold, with whether each one's object is lost.
    pub ids: Vec<(Id, bool)>,
    /// How far its messages to Core were sent; none while one waits.
    pub sent: Option<Handled>,
    /// How its process is.
    pub vitals: Vitals,
}

/// The parts of a reader's root, which writes Core messages `M`, its role.
/// Its saved form holds the outbox's data, the messages waiting with how
/// far Core has stepped, and nothing of their delivery
/// ([`crate::saved`]).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "E: serde::Serialize, M: serde::Serialize",
    deserialize = "E: crate::saved::Element, M: serde::de::DeserializeOwned"
))]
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
    /// (ADR 0011, "Logging and latency").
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
    /// of it. A foreground stop of a running request retires its worker as
    /// stuck, while its slot may abandon one more.
    pub fn cancel(&mut self, number: RequestNumber, reason: CancelReason) {
        self.outbox.cancel(number, &mut self.ids);
        if let Some(worker) = self.crew.withdraw(number, reason) {
            self.retire(worker, Retired::Stuck);
        }
    }

    /// The one transition that retires a worker, for a panic in its job or
    /// a foreground stop's abandonment
    /// (`books/dev/src/explanation/design/containment.md`, "A panic in a
    /// reader"), keyed by the worker and acting only on the worker a post
    /// holds now: the crew's retirement and the loss of every id the worker
    /// kept, together, so that no later batch is routed to the new worker by
    /// an id it does not have. A panicked job's request that Core awaits is
    /// answered plain `Ended`, and given back, for a root that keeps a
    /// record of it; the panic is logged as a defect.
    pub fn retire(&mut self, worker: WorkerId, why: Retired) -> Option<RequestNumber> {
        if why == Retired::Panicked {
            self.effect(Effect::JobPanicked);
        }
        match self.crew.retire(worker, why) {
            Retirement::AtPost { answered } => {
                self.ids.lose_worker(worker);
                if let Some(number) = answered {
                    self.end(number, Ending::Ended, Spent::NoWorker);
                }
                answered
            }
            Retirement::AtNoPost => None,
        }
    }

    /// Its state.
    #[must_use]
    pub fn dump(&self) -> Dump {
        Dump {
            ids: self.ids.all().collect(),
            sent: self.outbox.all_sent(),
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
    use crate::crew::{Retired, WorkerId};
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

    /// Each effect in short: whom it names, and a request's number.
    fn kinds(effects: &[Effect<String, FromOutpost>]) -> Vec<String> {
        effects
            .iter()
            .map(|effect| match effect {
                Effect::Start(worker) => format!("start {}", worker.get()),
                Effect::End(worker, _) => format!("end {}", worker.get()),
                Effect::Abandon(worker) => format!("abandon {}", worker.get()),
                Effect::Job(posted, Job::Steps(run), _) => {
                    format!("job {} on {}", run.number.0, posted.worker().get())
                }
                Effect::Send(FromOutpost::Answer(answer)) => {
                    format!("answer {} {:?}", answer.number.0, answer.outcome)
                }
                Effect::Defect(_, what) => format!("defect: {what}"),
                Effect::JobPanicked => PANICKED.to_owned(),
                other @ (Effect::Send(_)
                | Effect::Job(..)
                | Effect::Own(_)
                | Effect::ReleaseOnRegistration(_)
                | Effect::Recording(_)
                | Effect::Log(..)) => format!("{other:?}"),
            })
            .collect()
    }

    const PANICKED: &str = "job panicked";

    /// A running job's panic answers its request `Ended`, ends its worker
    /// uncounted and gives the waiting job to the new worker.
    #[test]
    fn a_running_jobs_panic_answers_it_ended_and_replaces_its_worker_uncounted() {
        let mut reader = running();
        let answered = reader.retire(WorkerId::mint(0), Retired::Panicked);
        assert_eq!(answered, Some(request(1)));
        assert_eq!(
            kinds(&reader.finish()),
            [PANICKED, "start 1", "end 0", "answer 1 Ended", "job 2 on 1"]
        );
        assert_eq!(reader.vitals().abandoned, 0);
    }

    /// A running job's foreground stop abandons its worker, counted.
    #[test]
    fn a_running_jobs_foreground_stop_abandons_its_worker_counted() {
        let mut reader = running();
        reader.cancel(request(1), CancelReason::ForegroundStop);
        assert_eq!(
            kinds(&reader.finish()),
            ["start 1", "abandon 0", "job 2 on 1"]
        );
        assert_eq!(reader.vitals().abandoned, 1);
    }

    /// A withdrawn job's panic answers nothing, since Core awaits it no
    /// more; its foreground stop still abandons its worker.
    #[test]
    fn a_withdrawn_jobs_panic_answers_nothing_and_its_stop_abandons() {
        let mut reader = running();
        reader.cancel(request(1), CancelReason::Withdrawn);
        assert_eq!(reader.retire(WorkerId::mint(0), Retired::Panicked), None);
        assert_eq!(
            kinds(&reader.finish()),
            [PANICKED, "start 1", "end 0", "job 2 on 1"]
        );
        assert_eq!(reader.vitals().abandoned, 0);
        let mut reader = running();
        reader.cancel(request(1), CancelReason::Withdrawn);
        reader.cancel(request(1), CancelReason::ForegroundStop);
        assert_eq!(
            kinds(&reader.finish()),
            ["start 1", "abandon 0", "job 2 on 1"]
        );
        assert_eq!(reader.vitals().abandoned, 1);
    }

    /// An abandoned worker's panic ends it and lowers the count, and a
    /// second foreground stop of its job abandons nothing more.
    #[test]
    fn an_abandoned_jobs_panic_ends_its_worker_and_a_second_stop_does_nothing() {
        let mut reader = running();
        reader.cancel(request(1), CancelReason::ForegroundStop);
        reader.finish();
        reader.cancel(request(1), CancelReason::ForegroundStop);
        assert!(reader.finish().is_empty());
        assert_eq!(reader.vitals().abandoned, 1);
        assert_eq!(reader.retire(WorkerId::mint(0), Retired::Panicked), None);
        assert_eq!(kinds(&reader.finish()), [PANICKED, "end 0"]);
        assert_eq!(reader.vitals().abandoned, 0);
    }

    /// Core's foreground stop and the worker's panic, stepped in either
    /// order: stopped first, the panic only ends the abandoned worker, and
    /// the new worker and its job are untouched; panicked first, the request
    /// is answered once, and the stop finds no job.
    #[test]
    fn a_stop_and_a_panic_of_one_job_in_either_order_answer_it_once() {
        let mut reader = running();
        reader.cancel(request(1), CancelReason::ForegroundStop);
        assert_eq!(
            kinds(&reader.finish()),
            ["start 1", "abandon 0", "job 2 on 1"]
        );
        assert_eq!(reader.retire(WorkerId::mint(0), Retired::Panicked), None);
        assert_eq!(kinds(&reader.finish()), [PANICKED, "end 0"]);
        let slot = reader.crew.posted(WorkerId::mint(1));
        assert_eq!(
            slot.map(|slot| reader.crew.requests(slot)),
            Some(vec![request(2)])
        );
        assert_eq!(reader.vitals().abandoned, 0);

        let mut reader = running();
        assert_eq!(
            reader.retire(WorkerId::mint(0), Retired::Panicked),
            Some(request(1))
        );
        assert_eq!(
            kinds(&reader.finish()),
            [PANICKED, "start 1", "end 0", "answer 1 Ended", "job 2 on 1"]
        );
        reader.cancel(request(1), CancelReason::ForegroundStop);
        assert!(reader.finish().is_empty());
        assert_eq!(reader.vitals().abandoned, 0);
    }

    #[test]
    fn a_withdrawn_running_job_and_a_stopped_waiting_one_abandon_nothing() {
        let mut reader = running();
        reader.cancel(request(2), CancelReason::ForegroundStop);
        reader.cancel(request(1), CancelReason::Withdrawn);
        assert_eq!(text(&reader.finish()), "[]");
    }
}
