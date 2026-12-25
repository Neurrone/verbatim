//! `read States` through MSAA: one read of the property per outcome of its
//! own, over mockapp's fixture. Its `gone` is `step_read`'s: the read is a
//! call to the object, which fails as every such call does once the object
//! has gone.

use verbatim_model::State;
use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{
    Api, Child, MockApp, answer_alone, msaa_child, property, read, states, text, values,
};

/// The value the fixture gives the node; and of a real tree view's item that
/// draws its own check box, whether it is checked, which comctl32's `accState`
/// does not say; the item of a tree view without boxes says nothing of it
/// (`NVDAObjects/IAccessible/sysTreeView32.py` 66 to 82).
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
}

/// A node with no state, whose set is empty.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(property(&app, Child::Bare, PropertyId::States), states(&[]));
}
