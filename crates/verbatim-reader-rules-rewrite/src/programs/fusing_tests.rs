//! Which steps a program may run, by what units, and which subjects it
//! imports once.

use verbatim_model::{TextDetails, TextMovement, TextUnit};
use verbatim_protocol::peer::batch::{
    self, BatchStep, Earlier, Holds, Op, OpKind, Point, Subject, TextCondition,
};
use verbatim_protocol::peer::fixtures::{focus_subject, sent};
use verbatim_protocol::peer::{CoreRef, Slot, TextNodeRef, Token, UiaNode};
use verbatim_windows_calls::api::uia::TextUnit as RangeUnit;

use super::{Fused, fusable, movable, movement, same};
use verbatim_windows_calls::api::program::{Movement, Reading};

/// UI Automation node `number`, the subject of a slot of type `R`.
fn node<R: Slot>(number: u64) -> Subject<R>
where
    Subject<CoreRef<UiaNode>>: Into<Subject<R>>,
{
    Subject::<CoreRef<UiaNode>>::from(&sent::<UiaNode>(number, 1)).into()
}

fn caret() -> batch::Caret {
    batch::Caret {
        subject: node(7),
        char_offset: false,
    }
}

fn read_text(unit: TextUnit, whole: bool, moved: Option<TextMovement>) -> Op {
    batch::ReadText {
        subject: node(7),
        at: Point::Start,
        movement: moved,
        unit,
        count: 1,
        details: TextDetails::NONE,
        whole,
        trim: false,
        char_offset: false,
    }
    .into()
}

fn moved(unit: TextUnit, count: i32) -> Op {
    batch::Move {
        subject: node(7),
        at: Point::Start,
        movement: TextMovement { unit, count },
        char_offset: false,
    }
    .into()
}

/// The units a `ReadText` of `step` reads, and how it moves first, when a
/// program may run it.
fn reads(step: &Op) -> Option<(Reading, Option<Movement>)> {
    match fusable(step)? {
        (
            Fused::ReadText {
                reading, movement, ..
            },
            row,
        ) => {
            assert_eq!(row.kind, OpKind::ReadText);
            Some((reading, movement))
        }
        _ => panic!("a ReadText is fused as one"),
    }
}

#[test]
fn a_caret_runs_in_a_program_unless_it_has_a_condition() {
    let plain = caret().into();
    let fused = fusable(&plain).expect("a plain caret");
    assert!(matches!(fused.0, Fused::Caret(_)));
    assert_eq!(fused.1.kind, OpKind::Caret);
    let when = Some(TextCondition {
        test: Holds::NotAfter {
            point: Point::Start,
            than: Point::End,
        },
        negated: false,
    });
    let step = BatchStep {
        step: caret(),
        when,
    };
    assert!(fusable(&step.into()).is_none());
}

#[test]
fn a_text_read_runs_in_a_program_by_units_it_has() {
    let line = RangeUnit::Line;
    assert_eq!(
        reads(&read_text(TextUnit::Line, false, None)),
        Some((Reading::Units(line), None))
    );
    assert_eq!(
        reads(&read_text(TextUnit::Line, true, None)),
        Some((Reading::Span(line), None))
    );
    // The document is a span's unit, never one read unit by unit.
    assert_eq!(
        reads(&read_text(TextUnit::Document, true, None)),
        Some((Reading::Span(RangeUnit::Document), None))
    );
    assert_eq!(reads(&read_text(TextUnit::Document, false, None)), None);
    // UI Automation has no sentence.
    assert_eq!(reads(&read_text(TextUnit::Sentence, false, None)), None);
    assert_eq!(reads(&read_text(TextUnit::Sentence, true, None)), None);
    let by = |unit, count| Some(TextMovement { unit, count });
    assert_eq!(
        reads(&read_text(TextUnit::Line, false, by(TextUnit::Word, -2))),
        Some((
            Reading::Units(line),
            Some(Movement {
                unit: RangeUnit::Word,
                count: -2
            })
        ))
    );
    assert_eq!(
        reads(&read_text(TextUnit::Line, false, by(TextUnit::Sentence, 1))),
        None
    );
}

#[test]
fn a_move_runs_in_a_program_by_a_unit_it_has_or_the_document() {
    let Some((Fused::Move { movement, .. }, row)) = fusable(&moved(TextUnit::Document, -1)) else {
        panic!("a move to the start is fused");
    };
    assert_eq!(row.kind, OpKind::Move);
    assert_eq!(
        movement,
        Movement {
            unit: RangeUnit::Document,
            count: -1
        }
    );
    assert!(fusable(&moved(TextUnit::Sentence, 1)).is_none());
}

#[test]
fn a_step_with_no_text_runs_by_calls() {
    let step = batch::TakeFocus { subject: node(7) };
    assert!(fusable(&step.into()).is_none());
}

#[test]
fn a_program_moves_by_ui_automations_units_and_the_document() {
    assert_eq!(movable(TextUnit::Document), Some(RangeUnit::Document));
    assert_eq!(movable(TextUnit::Word), Some(RangeUnit::Word));
    assert_eq!(movable(TextUnit::Sentence), None);
    let by = |unit, count| movement(TextMovement { unit, count });
    assert_eq!(
        by(TextUnit::Paragraph, 3),
        Some(Movement {
            unit: RangeUnit::Paragraph,
            count: 3
        })
    );
    assert_eq!(by(TextUnit::Sentence, 3), None);
}

#[test]
fn subjects_are_the_same_text_only_when_surely_so() {
    let same = |one: &Subject<TextNodeRef>, other: &Subject<TextNodeRef>| {
        same(&one.named(), &other.named())
    };
    assert!(same(&node(7), &node(7)));
    assert!(!same(&node(7), &node(8)));
    let token = |number| Subject::<CoreRef<UiaNode>>::from(sent::<Token>(number, 1)).into();
    assert!(same(&token(7), &token(7)));
    assert!(!same(&token(7), &token(8)));
    // A node and a token of one number are different objects.
    assert!(!same(&node(7), &token(7)));
    let result = |of| Subject::earlier(Earlier::fixture(batch::StepPlace(of), None));
    assert!(same(&result(1), &result(1)));
    assert!(!same(&result(1), &result(2)));
    let item = |of, index| Subject::earlier(Earlier::fixture(batch::StepPlace(of), Some(index)));
    assert!(same(&item(1, 0), &item(1, 0)));
    assert!(!same(&item(1, 0), &item(1, 1)));
    assert!(!same(&item(1, 0), &item(2, 0)));
    // All of a step's answer is not one item of it.
    assert!(!same(&result(1), &item(1, 0)));
    // A focus may be another object at each step's read.
    assert!(!same(&focus_subject(), &focus_subject()));
}
