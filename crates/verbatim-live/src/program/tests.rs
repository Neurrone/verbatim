//! The emitter table's declared worst cases against the programs the
//! emitters build. A program here has no loop, so it executes each of its
//! instructions at most once: its length bounds what it executes, and each
//! step's share of it is measured for every shape that costs most.

use verbatim_protocol::peer::batch::{self, OpKind};
use verbatim_reader_rules::programs::table::{self, LIMIT, TABLE};
use verbatim_recording::raw::{F64Bits, Raw};
use verbatim_uia_rops::{Builder, Instruction, Value, kind};
use verbatim_windows_calls::api::program::{Ends, Movement, Of, Reading, Shape, Shapes, Spot};
use verbatim_windows_calls::api::uia::TextUnit as RangeUnit;

use windows::Win32::System::Variant::{VARENUM, VARIANT, VT_ARRAY, VT_BSTR, VT_R8, VT_VARIANT};

use super::{attribute, emit};

/// A value that a program answers has the type and content that the call has for it,
/// one that no reader reads among them, so that the log tells which it was.
#[test]
fn an_attributes_value_is_told_as_the_call_tells_it() {
    let list = |values: &[f64]| Value::Array(values.iter().copied().map(Value::Double).collect());
    for (program, call) in [
        (Value::Bool(true), VARIANT::from(true)),
        (Value::Int(7), VARIANT::from(7_i32)),
        (Value::Double(1.5), VARIANT::from(1.5_f64)),
        (Value::Uint(7), VARIANT::from(7_u32)),
        (Value::Int64(7), VARIANT::from(7_i64)),
        (Value::Char(7), VARIANT::from(7_u16)),
    ] {
        assert_eq!(
            attribute(program),
            verbatim_uia::raw_variant(&call),
            "{call:?}"
        );
    }
    let of = |value| {
        let Raw::Variant(answer) = attribute(value) else {
            panic!("no variant");
        };
        (VARENUM(answer.vt), answer.v)
    };
    let float = |value| Raw::Float(F64Bits::of(value));
    let floats = |values: &[f64]| Raw::List(values.iter().copied().map(float).collect());
    let array = |of: VARENUM| VARENUM(VT_ARRAY.0 | of.0);
    assert_eq!(of(list(&[1.5, 2.0])), (array(VT_R8), floats(&[1.5, 2.0])));
    let point = Value::Point { x: 1.0, y: 2.0 };
    assert_eq!(of(point), (array(VT_R8), floats(&[1.0, 2.0])));
    let texts = Value::Array(vec![Value::String(vec![97]), Value::String(vec![98])]);
    assert_eq!(of(texts), (array(VT_BSTR), Raw::Null));
    let several = Value::Array(vec![Value::Int(1), Value::Bool(true)]);
    assert_eq!(of(several), (array(VT_VARIANT), Raw::Null));
}

/// The length of the program of `shapes`, its element and one imported
/// range standing in registers that hold none.
fn length(shapes: &[Shape]) -> u32 {
    let mut b = Builder::new();
    let element = b.new_null().assume::<kind::Element>();
    let range = b.new_null().assume::<kind::TextRange>();
    let mut all = Shapes::new();
    for shape in shapes {
        all.push(shape.clone())
            .expect("each point of a step before is one it reads");
    }
    let _ = emit::program(&mut b, element, &[range], &all);
    u32::try_from(b.finish().len()).expect("a short program")
}

const CARET: Shape = Shape::Caret { char_offset: true };

/// What `shape` adds to a program, alone or after a caret whose points it
/// starts from, the more of the two.
fn cost(shape: &Shape) -> u32 {
    let after = length(&[CARET, shape.clone()]) - length(&[CARET]);
    let from_steps = shape
        .spots()
        .iter()
        .any(|spot| matches!(spot, Spot::Step(..)));
    if *shape == CARET {
        length(&[CARET])
    } else if from_steps {
        after
    } else {
        after.max(length(std::slice::from_ref(shape)))
    }
}

/// Every place a point can be.
const SPOTS: [Spot; 4] = [
    Spot::Start,
    Spot::End,
    Spot::Imported(0),
    Spot::Step(0, Of::Caret),
];

fn movements() -> [Option<Movement>; 3] {
    [
        None,
        Some(Movement {
            unit: RangeUnit::Line,
            count: 1,
        }),
        Some(Movement {
            unit: RangeUnit::Document,
            count: -1,
        }),
    ]
}

