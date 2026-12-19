//! `step ReadText` by window messages: the edit source's line, word and
//! character on real edit controls, by NVDA's line rule over
//! `EM_LINEFROMCHAR`, `EM_LINEINDEX` and `EM_LINELENGTH`, a word by
//! `verbatim-text`'s segmentation and a character by Uniscribe's breaks over
//! the line.

use verbatim_model::{TextDetails, TextUnit};
use verbatim_protocol::peer::TextNodeRef;
use verbatim_protocol::peer::batch::{
    Done, Op, Point, PointOf, ReadText, StepOutcome, StepPlace, Subject,
};

use super::{TEXT, classic_edit, client, first, held, object};
use crate::common::{Reader, TextBox, caret};

/// The `unit` at `at` of `subject`'s text, with its character offset.
fn unit_at(subject: Subject<TextNodeRef>, at: Point, unit: TextUnit) -> Op {
    Op::from(ReadText {
        subject,
        at,
        movement: None,
        unit,
        count: 1,
        details: TextDetails::NONE,
        whole: false,
        trim: false,
        char_offset: true,
    })
}

/// At the caret in the last line: the line, its start's offset, the word
/// and the character.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let (mut app, edit) = classic_edit();
    app.apply("caret notes 8 8");
    let at = || Point::Of(StepPlace(1), PointOf::Caret);
    let mut reader = Reader::new();
    let mut outcomes = reader.keep(vec![
        client(edit),
        caret(first()),
        unit_at(first(), at(), TextUnit::Line),
        unit_at(first(), at(), TextUnit::Word),
        unit_at(first(), at(), TextUnit::Character),
    ]);
    let read: Vec<(String, u32, Option<u32>)> = outcomes[2..]
        .iter()
        .map(|outcome| {
            let StepOutcome::Done(Done::ReadText(chunks)) = outcome else {
                panic!("{outcome:?}");
            };
            let chunk = chunks.chunks.first();
            (chunk.text.clone(), chunk.offset, chunks.char_offset)
        })
        .collect();
    assert_eq!(
        read,
        [
            ("Second".to_owned(), 1, Some(7)),
            ("Second".to_owned(), 1, Some(7)),
            ("e".to_owned(), 0, Some(8)),
        ],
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
    let line = unit_at(Subject::from(&edit), Point::Start, TextUnit::Line);
    let mut outcomes = reader.keep(vec![line]);
    assert!(
        matches!(outcomes.first(), Some(StepOutcome::NotThere(_))),
        "{outcomes:?}"
    );
    reader.release_all(&mut [&mut kept, &mut outcomes]);
}

/// A worker abandoned while the control holds the line rule's first send,
/// `EM_LINEFROMCHAR`, answers once the send returns, and sends nothing
/// after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let (held, outcome) = held(|subject| unit_at(subject, Point::Start, TextUnit::Line));
    assert_eq!(held, "EM_LINEFROMCHAR");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
