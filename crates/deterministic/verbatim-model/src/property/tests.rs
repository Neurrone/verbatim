//! The table, its details and its numbers.

use super::*;
#[test]
fn every_property_has_a_name_of_its_own() {
    for entry in PROPERTIES {
        assert_eq!(PropertyId::named(entry.name), Some(entry.id));
    }
}

/// The number 0.5.
fn half() -> Number {
    Number::finite(0.5).unwrap()
}

/// A number that is not finite is refused, as a value and as the `null`
/// JSON writes for it; another number is not equal to it; and a whole number is written as Python writes it.
#[test]
fn a_number_is_finite_and_rounds_as_pythons() {
    for refused in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(Number::finite(refused), None);
    }
    assert!(serde_json::from_str::<Number>("null").is_err());
    assert_eq!(serde_json::to_string(&half()).unwrap(), "0.5");
    assert_ne!(Number::finite(0.25), Some(half()));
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