fn ends() -> Vec<Ends> {
    let mut all = Vec::new();
    for start in SPOTS {
        for through in [None, Some((start, start))] {
            all.push(Ends {
                start,
                end: start,
                through,
            });
        }
    }
    all
}

/// The shapes of `kind` that cost most, reading `count` units.
fn shapes(kind: OpKind, count: u16) -> Vec<Shape> {
    let mut all = Vec::new();
    match kind {
        OpKind::Caret => all.push(CARET),
        // The read of its controls stops by itself before what it is lent, so
        // only its text is a row's.
        OpKind::ReadText | OpKind::ReadTextWithFormatting => {
            for at in SPOTS {
                for movement in movements() {
                    let readings = [
                        Reading::Units(RangeUnit::Line),
                        Reading::Span(RangeUnit::Document),
                    ];
                    for reading in readings {
                        all.push(Shape::ReadText {
                            at,
                            movement,
                            reading,
                            count,
                            char_offset: true,
                        });
                    }
                }
            }
        }
        OpKind::ReadRange => all.extend(ends().into_iter().map(Shape::ReadRange)),
        OpKind::Select => all.extend(ends().into_iter().map(Shape::Select)),
        OpKind::Visible => all.push(Shape::Visible),
        OpKind::Move => {
            for at in SPOTS {
                for movement in movements().into_iter().flatten() {
                    all.push(Shape::Move {
                        at,
                        movement,
                        char_offset: true,
                    });
                }
            }
        }
        OpKind::ComparePoints => {
            for point in SPOTS {
                all.push(Shape::ComparePoints { point, than: point });
            }
        }
        OpKind::CompareSelection => {
            for (before, after) in [
                (Spot::Imported(0), Spot::Imported(0)),
                (Spot::Imported(0), Spot::Step(0, Of::Selection)),
            ] {
                for whole in [false, true] {
                    all.push(Shape::CompareSelection {
                        before,
                        after,
                        whole,
                    });
                }
            }
        }
        other @ (OpKind::Read
        | OpKind::Test
        | OpKind::PathFrom
        | OpKind::UiaControllerFor
        | OpKind::Ancestors
        | OpKind::Subtree
        | OpKind::Resume
        | OpKind::IsOneOf
        | OpKind::Activate
        | OpKind::TakeFocus
        | OpKind::Locate
        | OpKind::MoveBySentence
        | OpKind::FindText
        | OpKind::ReadColours) => panic!("{other:?} has no row"),
    }
    all
}

#[test]
fn each_kind_executes_no_more_than_its_row_declares() {
    for row in TABLE.iter().copied() {
        for count in 0..=8 {
            for shape in shapes(row.kind, count) {
                let (cost, declared) = (cost(&shape), row.worst(shape.units()));
                assert!(
                    cost <= declared,
                    "{shape:?} adds {cost} instructions, past the {declared} its row declares"
                );
            }
        }
    }
}

/// A step's row and its shape agree on whether it acts: the readers
/// begin and time an act by the row, and a replay judges a program by the shape.
#[test]
fn a_shape_acts_when_its_steps_row_says_so() {
    for row in TABLE.iter().copied() {
        for shape in shapes(row.kind, 1) {
            assert_eq!(shape.acts(), row.kind.acts(), "{:?}: {shape:?}", row.kind);
        }
    }
}

/// The declared worst cases are near what the emitters build, so that a
/// program is not cut well before the limit.
#[test]
fn each_row_declares_near_its_costliest_shape() {
    for row in TABLE.iter().copied() {
        let shapes = shapes(row.kind, 8);
        let most = shapes.iter().map(cost).max().unwrap_or(0);
        let declared = shapes.iter().map(|shape| row.worst(shape.units())).max();
        let declared = declared.unwrap_or(0);
        assert!(
            declared <= most + most / 4,
            "{:?} declares {declared}, well past the {most} its costliest shape adds",
            row.kind
        );
    }
}

#[test]
fn a_program_of_the_most_units_a_row_allows_fits_the_limit() {
    let row = table::row::<batch::ReadText>();
    let fits = |units: &u16| row.worst(u32::from(*units)) <= LIMIT;
    let count = (0..u16::MAX).take_while(fits).last().expect("a count");
    let shape = Shape::ReadText {
        at: Spot::Start,
        movement: None,
        reading: Reading::Units(RangeUnit::Line),
        count,
        char_offset: true,
    };
    assert!(length(std::slice::from_ref(&shape)) <= LIMIT);
}

