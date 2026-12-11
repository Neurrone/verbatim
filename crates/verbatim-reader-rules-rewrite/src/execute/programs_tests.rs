//! Remote programs over a scripted world (`crate::programs`): a run of
//! text steps is one typed call, its registers read as the calls' read is,
//! and a window whose provider runs no program is read by calls from then
//! on, chosen alike live and in the replay, since both run this logic over
//! the API's answers.

use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::batch::{
    BatchStep, Caret, ComparePoints, Missing, Op, Order, Point, ReadRange, Sealed, StepOutcome,
    Subject,
};
use verbatim_windows_calls::api::program::{
    CaretAnswer, Ends, ProgramAnswer, ProgramFailure, Shape, Shapes, Spot, StepAnswer, StepRead,
};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::calls_tests::{IN_EDIT, Reader, place};
use crate::platform::{CallError, Value};
use crate::scripted::{Script, el, logged};

/// A caret read of the focus, counting the characters before it.
fn caret() -> Op {
    Op::Caret(BatchStep::boxed(Caret {
        subject: Subject::Focus(Sealed::fixture()),
        adopt: None,
        char_offset: true,
    }))
}

/// Scripts the read of the focus, Notepad's document; `first` names
/// Notepad. The time is read as a program is sent.
fn focuses_document(script: &mut Script, first: bool) {
    script.now(Time(5));
    script.focused(&[UiaPropertyId(30020)], Ok::<_, CallError>(el("document")));
    script.caches("document", UiaPropertyId(30020), &Value::I4(31));
    place(script, IN_EDIT, first);
}

/// The program of one caret read.
fn caret_program() -> Shapes {
    let mut shapes = Shapes::new();
    shapes
        .push(Shape::Caret { char_offset: true })
        .expect("a step with no point");
    shapes
}

/// A caret read's registers: an empty selection three characters in.
fn caret_answer() -> ProgramAnswer<ObjectId> {
    ProgramAnswer {
        text: Ok(true),
        steps: vec![StepAnswer {
            ran: None,
            read: StepRead::Caret(CaretAnswer {
                has: Ok(true),
                range: Ok(Some(el("selection"))),
                caret: Ok(Some(el("caret"))),
                empty: Ok(true),
                end: Ok(None),
                from_top: Err(ProgramFailure::MissingResult(9)),
                before: Some(Ok(Some(Utf16::from("one")))),
            }),
        }],
    }
}

#[test]
fn a_run_of_text_steps_is_one_program_whose_registers_answer_it() {
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true);
    script.ran(
        (el("document"), Vec::new()),
        &caret_program(),
        &Ok(caret_answer()),
    );
    let outcomes = reader.ask(vec![caret()]);
    let [StepOutcome::Done(Done::Caret(caret))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(caret.char_offset, Some(3), "{caret:?}");
}

#[test]
fn a_window_whose_provider_runs_no_program_is_read_by_calls_from_then_on() {
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true);
    script.ran(
        (el("document"), Vec::new()),
        &caret_program(),
        &Err(ProgramFailure::Unsupported(0x22)),
    );
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(Vec::<ObjectId>::new())),
    );
    let (outcomes, lines) = logged(|| reader.ask(vec![caret()]));
    assert!(
        matches!(
            outcomes.as_slice(),
            [StepOutcome::NotThere(Missing::Object)]
        ),
        "the step read by calls: {outcomes:?}"
    );
    assert!(
        lines
            .iter()
            .any(|(defect, level)| !defect && *level == tracing::Level::WARN),
        "the fallback is logged: {lines:?}"
    );
    // The window is read by calls with no program sent: none fails again.
    let script = reader.script();
    focuses_document(script, false);
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(Vec::<ObjectId>::new())),
    );
    let (outcomes, lines) = logged(|| reader.ask(vec![caret()]));
    assert!(
        matches!(
            outcomes.as_slice(),
            [StepOutcome::NotThere(Missing::Object)]
        ),
        "{outcomes:?}"
    );
    assert!(
        !lines
            .iter()
            .any(|(_, level)| *level == tracing::Level::WARN),
        "no program was sent, so none fell back: {lines:?}"
    );
}

/// The focus's text from its start to its end, read as one program, each
/// line without its end's spaces when `trim`.
fn whole_text(trim: bool) -> Op {
    Op::ReadRange(BatchStep::boxed(ReadRange {
        subject: Subject::Focus(Sealed::fixture()),
        start: Point::Start,
        end: Point::End,
        through: None,
        trim,
    }))
}

/// Whether the focus's start lies before its end, read as one program.
fn start_than_end() -> Op {
    Op::ComparePoints(BatchStep::boxed(ComparePoints {
        subject: Subject::Focus(Sealed::fixture()),
        point: Point::Start,
        than: Point::End,
    }))
}

fn one_step(shape: Shape) -> Shapes {
    let mut shapes = Shapes::new();
    shapes.push(shape).expect("a step of the text's ends");
    shapes
}

fn answered(read: StepRead<ObjectId>) -> ProgramAnswer<ObjectId> {
    ProgramAnswer {
        text: Ok(true),
        steps: vec![StepAnswer { ran: None, read }],
    }
}

/// A range between the text's ends, and a comparison of them, are each a
/// program over the text's own ends, with no point imported; their
/// registers answer the text read and the order.
#[test]
fn a_range_and_a_comparison_of_the_texts_ends_run_as_programs() {
    let ends = Ends {
        start: Spot::Start,
        end: Spot::End,
        through: None,
    };
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true);
    script.ran(
        (el("document"), Vec::new()),
        &one_step(Shape::ReadRange(ends)),
        &Ok(answered(StepRead::ReadRange(Ok(Some(Utf16::from(
            "Hello",
        )))))),
    );
    let outcomes = reader.ask(vec![whole_text(false)]);
    let [StepOutcome::Done(Done::ReadRange(read))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!((read.text.as_str(), read.truncated), ("Hello", false));
    assert_eq!(read.padded, None);

    // A terminal's rows, trimmed, with each row's padded length.
    let script = reader.script();
    focuses_document(script, false);
    script.ran(
        (el("document"), Vec::new()),
        &one_step(Shape::ReadRange(ends)),
        &Ok(answered(StepRead::ReadRange(Ok(Some(Utf16::from(
            "ab  \r\ncd  ",
        )))))),
    );
    let outcomes = reader.ask(vec![whole_text(true)]);
    let [StepOutcome::Done(Done::ReadRange(read))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(read.text, "ab\r\ncd");
    assert_eq!(read.padded, Some(vec![(2, 4)]));

    let script = reader.script();
    focuses_document(script, false);
    let compare = Shape::ComparePoints {
        point: Spot::Start,
        than: Spot::End,
    };
    script.ran(
        (el("document"), Vec::new()),
        &one_step(compare),
        &Ok(answered(StepRead::ComparePoints(Ok(-5)))),
    );
    let outcomes = reader.ask(vec![start_than_end()]);
    assert!(
        matches!(
            outcomes.as_slice(),
            [StepOutcome::Done(Done::ComparePoints(Order::Before))]
        ),
        "{outcomes:?}"
    );
}
