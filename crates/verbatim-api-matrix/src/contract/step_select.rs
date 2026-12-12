//! `step Select` as a remote program, which ends its program.

use verbatim_protocol::peer::batch::{Caret, Done, Op, Point, Select, StepOutcome};

use super::check;
use crate::common::{Api, MockApp};

/// The program selects the whole text; the caret read after it, in a
/// program of its own, finds the selection.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("caret notes 3");
    let outcomes = check(&app, |node| {
        vec![
            Op::from(Select {
                subject: node(),
                start: Point::Start,
                end: Point::End,
                through: None,
            }),
            Op::from(Caret {
                subject: node(),
                char_offset: true,
            }),
        ]
    });
    let [
        StepOutcome::Done(Done::Select(_)),
        StepOutcome::Done(Done::Caret(caret)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let Some(selection) = &caret.selection else {
        panic!("nothing is selected: {caret:?}");
    };
    // The whole text, from its start.
    assert!(selection.at_text_start, "{caret:?}");
    assert_eq!(caret.offsets, None);
    assert_eq!(caret.char_offset, Some(0));
}
