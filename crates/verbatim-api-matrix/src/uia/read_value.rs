//! `read Value` through UI Automation: one read of the property per outcome
//! of its own, over mockapp's fixture. Its `gone` is `step_read`'s: UI
//! Automation fills the element's cache in one call whatever property it
//! names.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::walk::StepMove::{self, LastChild, Previous};

use crate::common::control::{self, Controls};
use crate::common::{Api, Child, MockApp, answer_alone, path, path_name, property, text, window};

/// The value of what `steps` lead to from the window.
fn chosen(app: &MockApp, steps: &[StepMove]) -> Option<PropertyValue> {
    let to_it = path(window(app), steps, &[PropertyId::Value]);
    path_name(&answer_alone(to_it)).expect("the control")
}

/// The value the fixture gives the node; and a real slider's position, a
/// progress bar's as a part of the whole, and a combo box's choice. A combo
/// box with no value of its own has the name of the item selected in it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(property(&app, Child::Level, PropertyId::Value), text("7"));
    drop(app);
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let read = |own| control::own(Api::Uia, own, PropertyId::Value);
    assert_eq!(
        [read(on.slider), read(on.progress), read(on.combo_box)],
        [text("40"), text("43%"), text("Home")]
    );
    drop(app);
    let app = MockApp::start_chosen(Api::Uia);
    assert_eq!(
        chosen(&app, &[LastChild, Previous, Previous, Previous]),
        text("Date")
    );
}

/// A node with no value, and a combo box with no value and no item selected.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(property(&app, Child::Bare, PropertyId::Value), None);
    drop(app);
    let app = MockApp::start_chosen(Api::Uia);
    assert_eq!(chosen(&app, &[LastChild, Previous, Previous]), None);
}
