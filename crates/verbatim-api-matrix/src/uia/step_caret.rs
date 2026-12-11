//! `step Caret` through UI Automation: the text of a node of mockapp's
//! fixture.

use verbatim_protocol::peer::batch::{Done, StepOutcome, StepRefusal};

use crate::common::{Api, Child, MockApp, after_gone, answer, caret, hung};

/// The fixture's text: the caret at the text's start, nothing selected.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    let outcome = answer(&app, Child::Notes, caret);
    let StepOutcome::Done(Done::Caret(at)) = &outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(
        (at.char_offset, at.selection.is_none(), at.offsets),
        (Some(0), true, None)
    );
}

/// UI Automation answers a gone element's text pattern as none, so the
/// step is refused as on an element with no text.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, caret);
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
    let (held, outcome) = hung(&mut app, Child::Notes, caret);
    assert_eq!(held, "FragmentRoot");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
