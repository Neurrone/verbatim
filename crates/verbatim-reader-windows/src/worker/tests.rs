use std::sync::mpsc;

use verbatim_model::WindowHandle;
use verbatim_model::peer::FromListener;
use verbatim_model::peer::batch::{Batch, Op, Read, Redirect, StepOutcome, Subject};
use verbatim_model::peer::fixtures::request;
use verbatim_model::property::PropertyId;
use verbatim_model::request::MsaaIds;
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::{Job, Outcome};

use super::{Done, Lease, ToWorker, spawn};
use crate::platform::CallsOnly;

/// Two reads of the desktop window's client object's name.
fn reads() -> Job<crate::platform::Element, FromListener> {
    const OBJID_CLIENT: i32 = -4;
    let ids = MsaaIds {
        window: WindowHandle::from(verbatim_win32::window::desktop_window()),
        object: OBJID_CLIENT,
        child: 0,
    };
    let read = || {
        Op::from(Read {
            subject: Subject::Msaa {
                ids,
                redirect: Redirect::No,
            },
            set: vec![PropertyId::Name],
        })
    };
    let batch = Batch::new(vec![read(), read()]).expect("a batch");
    Job::Steps(Run::new(request(1), None, batch))
}

/// What worker 7 answers for the reads, with its lease held or let go
/// before they run.
fn ran(held: bool) -> Outcome<crate::platform::Element, FromListener> {
    let (lease, leased) = Lease::new();
    let (to, jobs) = mpsc::channel();
    let (answers, answered) = mpsc::channel();
    let send = move |id: WorkerId, outcome| answers.send((id, outcome)).expect("the test waits");
    let thread = spawn(WorkerId::mint(7), CallsOnly, leased, jobs, send).expect("a thread");
    let lease = held.then_some(lease);
    to.send(ToWorker::Job(reads(), Names::new()))
        .expect("the worker waits");
    let (id, done) = answered.recv().expect("an answer");
    assert_eq!(id, WorkerId::mint(7));
    let Done::Ran(outcome) = done else {
        panic!("{done:?}");
    };
    to.send(ToWorker::End(Outcome::Done))
        .expect("the worker waits");
    thread.join().expect("the worker ends");
    drop(lease);
    outcome
}

/// A worker whose lease the root let go of makes none of its job's calls:
/// its run stops at its first step's first call, which no step answers,
/// and the same job with the lease held reads the desktop's client object.
#[test]
fn an_abandoned_worker_makes_no_further_call() {
    let refused = ran(false);
    let Outcome::Abandoned(run) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(run.place(), 0, "no step is answered");
    let held = ran(true);
    let Outcome::Ran(run) = held else {
        panic!("{held:?}");
    };
    let held = run.finish();
    assert!(
        held.iter().all(|step| matches!(step, StepOutcome::Done(_))),
        "{held:?}"
    );
}
