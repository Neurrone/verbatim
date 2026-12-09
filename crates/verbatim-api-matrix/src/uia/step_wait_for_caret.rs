//! `step WaitForCaret` through UI Automation: a look for a caret key's
//! effect on a node of mockapp's fixture, against the selection a caret
//! step held.

use crate::common::{Job, Outcome};
use verbatim_model::peer::batch::{Done, StepOutcome, StepRefusal, Waited};
use verbatim_model::peer::fixtures::request;
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::{Look, OutpostJob};

use crate::common::{
    Api, Child, MockApp, Reader, abandoned, again, baseline, batch, caret, reached, wait_for_caret,
};

/// The caret where it was shows no effect by the wait's last look; moved,
/// it shows one.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start(Api::Uia);
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let mut held = reader.keep(vec![caret(again(&subject))]);
    let wait = || wait_for_caret(again(&subject), baseline(&held[0]));
    let mut unmoved = reader.look(vec![wait()], true);
    assert!(
        matches!(
            unmoved[..],
            [StepOutcome::Done(Done::WaitForCaret(Waited::Bound))]
        ),
        "{unmoved:?}"
    );
    app.apply("caret notes 3");
    let mut moved = reader.look(vec![wait()], true);
    assert!(
        matches!(
            moved[..],
            [StepOutcome::Done(Done::WaitForCaret(Waited::Effect))]
        ),
        "{moved:?}"
    );
    reader.release_all(&mut [&mut unmoved, &mut moved, &mut held, &mut kept]);
}

/// UI Automation answers a gone element's text pattern as none, so the
/// wait's last look is refused as on an element with no text.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let mut held = reader.keep(vec![caret(again(&subject))]);
    app.apply("disconnect notes");
    let mut looked = reader.look(vec![wait_for_caret(subject, baseline(&held[0]))], true);
    assert!(
        matches!(looked[..], [StepOutcome::Refused(StepRefusal::NoText)]),
        "{looked:?}"
    );
    reader.release_all(&mut [&mut looked, &mut held, &mut kept]);
}

/// A worker abandoned while the application holds its look's call answers
/// once the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = abandoned(&mut app, Child::Notes, |run, subject| {
        let job = Job::Steps(Run::new(
            request(1),
            None,
            batch(vec![caret(again(&subject))]),
        ));
        let at = match run(job) {
            Outcome::Ran(run) => run.finish(),
            other @ (Outcome::Own(_) | Outcome::Done | Outcome::Abandoned(_)) => {
                panic!("the caret's job gave {other:?}")
            }
        };
        let wait = batch(vec![wait_for_caret(subject, baseline(&at[0]))]);
        let look = Look {
            word: false,
            last: true,
        };
        Job::Own(OutpostJob::Look(Run::new(request(2), None, wait), look))
    });
    assert_eq!(held, "FragmentRoot");
    // The call after the held one is refused, which stops the look with
    // no step answered.
    let Outcome::Abandoned(run) = outcome else {
        panic!("the look's job gave {outcome:?}");
    };
    let answered = run.finish();
    assert!(answered.is_empty(), "no step is answered: {answered:?}");
}
