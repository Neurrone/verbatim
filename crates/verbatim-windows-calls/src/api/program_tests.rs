//! A text program's answer with its ranges given by a function: each
//! register of each kind of step, in the program's order, and the first
//! error ending it.

use super::{
    AnyValue, CaretAnswer, MoveAnswer, ProgramAnswer, ProgramFailure, StepAnswer, StepRead,
    TextAnswer, UnitAnswer, VisibleAnswer,
};
use crate::utf16::Utf16;

/// A unit read whose two registers are ranges `start` and `range`.
fn unit<R>(start: R, range: R) -> UnitAnswer<R> {
    UnitAnswer {
        start: Ok(Some(start)),
        range: Ok(Some(range)),
        text: Ok(Some(Utf16::from("word"))),
        before: None,
        culture: Ok(AnyValue::Int(1033)),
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
        ],
    }
}

/// Every range is given by the function, in the program's order, and
/// everything else is kept as it was.
#[test]
fn an_answer_through_a_function_gives_each_range_in_order() {
    let mut seen = Vec::new();
    let through = answer(|n| n).through(&mut |n: &u32| {
        seen.push(*n);
        Ok::<_, ()>(format!("r{n}"))
    });
    assert_eq!(through, Ok(answer(|n| format!("r{n}"))));
    assert_eq!(seen, (1..=10).collect::<Vec<_>>());
}

/// The function's first error is the answer's, and no range after it is
/// given.
#[test]
fn an_answer_through_a_function_stops_at_its_first_error() {
    let mut seen = Vec::new();
    let through = answer(|n| n).through(&mut |n: &u32| {
        seen.push(*n);
        if *n == 4 { Err(*n) } else { Ok(*n) }
    });
    assert_eq!(through, Err(4));
    assert_eq!(seen, [1, 2, 3, 4]);
}
