//! A focus whose role cannot be read. In MSAA that is NVDA's unknown role
//! (`NVDAObjects/IAccessible/__init__.py` 1053 to 1057, `IAccessibleHandler/__init__.py`
//! 299 to 304). A UI Automation element has the type that it was made with, and NVDA makes
//! no object of one whose type it never read (`NVDAObjects/UIA/__init__.py` 1222 and 1898 to
//! 1902).

use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{Attribute, Attributes, PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{AppFailure, ListenerTell, PropertyRead, fixtures};

use crate::Peer;
use crate::tests::APP;
use crate::tests::inputs::{NodeRead, answered, control_of, finds, focus_tell, identified, walk};
use crate::tests::msaa::{client, drawn, ia2, msaa_focus, object, object_committed};
use crate::tests::rig::{Did, Rig};
use crate::tests::rules::controls::{begins, content, focused, said};
use crate::tests::rules::telling;

/// The read of `id`, failed.
fn failed(id: PropertyId) -> PropertyRead {
    PropertyRead {
        id,
        value: Err(AppFailure::Unreadable),
    }
}

/// `read` with `id` answered so.
fn with(mut read: NodeRead, answer: PropertyRead) -> NodeRead {
    let told = read.values.0.iter_mut().find(|each| each.id == answer.id);
    *told.expect("a property the read asks") = answer;
    read
}

/// An MSAA focus read as `focus` makes its object, inside `ancestors`: what Core did.
#[track_caller]
fn msaa_gains(focus: impl FnOnce(NodeRead) -> NodeRead, ancestors: Vec<NodeRead>) -> Did {
    const FOCUS: MsaaIds = client(3);
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, FOCUS, "Button"), ["ask 40 Read"]);
    drawn(&mut rig, 21, FOCUS);
    let steps = [
        Done::Read(focus(object(21, FOCUS, true))),
        walk(ancestors, ReaderCrossingWalkEnd::Exhausted),
    ];
    rig.answer(APP, answered(steps.map(StepOutcome::Done)))
}

/// An unknown role is said of a focus with neither a name nor a value, before its states,
/// and of no other (`speech/speech.py` 2045 to 2070).
#[test]
fn an_msaa_focus_whose_role_fails_is_unknown() {
    let unread = |read| {
        let states = StateSet::new().with(State::Focused).with(State::Expanded);
        let read = telling(read, PropertyId::States, PropertyValue::States(states));
        with(read, failed(PropertyId::Role))
    };
    let unnamed = |read| with(unread(read), failed(PropertyId::Name));
    let did = msaa_gains(unnamed, Vec::new());
    assert_eq!(did, object_committed("Unknown Expanded"));
    let did = msaa_gains(unread, Vec::new());
    assert_eq!(did, object_committed("c21 Expanded"));
}

/// A landmark is said by the page's own roles, whatever its role
/// (`NVDAObjects/IAccessible/ia2Web.py` 226 to 234, `NVDAObjects/__init__.py` 503 to 511).
#[test]
fn an_entered_landmark_whose_role_fails_is_said() {
    let roles = Attribute::Text("navigation".to_owned());
    let attributes = Attributes([("xml-roles".to_owned(), roles)].into());
    let page = fixtures::node_read(30, 9, control_of(30, []));
    let page = telling(
        page,
        PropertyId::Ia2Attributes,
        PropertyValue::Attributes(attributes),
    );
    let page = with(page, failed(PropertyId::Name));
    let page = ia2(with(page, failed(PropertyId::Role)), None, 7);
    let did = msaa_gains(|read| read, vec![page]);
    assert_eq!(did.said(), ["say Landmark(Navigation) Landmark", "say c21"]);
}

/// A UI Automation focus that the listener told with a type, `told`, and then read
/// without `unread`: what Core said, and what it keeps of the read.
#[track_caller]
fn uia_gains(told: (Role, i32), unread: &[PropertyId]) -> (Vec<String>, String) {
    let mut rig = Rig::listening_with(&[APP]);
    let ListenerTell::UiaFocus(mut tell) = focus_tell(1, 1, None) else {
        panic!("a focus");
    };
    for (id, value) in [
        (PropertyId::Role, PropertyValue::Role(told.0)),
        (PropertyId::ControlType, PropertyValue::Integer(told.1)),
    ] {
        tell.cached = fixtures::recached(&tell.cached, id, Ok(Some(value)));
    }
    let asked = rig.heard(ListenerTell::UiaFocus(tell));
    assert_eq!(asked, ["ask Listener Read Ancestors"]);
    let read = identified(1, 1, control_of(1, []));
    let steps = [
        Done::Read(unread.iter().fold(read, |read, id| with(read, failed(*id)))),
        walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
    ];
    let steps = answered(steps.map(StepOutcome::Done));
    assert_eq!(rig.answer(Peer::Listener, steps), ["ask 40 Read"]);
    let said = finds(&mut rig, 1, 1).said();
    let focus = super::held(&mut rig).ancestry.swap_remove(0);
    (said, focus.read)
}

/// The focus that the listener told as a button, and then read without its type, is a
/// button still, to what is said and to what is kept.
#[test]
fn a_uia_focus_whose_type_fails_later_has_the_type_its_event_told() {
    let unread = [PropertyId::Role, PropertyId::ControlType];
    let (said, read) = uia_gains((Role::Button, 50_000), &unread);
    assert_eq!(said, ["say c1 Button"]);
    assert!(read.contains("role: Ok(Some(Button))"), "{read}");
    assert!(read.contains("control_type: Ok(Some(50000))"), "{read}");
}

/// A check box whose states failed with its type may be checked, so it is not said as a
/// check box, which would say that it is not. Its control type is kept as it was told.
#[test]
fn a_uia_focus_whose_states_fail_with_its_type_is_said_with_no_role() {
    let unread = [
        PropertyId::Role,
        PropertyId::ControlType,
        PropertyId::States,
        PropertyId::Value,
        PropertyId::Name,
    ];
    let (said, read) = uia_gains((Role::CheckBox, 50_002), &unread[..4]);
    assert_eq!(said, ["say c1"]);
    assert!(read.contains("role: Err(Unreadable)"), "{read}");
    assert!(read.contains("control_type: Ok(Some(50002))"), "{read}");
    let (said, _) = uia_gains((Role::CheckBox, 50_002), &unread);
    assert_eq!(said, ["say Unknown"]);
}

/// An ancestor whose type fails is not announced but by a rule, and then has no role to
/// tell: with a name that is said before its states, and with none it is unknown.
#[test]
fn an_entered_uia_control_whose_type_fails_is_said_by_a_rule_alone() {
    let announced = [(
        "uia-class-name = \"Row\"",
        "set.announced-as-container = true",
    )];
    let said_of = |rules: &[(&str, &str)], also: &[PropertyId]| {
        let mut rig = Rig::listening_with(&[APP]);
        begins(&mut rig, rules);
        let states = StateSet::new().with(State::Expanded);
        let row = content(2, "Row");
        let row = telling(row, PropertyId::States, PropertyValue::States(states));
        let unread = [PropertyId::Role, PropertyId::ControlType];
        let unread = unread.iter().chain(also);
        let row = unread.fold(row, |row, id| with(row, failed(*id)));
        said(&focused(&mut rig, vec![row])).join("; ")
    };
    assert_eq!(said_of(&[], &[]), "c1");
    assert_eq!(said_of(&announced, &[]), "c2 Expanded; c1");
    assert_eq!(
        said_of(&announced, &[PropertyId::Name]),
        "Unknown Expanded; c1"
    );
}
