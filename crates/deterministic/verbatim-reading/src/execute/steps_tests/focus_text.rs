//! The read of a committed focus's text, as Core's announcement asks it
//! (`crates/deterministic/verbatim-core/src/machinery/focus/text.rs`): its caret,
//! its selection's text and its caret's line with its formatting, three
//! unconditioned steps on its element.

use super::super::calls_tests::Reader;
use super::{element, focus, focuses_document, read_text};
use crate::platform::element_key;
use crate::programs::table;
use crate::scripted::el;
use crate::values::uia;
use crate::values::uia::NATIVE_WINDOW;
use verbatim_model::SelectionDifference;
use verbatim_model::{FormatSet, TextUnit};
use verbatim_protocol::peer::ReaderNodeRef;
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
use verbatim_windows_calls::api::uia::TextUnit as RangeUnit;
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::raw::{Raw, RawAnswer};
use verbatim_windows_calls::utf16::Utf16;

/// The three steps on the text of `document`.
fn steps(document: &ReaderNodeRef) -> Vec<Op> {
    let ReaderNodeRef::Uia(uia) = document else {
        panic!("{document:?} is not an element");
    };
    let of = |point| Point::Of(StepPlace(0), point);
    vec![
        caret(document),
        Op::ReadRange(BatchStep::boxed(ReadRange {
            subject: element(document),
            start: of(PointOf::SelectionStart),
            end: of(PointOf::SelectionEnd),
            through: None,
            trim: false,
        })),
        Op::ReadTextWithFormatting(BatchStep::boxed(ReadTextWithFormatting {
            subject: Subject::from(uia),
            at: of(PointOf::Caret),
            unit: TextUnit::Line,
            count: 1,
            formats: FormatSet::NONE,
            controls: ReadSet::new(),
            char_offset: false,
        })),
    ]
}

/// The read of the caret, as Core asks it.
fn caret(document: &ReaderNodeRef) -> Op {
    Op::Caret(BatchStep::boxed(Caret {
        subject: element(document),
        char_offset: false,
    }))
}

/// The program the three steps are, the line's formatting lent what the
/// program's other steps, `others` past the three, leave of its limit.
fn program(others: u32) -> Shapes {
    let row = |row: table::Row| row.worst(1);
    let lent = table::LIMIT
        - row(table::row::<Caret>())
        - row(table::row::<ReadRange>())
        - row(table::row::<ReadTextWithFormatting>())
        - others;
    let mut shapes = Shapes::new();
    let of = |of| Spot::Step(0, of);
    for shape in [
        Shape::Caret { char_offset: false },
        Shape::ReadRange(Ends {
            start: of(Of::SelectionStart),
            end: of(Of::SelectionEnd),
            through: None,
        }),
        Shape::ReadText {
            at: of(Of::Caret),
            movement: None,
            reading: Reading::Units(RangeUnit::Line),
            count: 1,
            char_offset: false,
        },
        Shape::Fields(Fields {
            from: FieldsFrom::Start(Spot::Step(2, Of::Chunk)),
            properties: vec![NATIVE_WINDOW],
            // The language, which is asked whatever is.
            attributes: vec![uia::attribute::CULTURE],
            lent,
        }),
    ] {
        shapes.push(shape).expect("a step of points read before it");
    }
    shapes
}

