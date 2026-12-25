//! `read SelectedInContainer` through UI Automation: one read of the property per
//! outcome of its own, over mockapp's fixture of lists with children selected. Its
//! `gone` is `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names. Its cost is `contract::facts::alone`'s.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::walk::StepMove::{self, FirstChild, LastChild, Previous};

use crate::common::{Api, MockApp, answer_alone, path, path_name, window};

/// The property of what `steps` lead to from the window.
fn selected(app: &MockApp, steps: &[StepMove]) -> Option<PropertyValue> {
    let set = [PropertyId::SelectedInContainer];
    path_name(&answer_alone(path(window(app), steps, &set))).expect("the item")
}

/// How many are selected in the list a selected item is in.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_chosen(Api::Uia);
    let count = |count| Some(PropertyValue::Count(count));
    assert_eq!(selected(&app, &[LastChild, FirstChild]), count(2));
    assert_eq!(selected(&app, &[LastChild, Previous, LastChild]), count(1));
}

/// A list, which no container selects.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_chosen(Api::Uia);
    assert_eq!(selected(&app, &[LastChild]), None);
}
