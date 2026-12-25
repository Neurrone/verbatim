//! `read States` through MSAA: one read of the property per outcome of its
//! own, over mockapp's fixture. Its `gone` is `step_read`'s: the read is a
//! call to the object, which fails as every such call does once the object
//! has gone.

use verbatim_model::State;
use verbatim_model::property::{PropertyId, PropertyValue};
use windows::Win32::UI::Controls::{TVE_EXPAND, TVM_EXPAND};
use windows::Win32::UI::WindowsAndMessaging::LB_SETSEL;

use crate::common::control::{self, Controls, send, tree_item};
use crate::common::{
    Api, Child, MockApp, answer_alone, msaa_child, property, read, states, text, values,
};

/// The value the fixture gives the node; and of a real tree view's item that
/// draws its own check box, whether it is checked, which comctl32's `accState`
/// does not say; the item of a tree view without boxes says nothing of it
/// (`NVDAObjects/IAccessible/sysTreeView32.py` 66 to 82). Then real controls.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::States),
        states(&[State::Focused, State::Focusable])
    );
    drop(app);
    let app = MockApp::start_native();
    let set = [PropertyId::Name, PropertyId::States];
    let check = |tree, child| {
        let read = values(&answer_alone(read(msaa_child(tree, child), &set)));
        let Some(PropertyValue::States(states)) = &read[1] else {
            panic!("no states: {read:?}");
        };
        let said = [State::Checkable, State::Checked, State::Mixed];
        (read[0].clone(), said.map(|state| states.contains(state)))
    };
    let [plain, boxes] = app.natives("SysTreeView32")[..] else {
        panic!("the fixture has two tree views");
    };
    assert_eq!(
        [
            check(boxes, 1),
            check(boxes, 2),
            check(boxes, 3),
            check(plain, 1)
        ],
        [
            (text("Mail"), [true, false, false]),
            (text("Print"), [true, true, false]),
            (text("Search"), [true, false, true]),
            (text("Hardware"), [false; 3]),
        ]
    );
    drop(app);
    real_controls();
}

/// Real controls' states, as each is made; and an item of each kind of list
/// once it is selected, and a tree view's group closed and opened.
fn real_controls() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let own = |control| control::own(Api::Msaa, control, PropertyId::States);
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
            states(&[State::Focusable, State::Checked]),
            states(&[State::Focusable, State::Collapsed]),
            states(&[State::Focusable, State::ReadOnly]),
        ]
    );
    let item = |control| control::of_item(Api::Msaa, control, 1, PropertyId::States);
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

/// A node with no state, whose set is empty.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(property(&app, Child::Bare, PropertyId::States), states(&[]));
}
