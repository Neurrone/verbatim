//! `step ReadText` through UI Automation: the text of a node of mockapp's
//! fixture.

use verbatim_model::TextUnit;
use verbatim_protocol::peer::batch::{Done, StepOutcome, StepRefusal};

use crate::common::{Api, Child, MockApp, after_gone, answer, hung, lines};

/// The fixture's text: the text's first two lines.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    let outcome = answer(&app, Child::Notes, lines);
    let StepOutcome::Done(Done::ReadText(read)) = &outcome else {
        panic!("{outcome:?}");
    };
    let read: Vec<(TextUnit, &str)> = read
        .chunks
        .iter()
        .map(|chunk| (chunk.unit, chunk.text.as_str()))
        .collect();
    assert_eq!(
        read,
        [
            (TextUnit::Line, "alpha line\n"),
            (TextUnit::Line, "beta line\n")
        ]
    );
}

/// UI Automation answers a gone element's text pattern as none, so the
/// step is refused as on an element with no text.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, lines);
    assert!(
        matches!(outcome, StepOutcome::Refused(StepRefusal::NoText)),
        "{outcome:?}"
    );
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = hung(&mut app, Child::Notes, lines);
    assert_eq!(held, "FragmentRoot");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
