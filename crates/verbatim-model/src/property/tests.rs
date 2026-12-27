//! The table, its details and its numbers.

use super::*;
#[test]
fn every_property_has_a_name_of_its_own() {
    for entry in PROPERTIES {
        assert_eq!(PropertyId::named(entry.name), Some(entry.id));
    }
}

#[test]
fn every_property_is_read_by_some_interface() {
    for entry in PROPERTIES {
        assert!(
            entry.apis.uia.is_some() || entry.apis.msaa || entry.apis.ia2,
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
