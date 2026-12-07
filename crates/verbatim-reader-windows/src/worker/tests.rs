use std::sync::mpsc;

use verbatim_model::WindowHandle;
use verbatim_model::peer::Bound;
use verbatim_model::peer::batch::{Batch, BatchStep, Op, Read, Redirect, StepOutcome, Subject};
use verbatim_model::peer::fixtures::request;
use verbatim_model::property::PropertyId;
use verbatim_model::request::MsaaIds;
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::{Job, Outcome};

use super::{Done, Lease, ToWorker, spawn};
use crate::events::Hearing;
use crate::platform::CallsOnly;

/// A shared client whose callbacks hand their events to no one: these
/// tests register nothing.
fn hearing() -> Hearing {
    let mta = verbatim_uia::Mta::join().expect("the apartment");
    Hearing::new(&mta, std::sync::Arc::new(|_| {})).expect("a shared client")
}

/// Two reads of the desktop window's client object's name.
fn reads() -> Job<crate::platform::Element> {
    const OBJID_CLIENT: i32 = -4;
    let ids = MsaaIds {
        window: WindowHandle::from(verbatim_win32::window::desktop_window()),
        object: OBJID_CLIENT,
        child: 0,
    };
    let read = || BatchStep {
        op: Op::Read(Box::new(Read {
            subject: Subject::Msaa {
                ids,
                redirect: Redirect::No,
            },
            set: vec![PropertyId::Name],
        })),
        when: None,
    };
    let batch = Batch::new(vec![read(), read()]).expect("a batch");
    Job::Steps(Run::new(request(1), Bound::Open, batch))
}

/// What worker 7 answers for the reads, with its lease held or let go
/// before they run.
fn ran(held: bool) -> Vec<StepOutcome> {
    let (lease, leased) = Lease::new();
    let (to, jobs) = mpsc::channel();
    let (answers, answered) = mpsc::channel();
    let send = move |id: WorkerId, outcome| answers.send((id, outcome)).expect("the test waits");
    let thread = spawn(WorkerId(7), (CallsOnly, hearing()), leased, jobs, send).expect("a thread");
    let lease = held.then_some(lease);
    to.send(ToWorker::Job(reads(), Names::new()))
        .expect("the worker waits");
    let (id, done) = answered.recv().expect("an answer");
    assert_eq!(id, WorkerId(7));
    let Done::Ran(Outcome::Ran(run)) = done else {
        panic!("{done:?}");
    };
    to.send(ToWorker::End(Outcome::Done))
        .expect("the worker waits");
    thread.join().expect("the worker ends");
    drop(lease);
    run.finish()
}

/// A worker whose lease the root let go of makes none of its job's calls:
/// each step fails at its first, and the same job with the lease held
/// reads the desktop's client object.
#[test]
fn an_abandoned_worker_makes_no_further_call() {
    let refused = ran(false);
    assert!(
        matches!(
            refused.as_slice(),
            [StepOutcome::Failed, StepOutcome::Failed]
        ),
        "{refused:?}"
    );
    let held = ran(true);
    assert!(
        held.iter().all(|step| matches!(step, StepOutcome::Done(_))),
        "{held:?}"
    );
}
