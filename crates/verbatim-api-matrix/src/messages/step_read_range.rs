//! `step ReadRange` by window messages: the edit source's whole text on
//! real edit controls, by `WM_GETTEXTLENGTH` and `WM_GETTEXT`.

use verbatim_protocol::peer::TextNodeRef;
use verbatim_protocol::peer::batch::{Done, Op, Point, ReadRange, StepOutcome, Subject};

use super::{TEXT, classic_edit, client, first, held, object};
use crate::common::{Reader, TextBox};

/// `subject`'s text from its start to its end.
fn whole(subject: Subject<TextNodeRef>) -> Op {
    Op::from(ReadRange {
        subject,
        start: Point::Start,
        end: Point::End,
        through: None,
        trim: false,
    })
}

/// The whole text, uncut.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let (_app, edit) = classic_edit();
    let mut reader = Reader::new();
    let mut outcomes = reader.keep(vec![client(edit), whole(first())]);
    let Some(StepOutcome::Done(Done::ReadRange(range))) = outcomes.get(1) else {
        panic!("{outcomes:?}");
    };
    assert_eq!((range.text.as_str(), range.truncated), (TEXT, false));
    reader.release(&mut outcomes);
}

/// An edit control whose window has gone, its process ended, is not
/// there.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p verbatim-e2e`"]
fn gone() {
    let mut reader = Reader::new();
    let form = TextBox::start(TEXT);
    let mut kept = reader.keep(vec![client(form.edit())]);
    let edit = object(kept.first().expect("the read's outcome"));
    drop(form);
    let mut outcomes = reader.keep(vec![whole(Subject::from(&edit))]);
    assert!(
        matches!(outcomes.first(), Some(StepOutcome::NotThere(_))),
        "{outcomes:?}"
    );
    reader.release_all(&mut [&mut kept, &mut outcomes]);
}

/// A worker abandoned while the control holds the text's end's send,
/// `WM_GETTEXTLENGTH`, answers once the send returns, and sends nothing
/// after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let (held, outcome) = held(whole);
    assert_eq!(held, "WM_GETTEXTLENGTH");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
