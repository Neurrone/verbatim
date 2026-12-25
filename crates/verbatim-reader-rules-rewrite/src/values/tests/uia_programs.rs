//! What a program tells of an element beside its cache: the one that found it, or
//! one of its own.

use verbatim_model::State;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::{NodeRef, ReadSet};
use verbatim_windows_calls::api::program::{
    Beside, ProgramAnswer, ProgramFailure, Shape, Shapes, StepAnswer, StepRead,
};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::raw::{Raw, RawAnswer};

use super::{
    COMBO_BOX, IS_VALUE_PATTERN_AVAILABLE, WINDOW, by_worker, element, element_reading, shown,
    states,
};
use crate::platform::{CallError, ReadsBy, Value};
use crate::scripted::{Script, el};
use crate::values::{ControlReads, Told, uia};

/// `property` of an element that caches `values`, in an outpost whose program of
/// `shape` answers `told`, with `calls` scripted, and how many calls into the
/// application were made.
fn by_program(
    values: &[(UiaPropertyId, Value)],
    (shape, told): (Shape, Result<StepRead<ObjectId>, ProgramFailure>),
    calls: impl FnOnce(&mut Script),
    property: PropertyId,
) -> (Option<PropertyValue>, u32) {
    let mut script = element_reading(ReadsBy::Programs, values);
    let mut shapes = Shapes::new();
    shapes.push(shape).expect("a step of no point");
    let answer = told.map(|read| ProgramAnswer {
        text: Ok(false),
        steps: vec![StepAnswer { ran: None, read }],
    });
    script.world().ran((el("e"), Vec::new()), &shapes, &answer);
    calls(script.world());
    let read = by_worker(&mut script, &[property]).expect("a read");
    assert!(script.world().done(), "{script:?}");
    let value = read.0.into_iter().next().expect("one value").value;
    (value.expect("a value"), script.take_counts().uia)
}

/// Read by a step that joins no program, a text's document is asked by a program
/// of its own, in one request, and by calls when that fails.
#[test]
fn a_texts_document_is_asked_by_one_program() {
    let read = |told, calls: fn(&mut Script)| {
        let values = [(uia::HAS_TEXT, Value::Bool(true))];
        by_program(&values, (Shape::ReadOnly, told), calls, PropertyId::States)
    };
    let told = |told| Ok(StepRead::ReadOnly(Ok(told)));
    let only = || Some(states(&[State::ReadOnly]));
    assert_eq!(read(told(Some(Ok(true))), |_| ()), (only(), 1));
    assert_eq!(read(told(Some(Ok(false))), |_| ()), (Some(states(&[])), 1));
    let failed = Err(ProgramFailure::Execute(-7));
    let calls = |script: &mut Script| {
        let document = Ok::<_, CallError>(Some(el("document")));
        let only = Ok::<_, CallError>(Value::Bool(true));
        script
            .document(el("e"), document)
            .attribute(el("document"), uia::IS_READ_ONLY, only);
    };
    assert_eq!(read(failed, calls), (only(), 4));
}

/// So is the name of the item selected in a combo box with no `Value` pattern,
/// none where no item is.
#[test]
fn a_combo_boxs_selected_name_is_asked_by_one_program() {
    let read = |name| {
        let values = [
            (uia::CONTROL_TYPE, Value::I4(COMBO_BOX)),
            (IS_VALUE_PATTERN_AVAILABLE, Value::Bool(false)),
        ];
        let told = Ok(StepRead::Selected(Ok(name)));
        by_program(&values, (Shape::Selected, told), |_| (), PropertyId::Value)
    };
    let raw = |vt, v| Raw::Variant(Box::new(RawAnswer { vt, v }));
    let dark = raw(8, Raw::Str("Dark".into()));
    assert_eq!(read(Ok(dark)), (Some(shown("Dark")), 1));
    assert_eq!(read(Ok(raw(11, Raw::Bool(false)))), (None, 1));
    assert_eq!(read(Err(-7)), (None, 1));
}

/// What the program that found a combo box in a text told of its selected item is
/// taken with no call.
#[test]
fn a_combo_box_a_program_found_has_the_name_the_program_told() {
    let mut script = element(&[
        (uia::CONTROL_TYPE, Value::I4(COMBO_BOX)),
        (IS_VALUE_PATTERN_AVAILABLE, Value::Bool(false)),
    ]);
    let mut reads = ControlReads::new(&ReadSet::<NodeRef>::of(&[PropertyId::Value]));
    let name = Raw::Variant(Box::new(RawAnswer {
        vt: 8,
        v: Raw::Str("Dark".into()),
    }));
    let told = Told {
        read_only: None,
        beside: Beside {
            selected: Some(name),
            ..Beside::NONE
        },
    };
    let read = reads.read(&mut script, &el("e"), WINDOW, told);
    let value = read.expect("a read").0.remove(0).value;
    assert_eq!(value, Ok(Some(shown("Dark"))));
    assert_eq!(script.take_counts().uia, 0);
}
