//! `step ReadRange` as a remote program: the selection a caret read in
//! the same program found, and a range through the character at its end.

use verbatim_protocol::peer::batch::{
    Caret, Done, Op, Point, PointOf, ReadRange, StepOutcome, StepPlace, Through,
};

use super::check;
use crate::common::{Api, MockApp};

/// The program reads the selected text, and the text from the start
/// through the character the selection ends past, as the calls do.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("caret notes 2 8");
    let outcomes = check(&app, |node| {
        let at = |of| Point::Of(StepPlace(0), of);
        vec![
            Op::from(Caret {
                subject: node(),
                adopt: None,
                char_offset: false,
            }),
            Op::from(ReadRange {
                subject: node(),
                start: at(PointOf::SelectionStart),
                end: at(PointOf::SelectionEnd),
                through: None,
                trim: false,
            }),
            Op::from(ReadRange {
                subject: node(),
                start: Point::Start,
                end: at(PointOf::SelectionStart),
                through: Some(Through {
                    start: Point::Start,
                    end: at(PointOf::SelectionEnd),
                }),
                trim: false,
            }),
        ]
    });
    let texts: Vec<&str> = outcomes
        .iter()
        .filter_map(|outcome| match outcome {
            StepOutcome::Done(Done::ReadRange(read)) => Some(read.text.as_str()),
            StepOutcome::Done(_)
            | StepOutcome::Refused(_)
            | StepOutcome::NotThere(_)
            | StepOutcome::Failed(_)
            | StepOutcome::Skipped => None,
        })
        .collect();
    assert_eq!(texts, ["pha li", "alpha li"], "{outcomes:?}");
}
