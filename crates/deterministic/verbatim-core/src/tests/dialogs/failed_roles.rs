//! The controls of a dialog's text whose role fails. In MSAA that role is unknown, which
//! NVDA goes into for the texts in it (`NVDAObjects/behaviors.py` 111 to 125).

use verbatim_model::objects::HeldIds;
use verbatim_protocol::peer::PropertyRead;
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::walk_answers::{
    ReaderCrossingWalkEnd, ReaderTreeEnd, SubtreeAnswer, TreeNode,
};

use super::super::msaa;
use super::{
    APP, AppFailure, PropertyId, PropertyValue, ReaderTreeAnswer, Rig, Role, State, child,
    control_of, done, enters_a_dialog, fixtures, from_window, has, inputs, names, only_named, part,
};

/// The control `number`, whose role fails, with `states`, under the one at `parent`.
fn unread(number: u64, states: &[State], parent: Option<u32>) -> TreeNode {
    let mut node = child(number, Role::Pane, states, parent);
    let role = (node.node.values.0.iter_mut()).find(|read| read.id == PropertyId::Role);
    role.expect("it is asked").value = Err(AppFailure::Unreadable);
    node
}

/// `node` as an MSAA object that its reader holds by `held_child`, at the place `child` of
/// its window.
fn held_by(mut node: TreeNode, child: i32, held_child: i32) -> TreeNode {
    let held = HeldIds {
        event: Some(msaa::client(child).event_ids()),
        held_child,
    };
    node.node = inputs::addressed(node.node, msaa::client(child));
    let address = (node.node.values.0.iter_mut()).find(|read| read.id == PropertyId::MsaaAddress);
    *address.expect("an address") = PropertyRead {
        id: PropertyId::MsaaAddress,
        value: Ok(Some(PropertyValue::MsaaAddress(held))),
    };
    node
}

fn whole(nodes: Vec<TreeNode>) -> ReaderTreeAnswer {
    part(nodes, ReaderTreeEnd::Done)
}

/// The focus 105 inside the MSAA dialog 106, whose walk answers `nodes`: what Core did.
fn walked(nodes: Vec<TreeNode>) -> (Rig, Vec<String>) {
    let mut rig = Rig::listening_with(&[APP]);
    let ids = msaa::client(5);
    assert_eq!(msaa::msaa_focus(&mut rig, ids, "Edit"), ["ask 40 Read"]);
    msaa::drawn(&mut rig, 105, ids);
    let role = has(PropertyId::Role, PropertyValue::Role(Role::Dialog));
    let dialog = fixtures::node_read(106, 9, control_of(106, [role]));
    let steps = [
        inputs::committed_read(msaa::object(105, ids, true)),
        inputs::walk(
            vec![inputs::addressed(dialog, msaa::client(0))],
            ReaderCrossingWalkEnd::Exhausted,
        ),
    ];
    rig.answer(APP, done(steps)).said();
    let tree = Done::Subtree(SubtreeAnswer::Tree(whole(nodes)));
    let did = rig.answer(APP, done([tree])).all();
    (rig, did)
}

/// A whole object is gone into, and its text is the dialog's. An object that its parent
/// answers for, held by a child id, has no children (`NVDAObjects/IAccessible/__init__.py`
/// 1372 to 1374), so nothing is asked of it.
#[test]
fn only_a_whole_object_whose_role_fails_is_gone_into() {
    let (mut rig, did) = walked(vec![
        held_by(unread(110, &[], None), 1, 1),
        held_by(unread(111, &[], None), 2, 0),
        held_by(unread(112, &[], None), 3, 3),
    ]);
    assert_eq!(did, ["ask 40 Subtree"]);
    let sent = rig.descended.clone().expect("a walk");
    assert!(sent.contains("111"), "{sent}");
    let text = held_by(child(120, Role::StaticText, &[], None), 4, 0);
    let inside = Done::Subtree(SubtreeAnswer::Tree(whole(vec![text])));
    assert_eq!(rig.answer(APP, done([inside])), ["ask 40 Read"]);
    let named = rig.answer(APP, names(&["Inside"]));
    assert_eq!(named, ["ask 40 Read ReadRange"]);
    let said = ["say c106 Dialog Inside", "say c105"];
    assert_eq!(rig.answer(APP, only_named(1)), said);
}

/// The focus right in a page of a dialog ends the text, but not where its role is one that
/// NVDA goes into (`NVDAObjects/behaviors.py` 111 to 129).
#[test]
fn a_focus_whose_role_fails_does_not_end_the_text_of_a_dialog() {
    let (_, did) = walked(vec![
        held_by(child(110, Role::StaticText, &[], None), 1, 0),
        held_by(child(111, Role::PropertyPage, &[], None), 2, 0),
        held_by(unread(112, &[State::Focused], Some(1)), 3, 3),
    ]);
    assert_eq!(did, ["ask 40 Read"]);
}

/// A UI Automation control whose type fails is left out
/// (`docs/parity/focus-announcement.md`, "Dialog text, which NVDA reads on entering a
/// dialog").
#[test]
fn a_uia_control_whose_role_fails_is_not_gone_into() {
    let mut rig = enters_a_dialog();
    let nodes = vec![unread(6, &[], None), child(7, Role::StaticText, &[], None)];
    let did = rig.answer(APP, from_window(4, whole(nodes)));
    assert_eq!(did, ["ask 40 Read"]);
}
