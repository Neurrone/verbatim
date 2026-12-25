//! The table, the sets and their answers.

use super::*;
use crate::{Role, StateSet, WindowHandle};

crate::property_set! {
    /// A set for the tests.
    struct Focus {
        name: props::Name,
        role: props::Role,
        states: props::States,
        window: props::NativeWindow,
    }
}

fn answer(id: PropertyId, value: Option<PropertyValue>) -> PropertyAnswer {
    PropertyAnswer { id, value }
}

#[test]
fn every_property_has_one_entry_in_the_table_in_order() {
    for (place, entry) in PROPERTIES.iter().enumerate() {
        assert_eq!(entry.id.entry(), entry);
        // A property left out of the table shifts every later one's place.
        assert_eq!(entry.id as usize, place, "{:?}", entry.id);
        assert_eq!(
            PROPERTIES.iter().position(|other| other.id == entry.id),
            Some(place)
        );
        assert_eq!(
            PROPERTIES
                .iter()
                .filter(|other| other.name == entry.name)
                .count(),
            1
        );
    }
    assert_eq!(PROPERTIES.len(), 64);
}

#[test]
fn every_property_is_read_by_some_interface() {
    for entry in PROPERTIES {
        assert!(
            entry.apis.uia || entry.apis.msaa || entry.apis.ia2,
            "{} is read by no interface",
            entry.name
        );
    }
}

#[test]
fn an_extension_names_a_property_by_its_entrys_name() {
    assert_eq!(
        PropertyId::named("automation id"),
        Some(PropertyId::AutomationId)
    );
    assert_eq!(PropertyId::named("colour"), None);
}

#[test]
fn a_set_lists_its_properties_in_field_order() {
    assert_eq!(
        Focus::PROPERTIES,
        [
            PropertyId::Name,
            PropertyId::Role,
            PropertyId::States,
            PropertyId::NativeWindow
        ]
    );
}

#[test]
fn a_sets_answer_parses_into_its_fields_in_any_order() {
    let values = PropertyValues(vec![
        answer(
            PropertyId::States,
            Some(PropertyValue::States(StateSet::new())),
        ),
        answer(
            PropertyId::Name,
            Some(PropertyValue::Text("Save".to_owned())),
        ),
        answer(PropertyId::NativeWindow, None),
        answer(PropertyId::Role, Some(PropertyValue::Role(Role::Button))),
    ]);
    let focus = Focus::parse(values).unwrap();
    assert_eq!(
        focus,
        Focus {
            name: Some("Save".to_owned()),
            role: Some(Role::Button),
            states: Some(StateSet::new()),
            window: None,
        }
    );
}

#[test]
fn a_set_goes_out_and_back_unchanged() {
    let focus = Focus {
        name: None,
        role: Some(Role::Button),
        states: Some(StateSet::new()),
        window: Some(WindowHandle::of::<7>()),
    };
    assert_eq!(Focus::parse(focus.clone().into_values()), Ok(focus));
}

#[test]
fn an_answer_missing_a_property_does_not_parse() {
    let values = PropertyValues(vec![
        answer(PropertyId::Name, None),
        answer(PropertyId::Role, None),
        answer(PropertyId::States, None),
    ]);
    assert_eq!(
        Focus::parse(values),
        Err(SetMismatch::Missing(PropertyId::NativeWindow))
    );
}

#[test]
fn an_answer_naming_a_property_twice_does_not_parse() {
    let values = PropertyValues(vec![
        answer(PropertyId::Name, None),
        answer(PropertyId::Name, None),
    ]);
    assert_eq!(
        Focus::parse(values),
        Err(SetMismatch::Repeated(PropertyId::Name))
    );
}

#[test]
fn an_answer_with_a_property_not_asked_does_not_parse() {
    let values = PropertyValues(vec![answer(PropertyId::Level, None)]);
    assert_eq!(
        Focus::parse(values),
        Err(SetMismatch::Unasked(PropertyId::Level))
    );
}

