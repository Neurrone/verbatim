//! A text program's answer with its ranges given by a function: each
//! register of each kind of step, in the program's order, and the first
//! error ending it.

use crate::raw::Raw;

use super::{
    CaretAnswer, Ends, FieldPiece, Fields, FieldsAnswer, FieldsEnd, FieldsFrame, FieldsFrom,
    FieldsPlace, MoveAnswer, Movement, Of, ProgramAnswer, ProgramFailure, Reading, Shape, Shapes,
    Spot, StepAnswer, StepRead, TextAnswer, UnitAnswer, VisibleAnswer,
};
use crate::api::uia::TextUnit;
use crate::utf16::Utf16;

/// A unit read whose two registers are ranges `start` and `range`.
fn unit<R>(start: R, range: R) -> UnitAnswer<R> {
    UnitAnswer {
        start: Ok(Some(start)),
        range: Ok(Some(range)),
        text: Ok(Some(Utf16::from("word"))),
        before: None,
    }
}

/// An answer of every kind of step, its ranges numbered by `r` in the
/// program's order, with a register that found no range and one that
/// failed between them.
fn answer<R>(r: impl Fn(u32) -> R) -> ProgramAnswer<R> {
    let step = |read| StepAnswer {
        ran: Some(Ok(true)),
        read,
    };
    ProgramAnswer {
        text: Ok(true),
        steps: vec![
            step(StepRead::Caret(CaretAnswer {
                has: Ok(true),
                range: Ok(Some(r(1))),
                caret: Ok(None),
                empty: Ok(false),
                end: Err(ProgramFailure::Uia(-5)),
                from_top: Ok(2),
                before: None,
            })),
            step(StepRead::ReadText(TextAnswer {
                moved: Ok(1),
                first: unit(r(2), r(3)),
                rest: vec![unit(r(4), r(5))],
                found: vec![Ok(true)],
                ended: vec![Ok(false)],
                span: Some((Ok(4), 2)),
                end: Ok(Some(r(6))),
                before: None,
            })),
            step(StepRead::ReadRange(Ok(None))),
            step(StepRead::Select),
            step(StepRead::Visible(VisibleAnswer {
                start: Ok(Some(r(7))),
                end: Ok(Some(r(8))),
                from_top: Ok(0),
                text: Ok(None),
            })),
            step(StepRead::Move(MoveAnswer {
                from: Ok(Some(r(9))),
                to: Ok(Some(r(10))),
                moved: Ok(-1),
                before: None,
            })),
            step(StepRead::ComparePoints(Ok(1))),
            step(StepRead::Fields(FieldsAnswer {
                ended: Ok(FieldsEnd::NoRoom),
                pieces: Ok(vec![FieldPiece::Run]),
                elements: Ok(vec![Some(r(11)), None, Some(r(12))]),
                read_only: Ok(vec![Some(Ok(true)), None, Some(Err(-7))]),
                selected: Ok(vec![None, None, Some(Raw::NotSupported)]),
                texts: Ok(Vec::new()),
                formats: Ok(vec![Err(-7)]),
                reached: Ok(Some(r(13))),
                frames: Ok(vec![
                    FieldsFrame {
                        range: r(14),
                        next: 2,
                        size: 3,
                    },
                    FieldsFrame {
                        range: r(15),
                        next: 0,
                        size: 1,
                    },
                ]),
            })),
        ],
    }
}

/// Every range is given by the function, in the program's order, and
/// everything else is kept as it was.
#[test]
fn an_answer_through_a_function_gives_each_range_in_order() {
    let mut seen = Vec::new();
    let mut elements = Vec::new();
    let through = answer(|n| n).through(
        &mut |n: &u32| {
            seen.push(*n);
            Ok::<_, ()>(format!("r{n}"))
        },
        &mut |n: &u32| {
            elements.push(*n);
            Ok(format!("r{n}"))
        },
    );
    assert_eq!(elements, [11, 12]);
    assert_eq!(through, Ok(answer(|n| format!("r{n}"))));
    assert_eq!(seen, (1..=10).chain(13..=15).collect::<Vec<_>>());
}

