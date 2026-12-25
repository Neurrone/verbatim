//! The read of a committed focus's text, as Core's announcement asks it
//! (`crates/verbatim-core-rewrite/src/machinery/focus/text.rs`): its caret,
//! its selection's text and its caret's line, three unconditioned steps on
//! its element.

use super::super::calls_tests::Reader;
use super::{OWN, element, focus, focuses_document};
use crate::platform::{CallError, Value, element_key};
use crate::scripted::{el, most};
use crate::values::uia::{AUTOMATION_ID, CONTROL_TYPE, NATIVE_WINDOW};
use verbatim_model::{FormatSet, MAX_CHUNK_BYTES, TextUnit};
use verbatim_protocol::peer::ReaderNodeRef;
use verbatim_protocol::peer::TextNodeRef;
use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::batch::{
    BatchStep, Caret, Done, Op, Point, PointOf, ReadRange, ReadSet, ReadText,
    ReadTextWithFormatting, StepOutcome, StepPlace, Subject,
};
use verbatim_windows_calls::api::program::{
    CaretAnswer, Ends, Of, ProgramAnswer, ProgramFailure, Reading, Shape, Shapes, Spot, StepAnswer,
    StepRead, TextAnswer, UnitAnswer,
};
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit as RangeUnit, UiaAttributeId};
use verbatim_windows_calls::utf16::Utf16;

/// The three steps on the text `subject` names.
fn steps(subject: impl Fn() -> Subject<TextNodeRef>) -> Vec<Op> {
    let of = |point| Point::Of(StepPlace(0), point);
    vec![
        Op::Caret(BatchStep::boxed(Caret {
            subject: subject(),
            char_offset: false,
        })),
        Op::ReadRange(BatchStep::boxed(ReadRange {
            subject: subject(),
            start: of(PointOf::SelectionStart),
            end: of(PointOf::SelectionEnd),
            through: None,
            trim: false,
        })),
        Op::ReadText(BatchStep::boxed(ReadText {
            subject: subject(),
            at: of(PointOf::Caret),
            movement: None,
            unit: TextUnit::Line,
            count: 1,
            whole: false,
            trim: false,
            char_offset: false,
        })),
    ]
}

/// The program the three steps are.
fn program() -> Shapes {
    let mut shapes = Shapes::new();
    let caret = |of| Spot::Step(0, of);
    for shape in [
        Shape::Caret { char_offset: false },
        Shape::ReadRange(Ends {
            start: caret(Of::SelectionStart),
            end: caret(Of::SelectionEnd),
            through: None,
        }),
        Shape::ReadText {
            at: caret(Of::Caret),
            movement: None,
            reading: Reading::Units(RangeUnit::Line),
            count: 1,
            char_offset: false,
        },
    ] {
        shapes.push(shape).expect("a step of points read before it");
    }
    shapes
}

/// The program's registers: an empty selection, so an empty range, and
/// the caret's line "one two".
fn answer() -> ProgramAnswer<verbatim_windows_calls::object::ObjectId> {
    let missing = || Err(ProgramFailure::MissingResult(9));
    let caret = StepRead::Caret(CaretAnswer {
        has: Ok(true),
        range: Ok(Some(el("selection"))),
        caret: Ok(Some(el("caret"))),
        empty: Ok(true),
        end: Ok(None),
        from_top: missing(),
        before: None,
    });
    let line = StepRead::ReadText(TextAnswer {
        moved: Ok(0),
        first: UnitAnswer {
            start: Ok(Some(el("line"))),
            range: Ok(Some(el("line"))),
            text: Ok(Some(Utf16::from("one two\r"))),
            before: Some(Ok(Some(Utf16::from("")))),
        },
        rest: Vec::new(),
        found: Vec::new(),
        ended: Vec::new(),
        span: None,
        end: Ok(Some(el("end"))),
        before: None,
    });
    let range = StepRead::ReadRange(Ok(Some(Utf16::from(""))));
    let steps = [caret, range, line].map(|read| StepAnswer { ran: None, read });
    ProgramAnswer {
        text: Ok(true),
        steps: steps.into(),
    }
}