#[test]
fn an_answer_with_a_value_of_another_type_does_not_parse() {
    let values = PropertyValues(vec![
        answer(PropertyId::Name, Some(PropertyValue::Count(3))),
        answer(PropertyId::Role, None),
        answer(PropertyId::States, None),
        answer(PropertyId::NativeWindow, None),
    ]);
    assert_eq!(
        Focus::parse(values),
        Err(SetMismatch::WrongKind {
            id: PropertyId::Name,
            found: ValueKind::Count
        })
    );
}

/// A value of another type is refused naming the type it had, whichever
/// that is.
#[test]
fn a_wrong_value_names_its_own_type() {
    let others = [
        (PropertyValue::Flag(true), ValueKind::Flag),
        (
            PropertyValue::Rect(crate::tree::Rect {
                left: 0,
                top: 0,
                width: 4,
                height: 2,
            }),
            ValueKind::Rect,
        ),
        (
            PropertyValue::Window(WindowHandle::of::<9>()),
            ValueKind::Window,
        ),
        (
            PropertyValue::Process(crate::Pid::of::<7>()),
            ValueKind::Process,
        ),
        (PropertyValue::Number(half()), ValueKind::Number),
    ];
    for (value, found) in others {
        let values = PropertyValues(vec![answer(PropertyId::Name, Some(value))]);
        assert_eq!(
            Focus::parse(values),
            Err(SetMismatch::WrongKind {
                id: PropertyId::Name,
                found
            })
        );
    }
}

/// Each way an answer breaks the protocol, as the log tells it, by the
/// property's name.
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

#[test]
fn values_travel_as_json_and_back() {
    let values = Focus {
        name: Some("Save".to_owned()),
        role: None,
        states: None,
        window: Some(WindowHandle::of::<9>()),
    }
    .into_values();
    let json = serde_json::to_string(&values).unwrap();
    assert_eq!(
        serde_json::from_str::<PropertyValues>(&json).unwrap(),
        values
    );
}

/// The number 0.5.
fn half() -> Number {
    Number::finite(0.5).unwrap()
}

/// A number that is not finite is refused, as a value and as the `null`
/// JSON writes for it; and a whole number is written as Python writes it.
#[test]
fn a_number_is_finite_and_rounds_as_pythons() {
    for refused in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(Number::finite(refused), None);
    }
    assert!(serde_json::from_str::<Number>("null").is_err());
    assert_eq!(serde_json::to_string(&half()).unwrap(), "0.5");
    assert_eq!(serde_json::from_str::<Number>("0.5").unwrap(), half());
    for (number, written) in [
        (-0.4, "0"),
        (0.5, "0"),
        (1.5, "2"),
        (-2.6, "-3"),
        (51.0, "51"),
    ] {
        assert_eq!(Number::finite(number).unwrap().rounded(), written);
    }
}

#[test]
fn a_number_equals_itself() {
    assert_eq!(half(), half());
    assert_ne!(Number::finite(0.5), Number::finite(0.25));
}

/// A property set names each detail one of whose properties it holds,
/// and the settings' details choose a set that keeps every property
/// no setting switches.
#[test]
fn node_details_are_named_by_a_set_and_choose_one() {
    assert_eq!(
        NodeDetailSet::named_by(&[PropertyId::Name, PropertyId::SetSize, PropertyId::Cell]),
        NodeDetailSet::of(&[NodeDetail::Position, NodeDetail::Cell])
    );
    assert_eq!(
        NodeDetailSet::named_by(&[PropertyId::Name, PropertyId::Value]),
        NodeDetailSet::NONE
    );
    let base = [
        PropertyId::Name,
        PropertyId::Description,
        PropertyId::PositionInSet,
        PropertyId::SetSize,
        PropertyId::Level,
    ];
    assert_eq!(
        NodeDetailSet::of(&[NodeDetail::Level]).choose(&base),
        [PropertyId::Name, PropertyId::Level]
    );
    assert_eq!(NodeDetailSet::ALL.choose(&base), base);
    assert_eq!(
        NodeDetailSet::named_by(&NodeDetailSet::ALL.choose(&base)),
        NodeDetailSet::of(&[
            NodeDetail::Description,
            NodeDetail::Position,
            NodeDetail::Level
        ])
    );
}