/// The function's first error is the answer's, and no range after it is
/// given.
#[test]
fn an_answer_through_a_function_stops_at_its_first_error() {
    let mut seen = Vec::new();
    let through = answer(|n| n).through(
        &mut |n: &u32| {
            seen.push(*n);
            if *n == 4 { Err(*n) } else { Ok(*n) }
        },
        &mut |n: &u32| Ok(*n),
    );
    assert_eq!(through, Err(4));
    assert_eq!(seen, [1, 2, 3, 4]);
}

/// A `ReadText` at `at`, reading `count` words one by one.
const fn words(at: Spot, count: u16) -> Shape {
    Shape::ReadText {
        at,
        movement: None,
        reading: Reading::Units(TextUnit::Word),
        count,
        char_offset: false,
    }
}

/// A step takes a point of an earlier step only from one that reads that
/// point, and the text's ends and imported ranges always; a step refused
/// is given back and leaves the program as it was.
#[test]
fn a_step_takes_only_points_an_earlier_step_reads() {
    let mut shapes = Shapes::new();
    assert!(shapes.is_empty());
    let caret = Shape::Caret { char_offset: true };
    assert_eq!(shapes.push(caret.clone()), Ok(()));
    // The caret's own point, read by step 0, is taken.
    let from_caret = words(Spot::Step(0, Of::Caret), 3);
    assert_eq!(shapes.push(from_caret.clone()), Ok(()));
    // A chunk's start is not a caret's point, and step 5 does not exist.
    let wrong_point = words(Spot::Step(0, Of::ChunkStart), 1);
    assert_eq!(shapes.push(wrong_point.clone()), Err(Box::new(wrong_point)));
    let no_step = words(Spot::Step(5, Of::Caret), 1);
    assert_eq!(shapes.push(no_step.clone()), Err(Box::new(no_step)));
    // Ends through a chunk's end, read by step 1, and the text's ends.
    let range = Shape::ReadRange(Ends {
        start: Spot::Start,
        end: Spot::Step(1, Of::ChunkEnd),
        through: Some((Spot::Imported(0), Spot::End)),
    });
    assert_eq!(shapes.push(range.clone()), Ok(()));
    // A point compared with one no step reads is refused.
    let compare = Shape::ComparePoints {
        point: Spot::Step(2, Of::Moved),
        than: Spot::End,
    };
    assert_eq!(shapes.push(compare.clone()), Err(Box::new(compare)));
    assert_eq!(shapes.len(), 3);
    assert_eq!(
        shapes.iter().cloned().collect::<Vec<_>>(),
        [caret, from_caret, range]
    );
    assert_eq!((&shapes).into_iter().count(), 3);
}

/// Each point of each step: a range's two ends and the two points past
/// them, a move's and a read's start, either comparison's two points, the range a
/// read of formatting begins at or every one it goes on from, and none for the
/// caret and the visible text.
#[test]
fn each_steps_points_are_the_ones_it_names() {
    let moved = Spot::Step(0, Of::Moved);
    let ends = Ends {
        start: Spot::Start,
        end: Spot::End,
        through: Some((Spot::Imported(1), moved)),
    };
    let all = [Spot::Start, Spot::End, Spot::Imported(1), moved];
    assert_eq!(Shape::ReadRange(ends).spots(), all);
    assert_eq!(Shape::Select(ends).spots(), all);
    let ends = Ends {
        through: None,
        ..ends
    };
    assert_eq!(Shape::Select(ends).spots(), [Spot::Start, Spot::End]);
    let movement = Movement {
        unit: TextUnit::Line,
        count: -2,
    };
    let at = Spot::Imported(0);
    let step = Shape::Move {
        at,
        movement,
        char_offset: false,
    };
    assert_eq!(step.spots(), [at]);
    assert_eq!(words(at, 1).spots(), [at]);
    let compare = Shape::ComparePoints {
        point: moved,
        than: Spot::End,
    };
    assert_eq!(compare.spots(), [moved, Spot::End]);
    let selections = Shape::CompareSelection {
        before: Spot::Imported(2),
        after: moved,
        whole: false,
    };
    assert_eq!(selections.spots(), [Spot::Imported(2), moved]);
    let fields = |from| {
        Shape::Fields(Fields {
            from,
            properties: Vec::new(),
            attributes: Vec::new(),
            lent: 0,
        })
    };
    assert_eq!(fields(FieldsFrom::Start(moved)).spots(), [moved]);
    let frame = |range| FieldsFrame {
        range,
        next: 0,
        size: 1,
    };
    let stopped = FieldsFrom::Stopped(FieldsPlace {
        reached: moved,
        open: Vec::new(),
        frames: vec![frame(Spot::Imported(3)), frame(Spot::Imported(4))],
    });
    let on = [moved, Spot::Imported(3), Spot::Imported(4)];
    assert_eq!(fields(stopped).spots(), on);
    assert_eq!(Shape::Caret { char_offset: false }.spots(), []);
    assert_eq!(Shape::Visible.spots(), []);
}

