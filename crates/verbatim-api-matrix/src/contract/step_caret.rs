//! `step Caret` as a remote program: a selection, and a caret with none.

use verbatim_protocol::peer::batch::{Caret, Done, Op, StepOutcome, Subject};
use verbatim_protocol::peer::ids::TextNodeRef;

use super::check;
use crate::common::{Api, MockApp};

fn caret(subject: Subject<TextNodeRef>) -> Op {
    Op::from(Caret {
        subject,
        char_offset: true,
    })
}

/// The program reads a selection, its ends and the characters before the
/// caret, and a caret with nothing selected, as the calls do.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("caret notes 2 8");
    let outcomes = check(&app, |node| vec![caret(node())]);
    let [StepOutcome::Done(Done::Caret(selected))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let Some(selection) = &selected.selection else {
        panic!("nothing is selected: {selected:?}");
    };
    // Its start, character 2, is not the text's.
    assert!(!selection.at_text_start, "{selected:?}");
    assert_eq!(selected.offsets, None);
    assert_eq!(selected.char_offset, Some(2));
    app.apply("caret notes 3");
    let outcomes = check(&app, |node| vec![caret(node())]);
    let [StepOutcome::Done(Done::Caret(collapsed))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert!(collapsed.selection.is_none(), "{collapsed:?}");
    assert_eq!(collapsed.offsets, None);
    assert_eq!(collapsed.char_offset, Some(3));
}