/// The program's registers: an empty selection, so an empty range, and
/// the caret's line "one two" with no formatting.
fn answer() -> ProgramAnswer<ObjectId> {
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
    let fields = StepRead::Fields(FieldsAnswer {
        ended: Ok(FieldsEnd::Whole),
        pieces: Ok(vec![FieldPiece::Run]),
        elements: Ok(Vec::new()),
        read_only: Ok(Vec::new()),
        selected: Ok(Vec::new()),
        texts: Ok(vec![Some(Utf16::from("one two\r"))]),
        formats: Ok(vec![Ok(vec![Raw::Variant(Box::new(RawAnswer {
            vt: 13,
            v: Raw::NotSupported,
        }))])]),
        reached: Ok(Some(el("line"))),
        frames: Ok(Vec::new()),
    });
    let steps = [caret, range, line, fields].map(|read| StepAnswer { ran: None, read });
    ProgramAnswer {
        text: Ok(true),
        steps: steps.into(),
    }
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

/// Notepad's document read as the focus, and then `steps` of it, which are the
/// program `shapes`: one call into the application, and no other.
fn one_call(
    steps: impl FnOnce(&ReaderNodeRef) -> Vec<Op>,
    shapes: &Shapes,
    answer: ProgramAnswer<ObjectId>,
) -> Vec<StepOutcome> {
    let mut reader = Reader::running_programs();
    focuses_document(reader.script(), true, &[]);
    let outcomes = reader.ask(vec![focus()]);
    let [StepOutcome::Done(Done::Read(focused))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let script = reader.script();
    script.now(Time(6));
    script.ran((el("document"), Vec::new()), shapes, &Ok(answer));
    script.runtime_id(el("document"), element_key(vec![42, 1]));
    reader.worker.platform.take_counts();
    let outcomes = reader.ask(steps(&focused.node));
    let counts = reader.worker.platform.take_counts();
    assert_eq!((counts.uia, counts.msaa, counts.window_messages), (1, 0, 0));
    outcomes
}

/// A UI Automation focus's text is one call into the application, its
/// remote program, whose steps answer as calls would.
#[test]
fn a_focus_texts_read_is_one_call_into_the_application() {
    let outcomes = one_call(steps, &program(0), answer());
    let [
        StepOutcome::Done(Done::Caret(caret)),
        StepOutcome::Done(Done::ReadRange(range)),
        StepOutcome::Done(Done::ReadTextWithFormatting(line)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert!(caret.selection.is_none());
    assert_eq!(range.text, "");
    assert_eq!(line.chunks.first().text(), "one two\r");
}

/// Steps after a read with formatting are in its program, whose shapes are one
/// more than its steps: their own points are still found, by the shapes'
/// places. The point of a chunk read by a step before is found so too.
#[test]
fn steps_after_a_read_with_formatting_find_their_own_points() {
    let asked = |document: &ReaderNodeRef| {
        let compared = CompareSelection {
            subject: element(document),
            before: Before::SelectionOf(StepPlace(0)),
            after: StepPlace(4),
            whole: false,
        };
        let mut asked = steps(document);
        asked.push(read_text(
            element(document),
            Point::Of(StepPlace(2), PointOf::ChunkStart),
        ));
        asked.push(caret(document));
        asked.push(Op::CompareSelection(BatchStep::boxed(compared)));
        asked
    };
    let others = [
        table::row::<ReadText>(),
        table::row::<Caret>(),
        table::row::<CompareSelection>(),
    ];
    let mut shapes = program(others.iter().map(|row| row.worst(1)).sum());
    for shape in [
        Shape::ReadText {
            at: Spot::Step(2, Of::ChunkStart),
            movement: None,
            reading: Reading::Units(RangeUnit::Line),
            count: 1,
            char_offset: false,
        },
        Shape::Caret { char_offset: false },
        Shape::CompareSelection {
            before: Spot::Step(0, Of::Selection),
            after: Spot::Step(5, Of::Selection),
            whole: false,
        },
    ] {
        shapes.push(shape).expect("a step of points read before it");
    }
    let mut answered = answer();
    let caret = answered.steps.first().cloned().expect("the caret's read");
    let line = answered.steps.get(2).cloned().expect("the line's read");
    let compared = StepAnswer {
        ran: None,
        read: StepRead::CompareSelection(same_selection()),
    };
    answered.steps.extend([line, caret, compared]);
    let outcomes = one_call(asked, &shapes, answered);
    let [
        StepOutcome::Done(Done::Caret(_)),
        StepOutcome::Done(Done::ReadRange(_)),
        StepOutcome::Done(Done::ReadTextWithFormatting(formatted)),
        StepOutcome::Done(Done::ReadText(line)),
        StepOutcome::Done(Done::Caret(_)),
        StepOutcome::Done(Done::CompareSelection(SelectionDifference::Unchanged)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!(formatted.chunks.first().text(), "one two\r");
    assert_eq!(line.chunks.first().text(), "one two\r");
}
