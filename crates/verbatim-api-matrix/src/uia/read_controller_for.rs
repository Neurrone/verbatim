//! `read ControllerFor` through UI Automation: the elements an element controls,
//! by their runtime ids, over mockapp's fixture of details. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{Api, Child, MockApp, property};

/// The runtime id of the one element it names.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    let Some(PropertyValue::RuntimeId(id)) = property(&app, Child::Notes, PropertyId::RuntimeId)
    else {
        panic!("the element has a runtime id");
    };
    assert_eq!(
        property(&app, Child::Level, PropertyId::ControllerFor),
        Some(PropertyValue::RuntimeIds(vec![id]))
    );
}

/// An element that controls nothing.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(property(&app, Child::Bare, PropertyId::ControllerFor), None);
}