/// A UI Automation focus's text is one call into the application, its
/// remote program, whose three steps answer as calls would.
#[test]
fn a_focus_texts_read_is_one_call_into_the_application() {
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true, &[]);
    script.refresh(el("document"), OWN, Ok::<_, CallError>(el("document")));
    let outcomes = reader.ask(vec![focus()]);
    let [StepOutcome::Done(Done::Read(focused))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let script = reader.script();
    script.now(Time(6));
    script.ran((el("document"), Vec::new()), &program(), &Ok(answer()));
    let _ = reader.worker.platform.take_counts();
    let outcomes = reader.ask(steps(|| element(&focused.node)));
    assert!(reader.script().done(), "{:?}", reader.worker.platform);
    let [
        StepOutcome::Done(Done::Caret(caret)),
        StepOutcome::Done(Done::ReadRange(range)),
        StepOutcome::Done(Done::ReadText(line)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert!(caret.selection.is_none());
    assert_eq!(range.text, "");
    assert_eq!(line.chunks.first().text(), "one two\r");
    let counts = reader.worker.platform.take_counts();
    assert_eq!((counts.uia, counts.msaa, counts.window_messages), (1, 0, 0));
}

/// The steps a program can hold are still one call into the application when
/// the read with controls and formatting is asked after them, which calls
/// answer, from a point the program found.
#[test]
fn a_program_answers_the_steps_beside_a_read_with_formatting() {
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true, &[]);
    script.refresh(el("document"), OWN, Ok::<_, CallError>(el("document")));
    let outcomes = reader.ask(vec![focus()]);
    let [StepOutcome::Done(Done::Read(focused))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let ReaderNodeRef::Uia(document) = &focused.node else {
        panic!("{:?} is not an element", focused.node);
    };
    let script = reader.script();
    script.now(Time(6));
    script.ran((el("document"), Vec::new()), &program(), &Ok(answer()));
    let (start, end) = (Endpoint::Start, Endpoint::End);
    let units = || Ok("one two\r".encode_utf16().collect());
    script.expand(el("line"), RangeUnit::Line, Ok(el("unit")));
    script.set_end(el("unit"), end, el("unit"), start, Ok(el("start")));
    script.set_end(el("start"), end, el("line"), start, Ok(el("before")));
    script.text(el("before"), most(MAX_CHUNK_BYTES), Ok(Vec::new()));
    script.text(el("unit"), most(MAX_CHUNK_BYTES + 1), units());
    script.set_end(el("unit"), start, el("unit"), end, Ok(el("past")));
    script.runtime_id(el("document"), element_key(vec![42, 1]));
    script.children_in_range(el("unit"), Ok(Vec::new()));
    let cache = &[CONTROL_TYPE, AUTOMATION_ID, NATIVE_WINDOW];
    script.enclosing_element(el("unit"), cache, Ok(Some(el("document"))));
    // The language, which is asked whatever is.
    let language = [UiaAttributeId(40004)];
    script.attributes(el("unit"), &language, Ok(vec![Value::Absent]));
    let mut asked = steps(|| element(&focused.node));
    asked.push(Op::ReadTextWithFormatting(BatchStep::boxed(
        ReadTextWithFormatting {
            subject: Subject::from(document),
            at: Point::Of(StepPlace(2), PointOf::ChunkStart),
            unit: TextUnit::Line,
            count: 1,
            formats: FormatSet::NONE,
            controls: ReadSet::new(),
            char_offset: false,
        },
    )));
    let outcomes = reader.ask(asked);
    let [
        StepOutcome::Done(Done::Caret(_)),
        StepOutcome::Done(Done::ReadRange(_)),
        StepOutcome::Done(Done::ReadText(line)),
        StepOutcome::Done(Done::ReadTextWithFormatting(formatted)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!(line.chunks.first().text(), "one two\r");
    assert_eq!(formatted.chunks.first().text(), "one two\r");
}
