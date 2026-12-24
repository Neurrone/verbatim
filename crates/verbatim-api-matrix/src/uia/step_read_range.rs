//! `step ReadRange` through UI Automation, by calls: the text between two
//! points of a node of mockapp's fixture.

use verbatim_protocol::peer::batch::{
    Caret, Done, Op, Point, PointOf, ReadRange, StepOutcome, StepPlace, StepRefusal,
};

use crate::common::{Api, Child, MockApp, Reached, Reader, after_gone, answer, hung, reached};

/// `node`'s text from `start` to `end`.
fn range(node: &Reached, start: Point, end: Point) -> Op {
    Op::from(ReadRange {
        subject: node.text(),
        start,
        end,
        through: None,
        trim: false,
    })
}

/// `node`'s whole text.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the shape the shared helpers take"
)]
fn whole(node: Reached) -> Op {
    range(&node, Point::Start, Point::End)
}

/// The text `outcome` read, uncut.
#[track_caller]
fn text_of(outcome: Option<&StepOutcome>) -> &str {
    let Some(StepOutcome::Done(Done::ReadRange(read))) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(!read.truncated, "{read:?}");
    &read.text
}

/// The whole text, and the text between the ends of the selection a caret
/// read found.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = answer(&app, Child::Notes, whole);
    assert_eq!(text_of(Some(&outcome)), "alpha line\nbeta line\n");
    app.apply("caret notes 2 8");
    let mut reader = Reader::new();
    let (node, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let at = |of| Point::Of(StepPlace(0), of);
    let mut outcomes = reader.keep(vec![
        Op::from(Caret {
            subject: node.text(),
            char_offset: false,
        }),
        range(
            &node,
            at(PointOf::SelectionStart),
            at(PointOf::SelectionEnd),
        ),
    ]);
    assert_eq!(text_of(outcomes.get(1)), "pha li");
    reader.release_all(&mut [&mut outcomes, &mut kept]);
}

/// UI Automation answers a gone element's text pattern as none, so the step
/// is refused as on an element with no text.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, whole);
    assert!(
        matches!(outcome, StepOutcome::Refused(StepRefusal::NoText)),
        "{outcome:?}"
    );
}

/// A worker abandoned while the application holds its call answers once the
/// call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = hung(&mut app, Child::Notes, whole);
    assert_eq!(held, "FragmentRoot");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
