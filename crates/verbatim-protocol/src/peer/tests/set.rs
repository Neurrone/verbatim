//! What a set's parse takes for its answer: every property once, of its type,
//! and nothing else.

use verbatim_model::property::{Number, PropertyId, PropertyValue, ValueKind};
use verbatim_model::{Pid, Rect, Role, StateSet, WindowHandle};

use crate::peer::set::{PropertySet, SetMismatch, property_set, props};
use crate::peer::{PropertyRead, PropertyReads};

property_set! {
    /// A set of several types.
    struct Several, SeveralFields {
        name: props::Name,
        role: props::Role,
        states: props::States,
        window: props::NativeWindow,
    }
}

fn answer(id: PropertyId, value: Option<PropertyValue>) -> PropertyRead {
    PropertyRead {
        id,
        value: Ok(value),
    }
}

/// Why `answers` are not the set's.
fn refused(answers: Vec<PropertyRead>) -> SetMismatch {
    Several::parse(PropertyReads(answers)).unwrap_err()
}

#[test]
fn a_sets_answer_parses_into_its_fields_in_any_order() {
    let states = Some(PropertyValue::States(StateSet::new()));
    let name = Some(PropertyValue::Text("Save".to_owned()));
    let values = PropertyReads(vec![
        answer(PropertyId::States, states),
        answer(PropertyId::Name, name),
        answer(PropertyId::NativeWindow, None),
        answer(PropertyId::Role, Some(PropertyValue::Role(Role::Button))),
    ]);
    let read = Several::parse(values).unwrap();
    assert_eq!(read.name(), Ok(Some(&"Save".to_owned())));
    assert_eq!(read.role(), Ok(Some(&Role::Button)));
    assert_eq!(read.states(), Ok(Some(&StateSet::new())));
    assert_eq!(read.window(), Ok(None));
}

#[test]
fn an_answer_missing_a_property_does_not_parse() {
    let missing = refused(vec![
        answer(PropertyId::Name, None),
        answer(PropertyId::Role, None),
        answer(PropertyId::States, None),
    ]);
    assert_eq!(missing, SetMismatch::Missing(PropertyId::NativeWindow));
}

#[test]
fn an_answer_naming_a_property_twice_does_not_parse() {
    let repeated = refused(vec![
        answer(PropertyId::Name, None),
        answer(PropertyId::Name, None),
    ]);
    assert_eq!(repeated, SetMismatch::Repeated(PropertyId::Name));
}

#[test]
fn an_answer_with_a_property_not_asked_does_not_parse() {
    let unasked = refused(vec![answer(PropertyId::Level, None)]);
    assert_eq!(unasked, SetMismatch::Unasked(PropertyId::Level));
}

/// A value of another type is refused naming the type it had, whichever
/// that is.
#[test]
fn a_wrong_value_names_its_own_type() {
    let rect = Rect {
        left: 0,
        top: 0,
        width: 4,
        height: 2,
    };
    let half = Number::finite(0.5).unwrap();
    for (value, found) in [
        (PropertyValue::Count(3), ValueKind::Count),
        (PropertyValue::Flag(true), ValueKind::Flag),
        (PropertyValue::Rect(rect), ValueKind::Rect),
        (
            PropertyValue::Window(WindowHandle::of::<9>()),
            ValueKind::Window,
        ),
        (PropertyValue::Process(Pid::of::<7>()), ValueKind::Process),
        (PropertyValue::Number(half), ValueKind::Number),
    ] {
        let id = PropertyId::Name;
        let wrong = refused(vec![answer(id, Some(value))]);
        assert_eq!(wrong, SetMismatch::WrongKind { id, found });
    }
}

/// Each way an answer breaks the protocol, in words, by the property's name.
#[test]
fn a_mismatch_names_the_property() {
    let mismatches = [
        SetMismatch::Missing(PropertyId::NativeWindow),
        SetMismatch::Repeated(PropertyId::Name),
        SetMismatch::Unasked(PropertyId::Level),
        SetMismatch::WrongKind {
            id: PropertyId::Role,
            found: ValueKind::Count,
        },
    ];
    assert_eq!(
        mismatches.map(|mismatch| mismatch.to_string()),
        [
            "no answer for window",
            "two answers for name",
            "an answer for level, not asked",
            "role answered as Count, declared Role",
        ]
    );
}
