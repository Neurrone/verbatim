//! The reader a test registers, reads and answers with.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::batch::{Op, StepOutcome, Subject};
use verbatim_protocol::peer::{CoreRef, MsaaNodeRef, NamesIds, NodeRef, UiaNode};
use verbatim_protocol::peer::{FromOutpost, RequestNumber};
use verbatim_reader_live::reader::events::{Hearing, Registering};
use verbatim_reader_live::reader::platform::Element;
use verbatim_reader_live::reader::worker::InTurn;
use verbatim_reader_process::registration::Asked;
use verbatim_reader_process::registration::FollowHeard;
use verbatim_reader_process::role::FollowRegistered;
use verbatim_reader_process::shell::Item;
use verbatim_recording::recorder::testing::by;
use verbatim_win32::calls;
use verbatim_win32::threads::Mta;

use super::worker::OnWorker;
use super::{
    Child, Deliver, Driver, Job, MockApp, Outcome, WAIT, batch, follow_as, node_of, quiet, reached,
    registering, run_of,
};

/// A worker on a thread of its own ([`OnWorker`]), which runs each batch
/// as one job and then releases everything its answer named, so that each
/// test ends with the worker's arena empty; and the process's registration
/// thread, whose registrations' callbacks share its hearing, made on the
/// test's thread, in the apartment.
pub struct Reader {
    pub worker: OnWorker,
    hearing: Option<Hearing<FollowHeard<Element>>>,
    registering: Option<Registering<FromOutpost>>,
    answers: mpsc::Receiver<FollowRegistered>,
    mta: Option<Mta>,
}

impl Reader {
    /// A worker that keeps nothing yet, and registers nothing.
    pub fn new() -> Self {
        Self::hearing(quiet())
    }

    /// A worker that keeps nothing yet, whose registrations' callbacks hand
    /// what they heard to `deliver`.
    pub fn delivering(deliver: Deliver) -> Self {
        Self::hearing(Hearing::new(
            deliver,
            verbatim_protocol::peer::fixtures::TRACE.origin(),
            verbatim_recording::recorder::unrecorded(),
        ))
    }

    fn hearing(hearing: Hearing<FollowHeard<Element>>) -> Self {
        let mta = Mta::join().expect("the thread joins the apartment");
        let (answered, answers) = mpsc::channel();
        let registering = Registering::start(
            &hearing,
            // A panicked item is logged as a defect, and its answer never
            // comes, which fails the test that waits for it.
            move |item, _: &InTurn<'_>| {
                if let Item::Answered(made) = item {
                    // The test may have stopped waiting.
                    let _ = answered.send(made);
                }
            },
        )
        .expect("the registration thread starts");
        Self {
            worker: OnWorker::start(verbatim_recording::recorder::unrecorded()),
            hearing: Some(hearing),
            registering: Some(registering),
            answers,
            mta: Some(mta),
        }
    }

    /// Has the registration thread register what a follow's job found, as
    /// the shell does; its one answer comes to [`Self::answers`].
    pub fn registers(&self, opened: Outcome) {
        self.registering()
            .ask(Asked::register(registering(opened)), &by());
    }

    /// The registration thread's answers, in the order asked.
    pub const fn answers(&self) -> &mpsc::Receiver<FollowRegistered> {
        &self.answers
    }

    /// The same, waiting for its answer.
    pub fn register(&self, opened: Outcome) -> FollowRegistered {
        self.registers(opened);
        self.answers
            .recv_timeout(WAIT)
            .expect("the registration thread answers")
    }

    /// Moves the focus of `app`, whose window is in front, to `child` and
    /// follows it under `number`; the follow stays when the focus moves on.
    /// Gives what names the element kept, to be released.
    pub fn follow_focus(
        &mut self,
        app: &mut MockApp,
        child: Child,
        number: u64,
    ) -> Vec<StepOutcome> {
        app.focus_child(child);
        let (node, kept) = reached(app, child, |steps| self.keep(steps));
        let (node, _) = node_of(&mut |steps| self.keep(steps), &node);
        let opened = self.run(follow_as(&node, number));
        assert_eq!(self.register(opened).made, Ok(()), "{child:?}'s follow");
        kept
    }

    /// Has the registration thread remove the follow `number`'s
    /// registrations.
    pub fn unregister(&self, number: RequestNumber) {
        self.registering().ask(Asked::unregister(number), &by());
    }

    fn registering(&self) -> &Registering<FromOutpost> {
        self.registering.as_ref().expect("held until dropped")
    }

    /// Runs `job` on the worker.
    pub fn run(&mut self, job: Job) -> Outcome {
        self.worker.run(job).0
    }

    /// Runs `steps` as one batch, keeping what their answers name until
    /// [`Self::release`].
    pub fn keep(&mut self, steps: Vec<Op>) -> Vec<StepOutcome> {
        let job = Job::Steps(run_of(1, batch(steps)));
        match self.worker.run(job).0 {
            Outcome::Ran(run) => run.finish(),
            outcome @ (Outcome::Own(_) | Outcome::Done | Outcome::Abandoned(_)) => {
                panic!("a batch's job gave {outcome:?}")
            }
        }
    }

    /// What `step` answers, run by `way`. No instruction is counted, which doubles
    /// what a program executes.
    pub fn measured(&self, step: Op, mut way: Driver) -> Measured {
        let (tell, told) = mpsc::channel();
        let drive: Driver = Box::new(move |platform, segment| {
            let (before, began) = (calls::peek(), Instant::now());
            let ran = way(platform, segment);
            let spent = (calls::peek().uia - before.uia, began.elapsed());
            tell.send(spent).expect("the test's thread waits");
            ran
        });
        let run = run_of(1, batch(vec![step]));
        let Outcome::Ran(run) = self.worker.run_uncounted(run, drive) else {
            panic!("the step did not run");
        };
        let outcome = run.finish().pop().expect("the step's outcome");
        let (calls, took) = told.recv().expect("the step ran");
        Measured {
            outcome,
            calls,
            took,
        }
    }

    /// Releases what `outcomes` name, and checks that the worker keeps
    /// nothing after.
    pub fn release(&mut self, outcomes: &mut Vec<StepOutcome>) {
        self.release_all(&mut [outcomes]);
    }

    /// Releases what each of `sets` names, and checks that the worker
    /// keeps nothing after.
    pub fn release_all(&mut self, sets: &mut [&mut Vec<StepOutcome>]) {
        let mut ids = Vec::new();
        for outcomes in sets.iter_mut() {
            outcomes.names_ids(&mut |named| ids.push(named.id()));
        }
        let (_, kept) = self.worker.run(Job::Release(ids, Vec::new()));
        assert_eq!(kept, 0, "the worker's arena after the test");
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(registering) = self.registering.take() {
            registering.end();
        }
        drop(self.hearing.take());
        if let Some(mta) = self.mta.take() {
            mta.leave();
        }
    }
}

/// What a step answered, the calls into the application it made, and its time.
pub struct Measured {
    pub outcome: StepOutcome,
    pub calls: u32,
    pub took: Duration,
}

/// The provider API a test calls through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    /// UI Automation.
    Uia,
    /// MSAA.
    Msaa,
}

impl Api {
    /// `window`'s own object through this API.
    pub fn window(self, window: WindowHandle) -> Subject<NodeRef> {
        match self {
            Self::Uia => Subject::<CoreRef<UiaNode>>::window(window).into(),
            Self::Msaa => Subject::<MsaaNodeRef>::window(window).into(),
        }
    }
}
