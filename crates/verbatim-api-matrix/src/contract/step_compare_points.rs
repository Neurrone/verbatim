//! `step ComparePoints` as a remote program.

use verbatim_protocol::peer::batch::{
    Caret, ComparePoints, Done, Op, Order, Point, PointOf, StepOutcome, StepPlace, StepRefusal,
};

use super::{check, check_after};
use crate::common::{Api, MockApp, baseline, caret_pass};

/// The comparisons each outcome of `outcomes` that is one gives.
fn orders(outcomes: &[StepOutcome]) -> Vec<Order> {
    let order = |outcome: &StepOutcome| match outcome {
        StepOutcome::Done(Done::ComparePoints(order)) => Some(*order),
        StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped => None,
    };
    outcomes.iter().filter_map(order).collect()
}

/// The program compares the text's end with its start, and the start
/// with the caret a caret read in the same program found, as the calls
/// do; and one pass of a caret key's wait runs as one program: the caret,
/// its selection's ends against the selection a caret read held before the
/// key, each imported, and its line, as the calls read them, within the
/// instructions its steps declare (the pass's read cost). Two places that the
/// provider does not compare are an answer of the program, as of the calls.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("caret notes 3");
    let outcomes = check(&app, |node| {
        vec![
            Op::from(ComparePoints {
                subject: node(),
                point: Point::End,
                than: Point::Start,
            }),
            Op::from(Caret {
                subject: node(),
                char_offset: false,
            }),
            Op::from(ComparePoints {
                subject: node(),
                point: Point::Start,
                than: Point::Of(StepPlace(1), PointOf::Caret),
            }),
        ]
    });
    assert_eq!(
        orders(&outcomes),
        [Order::After, Order::Before],
        "{outcomes:?}"
    );
    let caret = |subject| {
        Op::from(Caret {
            subject,
            char_offset: false,
        })
    };
    let first = |node: &dyn Fn() -> _| vec![caret(node())];
    let outcomes = check_after(&app, first, |node, before| {
        caret_pass(node, &baseline(&before[0]))
    });
    assert_eq!(
        orders(&outcomes),
        [Order::Same, Order::Same],
        "{outcomes:?}"
    );
    drop(app);
    let outcomes = check(&MockApp::start_apart(), |node| {
        vec![Op::from(ComparePoints {
            subject: node(),
            point: Point::End,
            than: Point::Start,
        })]
    });
    assert!(
        matches!(
            outcomes.as_slice(),
            [StepOutcome::Refused(StepRefusal::OutsideText)]
        ),
        "{outcomes:?}"
    );
}
