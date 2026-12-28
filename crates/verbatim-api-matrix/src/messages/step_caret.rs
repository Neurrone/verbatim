//! `step Caret` by window messages: the edit source's `EM_GETSEL` on real
//! edit controls.

use verbatim_protocol::peer::TextNodeRef;
use verbatim_protocol::peer::batch::{Caret, Done, Op, StepOutcome, Subject};

use super::{TEXT, classic_edit, client, first, held, object};
use crate::common::{Reader, TextBox, caret};

/// The caret is the selection's start, its character offset that offset,
/// and the selection's ends held; the edit source fills no offsets yet.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let (mut app, edit) = classic_edit();
    app.apply("caret notes 8 10");
    let mut reader = Reader::new();
    let mut outcomes = reader.keep(vec![client(edit), caret(first())]);
    let Some(StepOutcome::Done(Done::Caret(at))) = outcomes.get(1) else {
        panic!("{outcomes:?}");
    };
    assert_eq!(
        (at.char_offset, at.selection.is_some(), at.offsets),
        (Some(8), true, None),
        "{TEXT:?}"
    );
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
    let mut outcomes = reader.keep(vec![caret(Subject::<TextNodeRef>::from(&edit))]);
    assert!(
        matches!(outcomes.first(), Some(StepOutcome::NotThere(_))),
        "{outcomes:?}"
    );
    reader.release_all(&mut [&mut kept, &mut outcomes]);
}

/// A worker abandoned while the control holds `EM_GETSEL` answers once
/// the send returns, and sends nothing after it. A step with its character
/// offset reads the text after `EM_GETSEL`, and that read is refused, which
/// stops the run there; one with none, as Core's caret steps send it
/// (`machinery/control.rs`, `NodePlan::caret`), has `EM_GETSEL` as its last call, so
/// it answers its caret once the send returns.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let (held_with, outcome) = held(caret);
    assert_eq!(held_with, "EM_GETSEL");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
    let (held_without, outcome) = held(|subject| {
        Op::from(Caret {
            subject,
            char_offset: false,
        })
    });
    assert_eq!(held_without, "EM_GETSEL");
    assert!(
        matches!(outcome, Some(StepOutcome::Done(Done::Caret(_)))),
        "the held step answers its caret: {outcome:?}"
    );
}