/// Whether a program takes a step at `of` of a first step of `shape`.
fn takes_point(shape: Shape, of: Of) -> bool {
    let mut shapes = Shapes::new();
    shapes
        .push(shape.clone())
        .expect("a first step names no step before it");
    let at = Shape::Move {
        at: Spot::Step(0, of),
        movement: Movement {
            unit: RangeUnit::Character,
            count: 1,
        },
        char_offset: false,
    };
    let taken = shapes.push(at.clone()).is_ok();
    if taken {
        // The emitter finds the point in the step's read: `Of::read_by`,
        // which `push` judges by, and `Gathered::point`, which `at_spot`
        // reads, agree on it.
        length(&[shape, at]);
    }
    taken
}

/// A point of a step not before it is never taken.
#[test]
fn a_point_of_no_step_before_is_not_taken() {
    let mut shapes = Shapes::new();
    let at = |step| Shape::ReadText {
        at: Spot::Step(step, Of::Caret),
        movement: None,
        reading: Reading::Units(RangeUnit::Line),
        count: 1,
        char_offset: false,
    };
    assert_eq!(shapes.push(at(0)), Err(Box::new(at(0))));
    shapes.push(CARET).expect("a caret names no point");
    assert_eq!(shapes.push(at(1)), Err(Box::new(at(1))));
    assert_eq!(shapes.push(at(0)), Ok(()));
}

/// Every point of a step before against every kind of step it can be: a
/// point is taken only from a step that reads it.
#[test]
fn a_point_is_taken_only_from_a_step_that_reads_it() {
    let movement = Movement {
        unit: RangeUnit::Line,
        count: 1,
    };
    let ends = Ends {
        start: Spot::Start,
        end: Spot::End,
        through: None,
    };
    let caret = [
        Of::Caret,
        Of::SelectionStart,
        Of::SelectionEnd,
        Of::Selection,
    ];
    let kinds: [(Shape, &[Of]); 8] = [
        (CARET, &caret),
        (
            Shape::ReadText {
                at: Spot::Start,
                movement: None,
                reading: Reading::Units(RangeUnit::Line),
                count: 1,
                char_offset: false,
            },
            &[Of::ChunkStart, Of::ChunkEnd],
        ),
        (Shape::ReadRange(ends), &[]),
        (Shape::Select(ends), &[]),
        (Shape::Visible, &[Of::VisibleStart, Of::VisibleEnd]),
        (
            Shape::Move {
                at: Spot::Start,
                movement,
                char_offset: false,
            },
            &[Of::Moved],
        ),
        (
            Shape::ComparePoints {
                point: Spot::Start,
                than: Spot::End,
            },
            &[],
        ),
        (
            Shape::CompareSelection {
                before: Spot::Imported(0),
                after: Spot::Imported(0),
                whole: true,
            },
            &[],
        ),
    ];
    let every = [
        Of::Caret,
        Of::SelectionStart,
        Of::SelectionEnd,
        Of::Selection,
        Of::ChunkStart,
        Of::ChunkEnd,
        Of::VisibleStart,
        Of::VisibleEnd,
        Of::Moved,
    ];
    for (shape, read) in kinds {
        for of in every {
            assert_eq!(
                takes_point(shape.clone(), of),
                read.contains(&of),
                "{of:?} of {shape:?}"
            );
        }
    }
}

/// A `ReadRange`'s program reads its range's text whole, `GetText(-1)`, so
/// that the reader counts every code point of a range it cuts
/// (`RangeRead`).
#[test]
fn a_range_read_gets_its_whole_text() {
    let mut shapes = Shapes::new();
    let ends = Ends {
        start: Spot::Start,
        end: Spot::End,
        through: None,
    };
    shapes
        .push(Shape::ReadRange(ends))
        .expect("a range of the text's ends names no step");
    let mut b = Builder::new();
    let element = b.new_null().assume::<kind::Element>();
    let _ = emit::program(&mut b, element, &[], &shapes);
    let program = b.finish();
    let instructions: Vec<&Instruction> = (0..program.len())
        .filter_map(|index| program.instruction(index))
        .collect();
    let int = |register| {
        instructions.iter().find_map(|instruction| {
            if let Instruction::NewInt { result, value } = instruction
                && *result == register
            {
                Some(*value)
            } else {
                None
            }
        })
    };
    let lengths: Vec<Option<i32>> = instructions
        .iter()
        .filter_map(|instruction| {
            if let Instruction::TextRangeGetText { max_length, .. } = instruction {
                Some(int(*max_length))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(lengths, [Some(-1)]);
}
