//! What a step's condition decides.

use super::super::calls_tests::{Reader, read};
use super::{caret, caret_at, element, focus, focuses_document, read_of, read_text};
use crate::platform::CallError;
use crate::scripted::{Script, el};
use verbatim_protocol::peer::batch::{
    BatchStep, Caret, Check, Condition as When, Done, Earlier, Holds, Op, Point, PointOf, Read,
    ReadSet, StepHolds, StepOutcome, StepPlace, Subject, TextCondition,
};
use verbatim_protocol::peer::batch::{ComparePoints, SelectionEdge};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit as RangeUnit};
use verbatim_windows_calls::failure::{AppFailure, FailureCode, GoneBy};

/// Scripts Notepad's document as the focus, its text of 20 characters with
/// `selected` selected.
fn reads_a_text(script: &mut Script, selected: (usize, usize)) {
    focuses_document(script, true, &[]);
    script.document_of(el("document"), "one two\rred fox\rend\r");
    let selected = script.span(el("document"), selected.0, selected.1);
    script.selection(el("document"), Ok(Some(vec![selected])));
}

/// A step is skipped for its condition alone: one whose test does not
/// hold, or whose test is of a step refused, failed or skipped, of which
/// nothing is known, is skipped, and so is its negation; a step naming the
/// answer of a step not run is not there; and a text step's condition
/// that compares two points tests their order, a comparison that fails
/// failing the step whatever its negation. Core's conditions are the
/// protocol's, not NVDA's.
#[test]
fn a_step_is_skipped_for_its_condition_alone() {
    let when = |step: Read, test, negated| {
        let when = Some(When { test, negated });
        Op::from(BatchStep { step, when })
    };
    let found = |on| StepHolds {
        on: StepPlace(on),
        check: Check::Found,
    };
    let when_caret = |test, negated| {
        let when = Some(TextCondition { test, negated });
        let step = Caret {
            subject: focus_subject(),
            char_offset: true,
        };
        Op::from(BatchStep { step, when })
    };
    let order = |point, than| Holds::NotAfter { point, than };
    let caret_of = |step| Point::Of(StepPlace(step), PointOf::Caret);
    let read_step = |subject| Read {
        subject,
        set: ReadSet::new(),
    };
    let focus_read = || read_step(focus_subject());
    let none = Subject::earlier(Earlier::fixture(StepPlace(0), Some(9)));
    let mut reader = Reader::new();
    let script = reader.script();
    reads_a_text(script, (0, 0));
    let outcomes = reader.ask(vec![caret(focus_subject())]);
    let [StepOutcome::Done(Done::Caret(start))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    // Past the text Core was told follows it.
    let outside = Point::Held {
        anchor: start.caret.clone(),
        offset: 99,
    };
    // The caret batch kept objects 0 and 1, so this batch's reads keep
    // from 2 on.
    let focus_read_as = |number| format!("Done(Read({}))", read_of(number, 31));
    let not_there = || "NotThere(Object)".to_owned();
    let skipped = || "Skipped".to_owned();
    let outside_text = || "Refused(OutsideText)".to_owned();
    let steps = vec![
        (focus(), focus_read_as(2)),
        (read(none, Vec::new()), not_there()),
        (when(focus_read(), found(1), false), skipped()),
        (when(focus_read(), found(1), true), focus_read_as(3)),
        // Each names the answer of a step that was not run.
        (
            read(
                Subject::earlier(Earlier::fixture(StepPlace(2), None)),
                Vec::new(),
            ),
            not_there(),
        ),
        (
            when(
                read_step(Subject::earlier(Earlier::fixture(StepPlace(2), None))),
                found(0),
                false,
            ),
            not_there(),
        ),
        (caret(focus_subject()), caret_at(4, 5)),
        (when_caret(Holds::Step(found(1)), false), skipped()),
        (
            when_caret(order(caret_of(7), Point::End), false),
            not_there(),
        ),
        (
            when_caret(order(outside.clone(), Point::End), false),
            outside_text(),
        ),
        (when_caret(order(outside, Point::End), true), outside_text()),
        (
            when_caret(order(Point::Start, Point::End), false),
            caret_at(6, 7),
        ),
        (
            when_caret(order(Point::End, Point::Start), false),
            skipped(),
        ),
        (when(focus_read(), found(9), true), skipped()),
    ];
    let (steps, expected): (Vec<_>, Vec<_>) = steps.into_iter().unzip();
    // Each step not skipped reads the focus again, nine of them.
    for step in 0..9 {
        focuses_document(reader.script(), step == 0, &[]);
    }
    let outcomes = reader.ask(steps);
    let outcomes: Vec<_> = outcomes
        .iter()
        .map(|outcome| format!("{outcome:?}"))
        .collect();
    assert_eq!(outcomes, expected);
}

/// A caret pass compares a point with the selection a caret step held
/// before the key, by either of its ends, as NVDA's `_hasCaretMoved`
/// compares the caret's bookmark (`nvda/source/editableText.py` 127 to
/// 137); a baseline the outpost no longer holds is not there.
#[test]
fn a_pass_compares_with_the_held_selections_ends() {
    let mut reader = Reader::new();
    let script = reader.script();
    reads_a_text(script, (4, 12));
    let first = Subject::earlier(Earlier::fixture(StepPlace(0), None));
    let outcomes = reader.ask(vec![focus(), caret(first)]);
    let [
        StepOutcome::Done(Done::Read(focused)),
        StepOutcome::Done(Done::Caret(start)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let subject = || element(&focused.node);
    let compared = |point, than| {
        Op::ComparePoints(BatchStep::boxed(ComparePoints {
            subject: subject(),
            point,
            than,
        }))
    };
    let end = |end| Point::Baseline {
        baseline: start.held.clone(),
        end,
    };
    // The held ends are taken as they were read: each comparison is the one
    // call.
    use SelectionEdge::{End, Start};
    for (point, than, order) in [
        (Start, End, "Before"),
        (End, Start, "After"),
        (End, End, "Same"),
    ] {
        reader.worker.platform.take_counts();
        let outcomes = reader.ask(vec![compared(end(point), end(than))]);
        assert_eq!(
            format!("{outcomes:?}"),
            format!("[Done(ComparePoints({order}))]")
        );
        assert_eq!(reader.worker.platform.take_counts().uia, 1);
    }
    // A provider's error says that the points are of two texts; any other
    // failure keeps its name, since no fact about the text came of it.
    let two_texts = FailureCode::try_from(0x8000_4005_u32.cast_signed());
    let two_texts = CallError::Failed(AppFailure::Code(two_texts.expect("a failure code")));
    let failures = [
        (two_texts, "[Refused(OutsideText)]"),
        (
            CallError::Failed(AppFailure::TimedOut),
            "[Failed(Call(TimedOut))]",
        ),
        (CallError::Gone(GoneBy::Check), "[NotThere(Object)]"),
    ];
    for (error, answer) in failures {
        let script = reader.script();
        let (from, to) = (
            script.span(el("document"), 4, 4),
            script.span(el("document"), 12, 12),
        );
        script.compare(from, Endpoint::Start, to, Endpoint::Start, Err(error));
        let outcomes = reader.ask(vec![compared(end(Start), end(End))]);
        assert_eq!(format!("{outcomes:?}"), answer);
    }
    let gone = Point::Baseline {
        baseline: verbatim_protocol::peer::fixtures::sent(99, 1),
        end: SelectionEdge::Start,
    };
    let outcomes = reader.ask(vec![compared(gone, end(End))]);
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Id)]");
}

/// A caret pass after a key, as Core's caret wait asks it (its caret read, the
/// selection's two ends compared with the baseline the read before the key
/// held, and the caret's line), is one call into the application, its remote
/// program: the baseline's ends were held as that read found them, so no call
/// makes them again.
#[test]
fn a_caret_pass_is_one_call_into_the_application() {
    use verbatim_protocol::peer::Time;
    use verbatim_protocol::peer::batch::Order;
    use verbatim_windows_calls::api::program::{
        CaretAnswer, Of, ProgramAnswer, ProgramFailure, Reading, Shape, Shapes, Spot, StepAnswer,
        StepRead, TextAnswer, UnitAnswer,
    };
    use verbatim_windows_calls::utf16::Utf16;
    // A caret read's step and its registers: an empty selection.
    let caret_step = || StepAnswer {
        ran: None,
        read: StepRead::Caret(CaretAnswer {
            has: Ok(true),
            range: Ok(Some(el("selection"))),
            caret: Ok(Some(el("caret"))),
            empty: Ok(true),
            end: Ok(None),
            from_top: Err(ProgramFailure::MissingResult(9)),
            before: None,
        }),
    };
    let mut shapes = Shapes::new();
    let read = Shape::Caret { char_offset: false };
    shapes.push(read).expect("a step with no point");
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true, &[]);
    script.now(Time(5));
    let answer = ProgramAnswer {
        text: Ok(true),
        steps: vec![caret_step()],
    };
    script.ran((el("document"), Vec::new()), &shapes, &Ok(answer));
    let caret = |subject| {
        Op::Caret(BatchStep::boxed(Caret {
            subject,
            char_offset: false,
        }))
    };
    let first = Subject::earlier(Earlier::fixture(StepPlace(0), None));
    let outcomes = reader.ask(vec![focus(), caret(first)]);
    let [
        StepOutcome::Done(Done::Read(focused)),
        StepOutcome::Done(Done::Caret(start)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let compare = |of, end| {
        Op::ComparePoints(BatchStep::boxed(ComparePoints {
            subject: element(&focused.node),
            point: Point::Of(StepPlace(0), of),
            than: Point::Baseline {
                baseline: start.held.clone(),
                end,
            },
        }))
    };
    let pass = vec![
        caret(element(&focused.node)),
        compare(PointOf::SelectionStart, SelectionEdge::Start),
        compare(PointOf::SelectionEnd, SelectionEdge::End),
        read_text(
            element(&focused.node),
            Point::Of(StepPlace(0), PointOf::Caret),
        ),
    ];
    for (index, of) in [(0, Of::SelectionStart), (1, Of::SelectionEnd)] {
        let compared = Shape::ComparePoints {
            point: Spot::Step(0, of),
            than: Spot::Imported(index),
        };
        shapes
            .push(compared)
            .expect("a step of points read and imported");
    }
    let line = Shape::ReadText {
        at: Spot::Step(0, Of::Caret),
        movement: None,
        reading: Reading::Units(RangeUnit::Line),
        count: 1,
        char_offset: false,
    };
    shapes.push(line).expect("a step of a point read");
    let compared = || StepAnswer {
        ran: None,
        read: StepRead::ComparePoints(Ok(0)),
    };
    let line = StepAnswer {
        ran: None,
        read: StepRead::ReadText(TextAnswer {
            moved: Ok(0),
            first: UnitAnswer {
                start: Ok(Some(el("line"))),
                range: Ok(Some(el("line"))),
                text: Ok(Some(Utf16::from("one two\r"))),
                before: Some(Ok(Some(Utf16::from("one")))),
            },
            rest: Vec::new(),
            found: Vec::new(),
            ended: Vec::new(),
            span: None,
            end: Ok(Some(el("end"))),
            before: None,
        }),
    };
    let answer = ProgramAnswer {
        text: Ok(true),
        steps: vec![caret_step(), compared(), compared(), line],
    };
    let script = reader.script();
    script.now(Time(6));
    // The baseline's two ends, each the caret of its empty selection.
    let imported = vec![el("caret"), el("caret")];
    script.ran((el("document"), imported), &shapes, &Ok(answer));
    reader.worker.platform.take_counts();
    let outcomes = reader.ask(pass);
    assert_eq!(reader.worker.platform.take_counts().uia, 1);
    assert!(reader.script().done(), "{:?}", reader.worker.platform);
    let [
        StepOutcome::Done(Done::Caret(_)),
        StepOutcome::Done(Done::ComparePoints(Order::Same)),
        StepOutcome::Done(Done::ComparePoints(Order::Same)),
        StepOutcome::Done(Done::ReadText(line)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let line = line.chunks.first();
    assert_eq!((line.text(), line.offset()), ("one two\r", 3));
}
