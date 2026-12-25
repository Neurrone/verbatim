//! The read of a committed focus's text, as Core's announcement asks it
//! (`crates/verbatim-core-rewrite/src/machinery/focus/text.rs`): its caret,
//! its selection's text and its caret's line, three unconditioned steps on
//! its element.

use super::super::calls_tests::Reader;
use super::{OWN, element, focus, focuses_document};
use crate::platform::{CallError, element_key};
use crate::scripted::el;
use crate::values::uia::NATIVE_WINDOW;
use verbatim_model::{FormatSet, TextUnit};
use verbatim_protocol::peer::ReaderNodeRef;
use verbatim_protocol::peer::TextNodeRef;
use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::batch::{
    BatchStep, Before, Caret, CompareSelection, Done, Op, Point, PointOf, ReadRange, ReadSet,
    ReadText, ReadTextWithFormatting, StepOutcome, StepPlace, Subject,
};
use verbatim_windows_calls::api::program::{
    CaretAnswer, Ends, FieldPiece, Fields, FieldsAnswer, FieldsEnd, FieldsFrom, Of, ProgramAnswer,
    ProgramFailure, Reading, SelectionAnswer, Shape, Shapes, Spot, StepAnswer, StepRead,
    TextAnswer, UnitAnswer,
};
use verbatim_windows_calls::api::uia::{TextUnit as RangeUnit, UiaAttributeId};
use verbatim_windows_calls::raw::{Raw, RawAnswer};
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

/// What a comparison of a selection with itself answers: neither end moved.
fn same_selection() -> SelectionAnswer {
    let none = || Ok(Some(Utf16::from("")));
    SelectionAnswer {
        start: Ok(0),
        end: Ok(0),
        new_length: Ok(0),
        old_length: Ok(0),
        start_to_end: Ok(0),
        end_to_start: Ok(0),
        new: none(),
        old: none(),
        start_part: none(),
        end_part: none(),
        whole: false,
    }
}

/// The read with controls and formatting is in the program of the steps before
/// it, from a point one of them reads, and of the steps after it, whose own
/// points are still found: still one call into the application.
#[test]
fn a_read_with_formatting_is_in_the_program_of_the_steps_beside_it() {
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
    let mut shapes = program();
    let mut answered = answer();
    let text = shapes.iter().nth(2).cloned().expect("the line's shape");
    let Shape::ReadText { reading, .. } = text else {
        panic!("{text:?} reads no line");
    };
    let formatted = [
        Shape::ReadText {
            at: Spot::Step(2, Of::ChunkStart),
            movement: None,
            reading,
            count: 1,
            char_offset: false,
        },
        Shape::Fields(Fields {
            from: FieldsFrom::Start(Spot::Step(3, Of::Chunk)),
            properties: vec![NATIVE_WINDOW],
            // The language, which is asked whatever is.
            attributes: vec![UiaAttributeId(40004)],
            lent: 9_575,
        }),
        // The steps after it are named by their own shapes, though it has two.
        Shape::Caret { char_offset: false },
        Shape::CompareSelection {
            before: Spot::Step(0, Of::Selection),
            after: Spot::Step(5, Of::Selection),
            whole: false,
        },
    ];
    for shape in formatted {
        shapes.push(shape).expect("a step of points read before it");
    }
    let line = answered.steps.last().cloned().expect("the line's read");
    let caret = answered.steps.first().cloned().expect("the caret's read");
    let fields = StepRead::Fields(FieldsAnswer {
        ended: Ok(FieldsEnd::Whole),
        pieces: Ok(vec![FieldPiece::Run]),
        elements: Ok(Vec::new()),
        texts: Ok(vec![Some(Utf16::from("one two\r"))]),
        formats: Ok(vec![Ok(vec![Raw::Variant(Box::new(RawAnswer {
            vt: 13,
            v: Raw::NotSupported,
        }))])]),
        reached: Ok(Some(el("line"))),
        frames: Ok(Vec::new()),
    });
    answered.steps.extend([
        line,
        StepAnswer {
            ran: None,
            read: fields,
        },
        caret,
        StepAnswer {
            ran: None,
            read: StepRead::CompareSelection(same_selection()),
        },
    ]);
    script.ran((el("document"), Vec::new()), &shapes, &Ok(answered));
    script.runtime_id(el("document"), element_key(vec![42, 1]));
    let _ = reader.worker.platform.take_counts();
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
    asked.push(Op::Caret(BatchStep::boxed(Caret {
        subject: element(&focused.node),
        char_offset: false,
    })));
    asked.push(Op::CompareSelection(BatchStep::boxed(CompareSelection {
        subject: element(&focused.node),
        before: Before::SelectionOf(StepPlace(0)),
        after: StepPlace(4),
        whole: false,
    })));
    let outcomes = reader.ask(asked);
    let [
        StepOutcome::Done(Done::Caret(_)),
        StepOutcome::Done(Done::ReadRange(_)),
        StepOutcome::Done(Done::ReadText(line)),
        StepOutcome::Done(Done::ReadTextWithFormatting(formatted)),
        StepOutcome::Done(Done::Caret(_)),
        StepOutcome::Done(Done::CompareSelection(_)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!(line.chunks.first().text(), "one two\r");
    assert_eq!(formatted.chunks.first().text(), "one two\r");
    let counts = reader.worker.platform.take_counts();
    assert_eq!((counts.uia, counts.msaa, counts.window_messages), (1, 0, 0));
}
