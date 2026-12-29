//! Remote programs over a scripted world (`crate::programs`): a run of
//! text steps is one typed call, its registers read as the calls' read is,
//! and a window whose provider runs no program is read by calls from then
//! on, chosen alike live and in the replay, since both run this logic over
//! the API's answers.

use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::batch::{
    BatchStep, Caret, ComparePoints, Missing, Op, Order, Point, PointOf, ReadRange, Select,
    StepOutcome, StepPlace,
};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_windows_calls::api::program::{
    CaretAnswer, Ends, ProgramAnswer, ProgramFailure, Shape, Shapes, Spot, StepAnswer, StepRead,
};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::calls_tests::{IN_EDIT, Reader, place};
use super::steps_tests::{self, element};
use crate::platform::{CallError, Value};
use crate::scripted::{Script, el};
use verbatim_test_log::{kinds, logged};

/// A caret read of the focus, counting the characters before it.
fn caret() -> Op {
    Op::Caret(BatchStep::boxed(Caret {
        subject: focus_subject(),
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
        kinds(&lines).contains(&verbatim_log::LineKind::UiaClassicFallback),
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
        !kinds(&lines).contains(&verbatim_log::LineKind::UiaClassicFallback),
        "no program was sent, so none fell back: {lines:?}"
    );
}

/// The focus's text from its start to its end, read as one program, each
/// line without its end's spaces when `trim`.
fn whole_text(trim: bool) -> Op {
    Op::ReadRange(BatchStep::boxed(ReadRange {
        subject: focus_subject(),
        start: Point::Start,
        end: Point::End,
        through: None,
        trim,
    }))
}

/// Whether the focus's start lies before its end, read as one program.
fn start_than_end() -> Op {
    Op::ComparePoints(BatchStep::boxed(ComparePoints {
        subject: focus_subject(),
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

/// The calls' read of the focus's caret after a program answered no step:
/// the document gives no selection, so the caret is not there.
fn caret_by_calls(script: &mut Script) {
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(Vec::<ObjectId>::new())),
    );
}

/// How many of `lines` are a program's fallback.
fn fallbacks(lines: &[verbatim_test_log::Line]) -> usize {
    lines
        .iter()
        .filter(|line| line.kind == verbatim_log::LineKind::UiaClassicFallback)
        .count()
}

/// A program that finds the text has no text pattern answers no step, as
/// the calls answer for that: the step runs by calls with no fallback
/// logged, and the window still runs programs.
#[test]
fn a_text_a_program_does_not_find_is_read_by_calls_and_programs_go_on() {
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true);
    let not_found = ProgramAnswer {
        text: Ok(false),
        steps: Vec::new(),
    };
    script.ran(
        (el("document"), Vec::new()),
        &caret_program(),
        &Ok(not_found),
    );
    caret_by_calls(script);
    let (outcomes, lines) = logged(|| reader.ask(vec![caret()]));
    assert!(
        matches!(
            outcomes.as_slice(),
            [StepOutcome::NotThere(Missing::Object)]
        ),
        "{outcomes:?}"
    );
    assert_eq!(fallbacks(&lines), 0, "{lines:?}");
    let script = reader.script();
    focuses_document(script, false);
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

/// A program that fails for a reason of its run, not of the provider, and
/// a text whose pattern failed, each fall back once, logged, and leave the
/// window running programs.
#[test]
fn a_failed_run_falls_back_once_and_the_window_still_runs_programs() {
    let mut reader = Reader::running_programs();
    let failed_text = ProgramAnswer {
        text: Err(ProgramFailure::Uia(5)),
        steps: Vec::new(),
    };
    for (first, answer) in [
        (true, Err(ProgramFailure::MissingResult(2))),
        (false, Ok(failed_text)),
    ] {
        let script = reader.script();
        focuses_document(script, first);
        script.ran((el("document"), Vec::new()), &caret_program(), &answer);
        caret_by_calls(script);
        let (outcomes, lines) = logged(|| reader.ask(vec![caret()]));
        assert!(
            matches!(
                outcomes.as_slice(),
                [StepOutcome::NotThere(Missing::Object)]
            ),
            "{outcomes:?}"
        );
        assert_eq!(fallbacks(&lines), 1, "{answer:?}: {lines:?}");
    }
    let script = reader.script();
    focuses_document(script, false);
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

/// A comparison of the caret a caret read found with the text's start,
/// both of the focus, which each step may read anew, so each is a program
/// of its own: the second imports the caret the first held.
#[test]
fn a_point_an_earlier_program_read_is_imported_into_the_next() {
    let compare = Op::ComparePoints(BatchStep::boxed(ComparePoints {
        subject: focus_subject(),
        point: Point::Of(StepPlace(0), PointOf::Caret),
        than: Point::Start,
    }));
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true);
    script.ran(
        (el("document"), Vec::new()),
        &caret_program(),
        &Ok(caret_answer()),
    );
    focuses_document(script, false);
    let compared = Shape::ComparePoints {
        point: Spot::Imported(0),
        than: Spot::Start,
    };
    script.ran(
        (el("document"), vec![el("caret")]),
        &one_step(compared),
        &Ok(answered(StepRead::ComparePoints(Ok(3)))),
    );
    let outcomes = reader.ask(vec![caret(), compare]);
    let [
        StepOutcome::Done(Done::Caret(caret)),
        StepOutcome::Done(Done::ComparePoints(order)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!((caret.char_offset, *order), (Some(3), Order::After));
}

/// A program ends after a step that acts, though the next step is of the same
/// text and would fit it: the caret read after a select is a program of its own.
#[test]
fn a_program_ends_after_a_step_that_acts() {
    let mut reader = Reader::running_programs();
    steps_tests::focuses_document(reader.script(), true, &[]);
    let outcomes = reader.ask(vec![steps_tests::focus()]);
    let [StepOutcome::Done(Done::Read(focused))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let select = Op::from(Select {
        subject: element(&focused.node),
        start: Point::Start,
        end: Point::End,
        through: None,
    });
    let caret = Op::from(Caret {
        subject: element(&focused.node),
        char_offset: true,
    });
    let selected = Shape::Select(Ends {
        start: Spot::Start,
        end: Spot::End,
        through: None,
    });
    let script = reader.script();
    script.now(Time(6));
    script.ran(
        (el("document"), Vec::new()),
        &one_step(selected),
        &Ok(answered(StepRead::Select)),
    );
    script.now(Time(6));
    script.ran(
        (el("document"), Vec::new()),
        &caret_program(),
        &Ok(caret_answer()),
    );
    let outcomes = reader.ask(vec![select, caret]);
    let [
        StepOutcome::Done(Done::Select(began)),
        StepOutcome::Done(Done::Caret(caret)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!((*began, caret.char_offset), (Time(6), Some(3)));
}

/// A step the program ran conditionally that found nothing, or whose
/// register failed, stops the program's reads there: the steps from it on
/// run by calls, the failure logged as a fallback.
#[test]
fn a_step_a_program_did_not_find_or_failed_runs_by_calls() {
    let mut reader = Reader::running_programs();
    for (first, ran, logged_fallbacks) in [
        (true, Ok(false), 0),
        (false, Err(ProgramFailure::Uia(7)), 1),
    ] {
        let mut answer = caret_answer();
        answer.steps[0].ran = Some(ran);
        let script = reader.script();
        focuses_document(script, first);
        script.ran((el("document"), Vec::new()), &caret_program(), &Ok(answer));
        caret_by_calls(script);
        let (outcomes, lines) = logged(|| reader.ask(vec![caret()]));
        assert!(
            matches!(
                outcomes.as_slice(),
                [StepOutcome::NotThere(Missing::Object)]
            ),
            "{ran:?}: {outcomes:?}"
        );
        assert_eq!(fallbacks(&lines), logged_fallbacks, "{ran:?}: {lines:?}");
    }
}

/// The remote-program contract suite's path: a step read by calls, its
/// focus imported as a program's text, and handed back as the program's
/// read of the step, answers the step as the calls answer it.
#[test]
fn a_step_read_by_calls_and_taken_as_a_programs_read_answers_as_the_calls() {
    use crate::arena::Names;
    use crate::run::Run;
    use crate::worker::Outcome;
    use verbatim_protocol::peer::FromOutpost;
    use verbatim_protocol::peer::batch::Batch;
    let mut reader = Reader::new();
    let script = reader.script();
    // As `focuses_document`, with no clock read, since no program is sent.
    script.focused(&[UiaPropertyId(30020)], Ok::<_, CallError>(el("document")));
    script.caches("document", UiaPropertyId(30020), &Value::I4(31));
    place(script, IN_EDIT, true);
    caret_by_calls(script);
    let batch = Batch::new(vec![caret()], Vec::new()).expect("a well-formed batch");
    let run = Run::of_test(1, batch).by_rules(crate::scripted::rules::rules());
    let subject: verbatim_protocol::peer::Subject<verbatim_protocol::peer::TextNodeRef> =
        focus_subject();
    let outcome =
        reader
            .worker
            .steps_by::<FromOutpost>(run, Names::new(), |platform, mut segment| {
                let of = segment
                    .import(platform, subject.named())
                    .expect("the focus is found");
                let raw = segment.read_by_calls(platform).expect("the caret is read");
                segment
                    .take_program_reads(platform, &of, (0, 0), vec![raw], false)
                    .expect("a read of the step");
                Ok(())
            });
    assert!(reader.script().done(), "{:?}", reader.worker.platform);
    let Outcome::Ran(run) = outcome else {
        panic!("{outcome:?}");
    };
    let outcomes = run.finish();
    assert!(
        matches!(
            outcomes.as_slice(),
            [StepOutcome::NotThere(Missing::Object)]
        ),
        "{outcomes:?}"
    );
}
