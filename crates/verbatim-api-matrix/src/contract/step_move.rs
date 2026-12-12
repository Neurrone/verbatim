//! `step Move` as a remote program: by a line, then to the end from where
//! the first move landed, in the same program.

use verbatim_model::{TextMovement, TextUnit};
use verbatim_protocol::peer::batch::{Done, Move, Op, Point, PointOf, StepOutcome, StepPlace};

use super::check;
use crate::common::{Api, MockApp};

/// The program moves a line on from the start, and to the text's end
/// from there, as the calls do.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    let app = MockApp::start(Api::Uia);
    let outcomes = check(&app, |node| {
        vec![
            Op::from(Move {
                subject: node(),
                at: Point::Start,
                movement: TextMovement {
                    unit: TextUnit::Line,
                    count: 1,
                },
                char_offset: true,
            }),
            Op::from(Move {
                subject: node(),
                at: Point::Of(StepPlace(0), PointOf::Moved),
                movement: TextMovement {
                    unit: TextUnit::Document,
                    count: 1,
                },
                char_offset: false,
            }),
        ]
    });
    let moved: Vec<(i32, Option<u32>)> = outcomes
        .iter()
        .filter_map(|outcome| match outcome {
            StepOutcome::Done(Done::Move(moved)) => Some((moved.moved, moved.char_offset)),
            StepOutcome::Done(_)
            | StepOutcome::Refused(_)
            | StepOutcome::NotThere(_)
            | StepOutcome::Failed(_)
            | StepOutcome::Skipped => None,
        })
        .collect();
    assert_eq!(moved, [(1, Some(11)), (1, None)], "{outcomes:?}");
}
