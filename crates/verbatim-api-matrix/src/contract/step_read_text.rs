//! `step ReadText` as a remote program: units from the caret, after a
//! caret read in the same program, a span, and units after a movement.

use verbatim_model::peer::batch::{
    Caret, Done, Op, Point, PointOf, ReadText, StepOutcome, StepPlace, Subject,
};
use verbatim_model::{TextDetails, TextMovement, TextUnit};

use super::check;
use crate::common::{Api, MockApp};

fn read(subject: Subject, at: Point, (unit, count, whole): (TextUnit, u16, bool)) -> ReadText {
    ReadText {
        subject,
        at,
        movement: None,
        unit,
        count,
        details: TextDetails::NONE,
        whole,
        trim: false,
        char_offset: true,
    }
}

/// The program reads, as the calls do: the lines from the caret a caret
/// read before it in the same program found; two words as one span; and
/// characters after a movement from the end of the first read's line.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("caret notes 3");
    let outcomes = check(&app, |node| {
        let caret = Op::from(Caret {
            subject: node(),
            adopt: None,
            char_offset: false,
        });
        let at_caret = Point::Of(StepPlace(0), PointOf::Caret);
        let lines = read(node(), at_caret, (TextUnit::Line, 3, false));
        let words = read(node(), Point::Start, (TextUnit::Word, 2, true));
        let after = Point::Of(StepPlace(1), PointOf::ChunkEnd);
        let mut characters = read(node(), after, (TextUnit::Character, 3, false));
        characters.movement = Some(TextMovement {
            unit: TextUnit::Line,
            count: 1,
        });
        vec![
            caret,
            Op::from(lines),
            Op::from(words),
            Op::from(characters),
        ]
    });
    let texts: Vec<Vec<&str>> = outcomes
        .iter()
        .filter_map(|outcome| match outcome {
            StepOutcome::Done(Done::ReadText(read)) => Some(
                read.chunks
                    .iter()
                    .map(|chunk| chunk.text.as_str())
                    .collect(),
            ),
            StepOutcome::Done(_)
            | StepOutcome::Refused(_)
            | StepOutcome::NotThere(_)
            | StepOutcome::Failed(_)
            | StepOutcome::Skipped => None,
        })
        .collect();
    assert_eq!(texts.len(), 3, "{outcomes:?}");
    assert_eq!(texts[0].first(), Some(&"alpha line\n"), "{outcomes:?}");
}
