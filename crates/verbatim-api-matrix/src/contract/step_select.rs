//! `step Select` as a remote program, which ends its program.

use verbatim_protocol::peer::batch::{
    Done, Op, Point, PointOf, ReadRange, Select, SelectionEdge, StepOutcome, StepPlace,
};

use super::check_changed;
use crate::common::{Api, MockApp, baseline, caret};

/// The program selects a part of the text, held before the caret moved; the caret
/// and the text it selects, read after it in a program of their own, are that part.
/// No calls make the selection.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("caret notes 6 13");
    let moved = ["caret notes 3".to_owned()];
    let outcomes = check_changed(
        &mut app,
        |node| vec![caret(node())],
        &moved,
        |node, before| {
            let part = |end| Point::Baseline {
                baseline: baseline(&before[0]),
                end,
            };
            let selected = |of| Point::Of(StepPlace(1), of);
            vec![
                Op::from(Select {
                    subject: node(),
                    start: part(SelectionEdge::Start),
                    end: part(SelectionEdge::End),
                    through: None,
                }),
                caret(node()),
                Op::from(ReadRange {
                    subject: node(),
                    start: selected(PointOf::SelectionStart),
                    end: selected(PointOf::SelectionEnd),
                    through: None,
                    trim: false,
                }),
            ]
        },
    );
    let [
        StepOutcome::Done(Done::Select(_)),
        StepOutcome::Done(Done::Caret(caret)),
        StepOutcome::Done(Done::ReadRange(selected)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!(selected.text, "line\nbe");
    assert_eq!(caret.offsets, None);
    assert_eq!(caret.char_offset, Some(6));
}
