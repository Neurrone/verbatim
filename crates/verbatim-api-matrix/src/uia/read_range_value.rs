//! `read RangeValue` through UI Automation: the number of a control with a
//! range. Its `gone` is `step_read`'s: UI
//! Automation fills the element's cache in one call whatever property it
//! names.

use verbatim_model::property::{Number, PropertyId, PropertyValue};

use crate::common::control::{self, Controls};
use crate::common::{Api, Child, MockApp, property};

#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a read's answer, which may be none"
)]
fn number(number: f64) -> Option<PropertyValue> {
    let number = Number::finite(number).expect("a finite number");
    Some(PropertyValue::Number(number))
}

/// A fraction, which a control's text rounds; and a real slider's and a real
/// progress bar's position.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_changes();
    assert_eq!(
        property(&app, Child::Level, PropertyId::RangeValue),
        number(42.5)
    );
    drop(app);
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let read = |own| control::own(Api::Uia, own, PropertyId::RangeValue);
    assert_eq!(
        [read(on.slider), read(on.progress)],
        [number(40.0), number(43.0)]
    );
}

/// A text field, which has a value and no range.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_changes();
    assert_eq!(property(&app, Child::Notes, PropertyId::RangeValue), None);
}
