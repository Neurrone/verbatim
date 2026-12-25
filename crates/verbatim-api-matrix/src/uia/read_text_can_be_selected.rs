//! `read TextCanBeSelected` through UI Automation: one read of the property per
//! outcome of its own, over mockapp's fixture of texts, and the calls each costs.
//! Its `gone` is `step_read`'s: UI Automation fills the element's cache in one
//! call whatever property it names.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk::StepMove::{FirstChild, Next};
use verbatim_protocol::peer::walk_answers::ReaderPathAnswer;

use crate::common::{MockApp, answer_alone, path, window};

/// The property of the fixture's child that is `nth` after the window's title bar.
fn of(app: &MockApp, nth: usize) -> Result<Option<PropertyValue>, AppFailure> {
    let set = [PropertyId::TextCanBeSelected];
    let mut steps = vec![FirstChild];
    steps.resize(nth + 2, Next);
    let mut answered = answer_alone(path(window(app), &steps, &set));
    let StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(node))) = &mut answered else {
        panic!("no text: {answered:?}");
    };
    node.values.0.remove(0).value
}

/// A text that can be selected, one that cannot, and one whose application fails
/// the call, which is a failure and never none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_text_selection();
    assert_eq!(of(&app, 0), Ok(Some(PropertyValue::Flag(true))));
    assert_eq!(of(&app, 1), Ok(Some(PropertyValue::Flag(false))));
    let failed = of(&app, 2);
    assert!(failed.is_err(), "{failed:?}");
}

/// An edit field, whose pattern would fail were it asked, and a text with no
/// pattern.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_text_selection();
    assert_eq!(of(&app, 3), Ok(None));
    assert_eq!(of(&app, 4), Ok(None));
}
