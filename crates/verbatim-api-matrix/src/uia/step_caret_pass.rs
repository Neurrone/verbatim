//! One pass of a caret key's wait through UI Automation: the caret of a node of
//! mockapp's fixture, where its selection's ends lie against the selection a
//! caret step held before the key, and its line, as Core's caret job asks each
//! pass.

use verbatim_protocol::peer::batch::{Done, Order, StepOutcome, StepRefusal};
use verbatim_protocol::peer::fixtures::request;
use verbatim_reader_rules::run::Run;

use crate::common::{
    Api, Child, Job, MockApp, Outcome, Reader, abandoned, baseline, batch, caret, caret_pass,
    reached,
};

/// Where a pass found the selection's start and end against the held one.
fn orders(outcomes: &[StepOutcome]) -> [Order; 2] {
    let [
        StepOutcome::Done(Done::ComparePoints(start)),
        StepOutcome::Done(Done::ComparePoints(end)),
    ] = &outcomes[1..3]
    else {
        panic!("{outcomes:?}");
    };
    [*start, *end]
}

/// The caret where it was compares the same at both ends; moved, it lies
/// after the held selection, and the pass reads the line it is on.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start(Api::Uia);
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let mut held = reader.keep(vec![caret(subject.clone())]);
    let from = baseline(&held[0]);
    let mut unmoved = reader.keep(caret_pass(&|| subject.text(), &from));
    assert_eq!(orders(&unmoved), [Order::Same, Order::Same], "{unmoved:?}");
    app.apply("caret notes 3");
    let mut moved = reader.keep(caret_pass(&|| subject.text(), &from));
    assert_eq!(orders(&moved), [Order::After, Order::After], "{moved:?}");
    let StepOutcome::Done(Done::ReadText(line)) = &moved[3] else {
        panic!("{moved:?}");
    };
    assert_eq!(line.chunks.last().text(), "alpha line\n", "{moved:?}");
    reader.release_all(&mut [&mut unmoved, &mut moved, &mut held, &mut kept]);
}

/// UI Automation answers a gone element's text pattern as none, so the
/// pass's caret is refused as on an element with no text.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let mut held = reader.keep(vec![caret(subject.clone())]);
    let from = baseline(&held[0]);
    app.apply("disconnect notes");
    let mut passed = reader.keep(caret_pass(&|| subject.text(), &from));
    assert!(
        matches!(passed[0], StepOutcome::Refused(StepRefusal::NoText)),
        "{passed:?}"
    );
    reader.release_all(&mut [&mut passed, &mut held, &mut kept]);
}

/// A worker abandoned while the application holds a pass's call answers
/// once the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = abandoned(&mut app, Child::Notes, |run, subject| {
        let job = Job::Steps(Run::new(
            request(1),
            None,
            batch(vec![caret(subject.clone())]),
            verbatim_protocol::peer::fixtures::TRACE,
            verbatim_extension_rules::built_in_window_rules(),
            verbatim_reader_rules::run::AnswerPrograms::default(),
        ));
        let at = match run(job) {
            Outcome::Ran(run) => run.finish(),
            other @ (Outcome::Own(_) | Outcome::Done | Outcome::Abandoned(_)) => {
                panic!("the caret's job gave {other:?}")
            }
        };
        let pass = batch(caret_pass(&|| subject.text(), &baseline(&at[0])));
        Job::Steps(Run::new(
            request(2),
            None,
            pass,
            verbatim_protocol::peer::fixtures::TRACE,
            verbatim_extension_rules::built_in_window_rules(),
            verbatim_reader_rules::run::AnswerPrograms::default(),
        ))
    });
    assert_eq!(held, "FragmentRoot");
    // The call after the held one is refused, which stops the pass with
    // no step answered.
    let Outcome::Abandoned(run) = outcome else {
        panic!("the pass's job gave {outcome:?}");
    };
    let answered = run.finish();
    assert!(answered.is_empty(), "no step is answered: {answered:?}");
}
