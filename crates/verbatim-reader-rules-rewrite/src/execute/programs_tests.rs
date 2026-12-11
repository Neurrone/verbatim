//! Remote programs over a scripted world (`crate::programs`): a run of
//! text steps is one typed call, its registers read as the calls' read is,
//! and a window whose provider runs no program is read by calls from then
//! on, chosen alike live and in the replay, since both run this logic over
//! the API's answers.

use verbatim_protocol::api::program::{
    CaretAnswer, ProgramAnswer, ProgramFailure, Shape, Shapes, StepAnswer, StepRead,
};
use verbatim_protocol::api::uia::UiaPropertyId;
use verbatim_protocol::ids::ObjectId;
use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::batch::{BatchStep, Caret, Missing, Op, Sealed, StepOutcome, Subject};
use verbatim_protocol::utf16::Utf16;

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
