//! `read States` through UI Automation: one read of the property per
//! outcome of its own, over mockapp's fixture. Its `gone` is `step_read`'s:
//! UI Automation fills the element's cache in one call whatever property it
//! names.

use verbatim_model::State;
use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, states};

/// The value the fixture gives the node, and beside it one whose states are
/// answered by the patterns of a selection, of an item of one and of a drag,
/// and by its annotations.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::States),
        states(&[State::Focused, State::Focusable])
    );
    assert_eq!(
        property(&app, Child::Level, PropertyId::States),
        states(&[
            State::Focusable,
            State::Selectable,
            State::MultiSelectable,
            State::HasComment,
            State::Dragging,
        ])
    );
}

/// A text with no value, which its document says is read-only.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn read_only_document() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Level, PropertyId::States),
        states(&[State::ReadOnly])
    );
}

/// A node with no state, whose set is empty.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(property(&app, Child::Bare, PropertyId::States), states(&[]));
}
