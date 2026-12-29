//! `read States` through UI Automation: one read of the property per
//! outcome of its own, over mockapp's fixture. Its `gone` is `step_read`'s:
//! UI Automation fills the element's cache in one call whatever property it
//! names.

use verbatim_model::property::PropertyId;
use verbatim_model::{Role, State};
use windows::Win32::UI::Controls::{TVE_EXPAND, TVM_EXPAND};
use windows::Win32::UI::WindowsAndMessaging::LB_SETSEL;

use crate::common::control::{self, Controls, send, tree_item};
use crate::common::{Api, Child, MockApp, property, role, states};

/// The value the fixture gives the node, and beside it one whose states are
/// answered by the patterns of a selection, of an item of one and of a drag,
/// and by its annotations. In the fixture of details, a text with no value,
/// which its document says is read-only. Then a form's fields, and real controls.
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
    drop(app);
    let details = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&details, Child::Level, PropertyId::States),
        states(&[State::ReadOnly])
    );
    drop(details);
    a_forms_fields();
    real_controls();
}

/// Real controls' states, as each is made; and an item of each kind of list
/// once it is selected, and a tree view's group closed and opened.
fn real_controls() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let own = |control| control::own(Api::Uia, control, PropertyId::States);
    assert_eq!(
        [
            own(on.check_box),
            own(on.history),
            own(on.updates),
            own(on.same),
            own(on.combo_box),
            own(on.progress),
        ],
        [
            states(&[State::Focusable]),
            states(&[State::Focusable, State::Mixed]),
            states(&[State::Focusable, State::Checked, State::Disabled]),
            states(&[State::Focusable, State::Checkable, State::Checked]),
            states(&[State::Focusable, State::Collapsed]),
            states(&[State::Focusable]),
        ]
    );
    let item = |control| control::of_item(Api::Uia, control, 1, PropertyId::States);
    let plain = [State::Focusable, State::Selectable];
    let with = |state| states(&[plain[0], plain[1], state]);
    assert_eq!(item(on.days), states(&plain));
    send(on.days, LB_SETSEL, 1, 0);
    assert_eq!(item(on.days), with(State::Selected));
    assert_eq!(item(on.tree), with(State::Collapsed));
    let group = tree_item(on.tree, 1);
    send(on.tree, TVM_EXPAND, TVE_EXPAND.0 as usize, group);
    assert_eq!(item(on.tree), with(State::Expanded));
}

/// What a form says of its fields, each answered by Windows' own name for the property
/// and no two alike in both, so that a read that asks one by another's number is wrong
/// in one. That a field says it is a dialog is its role, which its states are read with.
fn a_forms_fields() {
    let app = MockApp::start_form();
    let read = |child| {
        [PropertyId::Role, PropertyId::States].map(|property_id| property(&app, child, property_id))
    };
    assert_eq!(
        read(Child::Notes),
        [
            role(Role::EditableText),
            states(&[State::Required, State::InvalidEntry]),
        ]
    );
    assert_eq!(
        read(Child::Level),
        [role(Role::Dialog), states(&[State::InvalidEntry])]
    );
}

/// A node with no state, whose set is empty.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(property(&app, Child::Bare, PropertyId::States), states(&[]));
}
