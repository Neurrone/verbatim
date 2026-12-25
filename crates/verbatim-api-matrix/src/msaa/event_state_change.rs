//! `event StateChange`: `EVENT_OBJECT_STATECHANGE`, heard by the listener's
//! hooks, as Windows' own controls raise it when a user changes one.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{State, StateSet, WindowHandle};
use verbatim_protocol::peer::EventKind::StateChange;
use windows::Win32::UI::Controls::{BST_CHECKED, TVE_COLLAPSE, TVE_EXPAND, TVM_EXPAND};
use windows::Win32::UI::WindowsAndMessaging::BM_SETCHECK;

use crate::common::control::{Controls, SPACE, key, select, send, tree_item};
use crate::common::{Listener, MockApp, count, msaa_child, property_after};

/// The states now read of the child `child` of `control`.
fn states(control: WindowHandle, child: i32) -> StateSet {
    match property_after(Vec::new(), msaa_child(control, child), PropertyId::States) {
        Some(PropertyValue::States(states)) => states,
        other => panic!("no states: {other:?}"),
    }
}

/// Whether the child `child` of `control` is now read checked.
fn checked(control: WindowHandle, child: i32) -> bool {
    states(control, child).contains(State::Checked)
}

/// Each control names itself, or in a tree view its item, and a read then
/// answers the new state. A key on a button raises three, as the button is
/// pressed, changes and is let go; and a radio button chosen raises its own
/// before that of the one it cleared. A tree view's group opened is read
/// expanded, with the count of its children.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let listener = Listener::hooks();

    let pressed = [(StateChange, on.check_box, 0); 3];
    key(on.check_box, SPACE, Some(' '));
    assert_eq!(on.changes(&listener, 3), pressed);
    assert!(checked(on.check_box, 0));
    key(on.check_box, SPACE, Some(' '));
    assert_eq!(on.changes(&listener, 3), pressed);
    assert!(!checked(on.check_box, 0));

    assert_eq!([checked(on.same, 0), checked(on.own, 0)], [true, false]);
    key(on.own, SPACE, Some(' '));
    let own = (StateChange, on.own, 0);
    let cleared = (StateChange, on.same, 0);
    assert_eq!(on.changes(&listener, 4), [own, own, own, cleared]);
    assert_eq!([checked(on.same, 0), checked(on.own, 0)], [false, true]);

    let group = tree_item(on.tree, 1);
    send(on.tree, TVM_EXPAND, TVE_EXPAND.0 as usize, group);
    assert_eq!(on.changes(&listener, 1), [(StateChange, on.tree, 1)]);
    let open = states(on.tree, 1);
    assert!(open.contains(State::Expanded) && !open.contains(State::Collapsed));
    let held = msaa_child(on.tree, 1);
    assert_eq!(
        property_after(Vec::new(), held, PropertyId::ChildCount),
        count(2)
    );
    send(on.tree, TVM_EXPAND, TVE_COLLAPSE.0 as usize, group);
    assert_eq!(on.changes(&listener, 1), [(StateChange, on.tree, 1)]);
    let closed = states(on.tree, 1);
    assert!(closed.contains(State::Collapsed) && !closed.contains(State::Expanded));

    select(on.checks, 2);
    for now in [true, false] {
        key(on.checks, SPACE, Some(' '));
        assert_eq!(on.changes(&listener, 1), [(StateChange, on.checks, 2)]);
        assert_eq!([checked(on.checks, 1), checked(on.checks, 2)], [false, now]);
    }
}

/// Changes of four controls are heard in the order they were made.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let listener = Listener::hooks();
    let group = tree_item(on.tree, 1);
    let check = BST_CHECKED.0 as usize;
    send(on.tree, TVM_EXPAND, TVE_EXPAND.0 as usize, group);
    send(on.check_box, BM_SETCHECK, check, 0);
    send(on.tree, TVM_EXPAND, TVE_COLLAPSE.0 as usize, group);
    send(on.own, BM_SETCHECK, check, 0);
    let heard = on.changes(&listener, 4);
    let from = [(on.tree, 1), (on.check_box, 0), (on.tree, 1), (on.own, 0)];
    assert_eq!(
        heard,
        from.map(|(control, child)| (StateChange, control, child))
    );
}
