//! `step ComparePoints` as a remote program.

use verbatim_model::peer::batch::{
    Caret, ComparePoints, Done, Op, Order, Point, PointOf, StepOutcome, StepPlace,
};

use super::check;
use crate::common::{Api, MockApp};

/// The program compares the text's end with its start, and the start
/// with the caret a caret read in the same program found, as the calls
/// do.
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
                adopt: None,
                char_offset: false,
            }),
            Op::from(ComparePoints {
                subject: node(),
                point: Point::Start,
                than: Point::Of(StepPlace(1), PointOf::Caret),
            }),
        ]
    });
    let orders: Vec<Order> = outcomes
        .iter()
        .filter_map(|outcome| match outcome {
            StepOutcome::Done(Done::ComparePoints(order)) => Some(*order),
            StepOutcome::Done(_)
            | StepOutcome::Refused(_)
            | StepOutcome::NotThere(_)
            | StepOutcome::Failed(_)
            | StepOutcome::Skipped => None,
        })
        .collect();
    assert_eq!(orders, [Order::After, Order::Before], "{outcomes:?}");
}