/// Which step reads which point: a caret's three, a read's chunk ends, the
/// visible text's two ends and a move's landing, and no other.
#[test]
fn each_point_is_read_by_its_one_kind_of_step() {
    let shapes = [
        Shape::Caret { char_offset: false },
        words(Spot::Start, 1),
        Shape::Visible,
        Shape::Move {
            at: Spot::Start,
            movement: Movement {
                unit: TextUnit::Character,
                count: 1,
            },
            char_offset: false,
        },
        Shape::Select(Ends {
            start: Spot::Start,
            end: Spot::End,
            through: None,
        }),
    ];
    let read = |of: Of| shapes.each_ref().map(|shape| of.read_by(shape));
    let caret = [true, false, false, false, false];
    assert_eq!(read(Of::Caret), caret);
    assert_eq!(read(Of::SelectionStart), caret);
    assert_eq!(read(Of::SelectionEnd), caret);
    let chunk = [false, true, false, false, false];
    assert_eq!(read(Of::ChunkStart), chunk);
    assert_eq!(read(Of::ChunkEnd), chunk);
    let visible = [false, false, true, false, false];
    assert_eq!(read(Of::VisibleStart), visible);
    assert_eq!(read(Of::VisibleEnd), visible);
    assert_eq!(read(Of::Moved), [false, false, false, true, false]);
}

/// Only a read of units one by one counts its units toward the worst case;
/// a read as one span, and every other step, reads none one by one.
#[test]
fn only_a_read_by_units_counts_its_units() {
    assert_eq!(words(Spot::Start, 7).units(), 7);
    let span = Shape::ReadText {
        at: Spot::Start,
        movement: Some(Movement {
            unit: TextUnit::Word,
            count: 1,
        }),
        reading: Reading::Span(TextUnit::Line),
        count: 7,
        char_offset: true,
    };
    assert_eq!(span.units(), 0);
    assert_eq!(Shape::Caret { char_offset: true }.units(), 0);
    assert_eq!(Shape::Visible.units(), 0);
}

/// Each failure's code, where it has one: a run that failed has its
/// instruction's, not its status, and the log says both, with the instruction where
/// it was reported.
#[test]
fn a_programs_failure_tells_its_code_and_reads_in_the_log() {
    let at_an_instruction = ProgramFailure::Failed {
        status: 3,
        extended_error: -2_147_024_809,
        instruction: Some(12),
        opcode: Some(0x31),
    };
    let nowhere = ProgramFailure::Failed {
        status: 1,
        extended_error: 0,
        instruction: None,
        opcode: None,
    };
    let result_type = ProgramFailure::ResultType {
        operand: 4,
        code: 0x7f,
    };
    for (failure, code) in [
        (
            ProgramFailure::Unavailable(-2_147_467_263),
            Some(-2_147_467_263),
        ),
        (ProgramFailure::Import(5), Some(5)),
        (ProgramFailure::Execute(-1), Some(-1)),
        (ProgramFailure::Uia(0x10), Some(0x10)),
        (result_type, Some(0x7f)),
        (ProgramFailure::Unsupported(0x2a), None),
        (ProgramFailure::MissingResult(9), None),
        (at_an_instruction, Some(-2_147_024_809)),
        (nowhere, Some(0)),
    ] {
        assert_eq!(failure.code(), code, "{failure}");
    }
    assert_eq!(
        [at_an_instruction, nowhere].map(|failure| failure.to_string()),
        [
            "remote operation ended with status 3 at instruction 12 (opcode 0x31), extended error 0x80070057",
            "remote operation ended with status 1, extended error 0x00000000",
        ]
    );
}
