//! A focus that a rule gives to the control that has it already: whether that is said again.

use super::super::keys::press;
use super::around::{bare, children, near, path};
use super::object::{TAKEN, of_focus, tried_on};
use super::redirect::{
    ASKED, READ_TARGET, REDIRECTED, TO_ACTIVE, TO_NEXT, are_of, goes_to_element, item_is_active,
    with_rule_of,
};
use super::turn::{moves, moves_by, of_app};
use super::*;
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::walk_answers::{ReaderCrossingWalkEnd, ReaderTreeEnd};

const LETS: &str = "by test allow-repeatd: allowed to repeat";

/// What Core does as the list 22 tells of its focus after its item did, by these rules, and
/// gives it to an item named `named`, or, after a key, what it has done once that is said;
/// with nothing between them, it asks last whether that is the item with the focus.
fn list_after_its_item(rules: &[(&str, &str)], named: &str, key: bool) -> (Rig, Vec<String>) {
    let (mut rig, _) = moves(EventKind::MsaaFocus, Role::ListItem, rules);
    rig.decided();
    if key {
        press(&mut rig, 1, inputs::says("key")).all();
    }
    assert_eq!(list_tells(&mut rig, msaa::client(4)), ASKED);
    let did = goes_to_item(&mut rig, (22, 4), named);
    (rig, did)
}

/// What Core does once the list 22 tells of its focus, at `ids`, and is read.
fn list_tells(rig: &mut Rig, ids: MsaaIds) -> Vec<String> {
    assert_eq!(msaa::msaa_focus(rig, ids, "Edit"), ["ask 40 Read"]);
    let read = is_list(of_app(msaa::candidate(22, ids, true)));
    let did = msaa::answers(rig, vec![Done::Read(read)]).all();
    assert_eq!(did, TAKEN);
    list_is_read(rig, 22, ids)
}

fn is_list(read: NodeRead) -> NodeRead {
    telling(read, PropertyId::Role, PropertyValue::Role(Role::List))
}

/// What Core does as the list `number`, at `ids`, is read at its focus's turn.
fn list_is_read(rig: &mut Rig, number: u64, ids: MsaaIds) -> Vec<String> {
    let none = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let read = is_list(of_app(msaa::object(number, ids, true)));
    msaa::answers(rig, vec![inputs::committed_read(read), none]).all()
}

/// What Core does as the active child of the list `number` at `child` is the item 30, named
/// `named`, and that is read.
fn goes_to_item(rig: &mut Rig, (number, child): (u64, i32), named: &str) -> Vec<String> {
    let mut there = item_is_active();
    there[1] = path(Some(bare(near(number, child, &[]))));
    let did = rig.answer(APP, inputs::answered(there)).all();
    assert_eq!(did, READ_TARGET);
    let item = msaa::object(30, msaa::client(30), true);
    let role = PropertyValue::Role(Role::ListItem);
    let item = called(telling(of_app(item), PropertyId::Role, role), named);
    let none = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    msaa::answers(rig, vec![inputs::committed_read(item), none]).all()
}

const IS_IT: [&str; 1] = ["ask 40 Ancestors"];

/// Whether the item is the one with the focus, answered so.
fn is_the_focus(rig: &mut Rig, is_it: bool) -> Vec<String> {
    let met = if is_it {
        ReaderCrossingWalkEnd::Before(0)
    } else {
        ReaderCrossingWalkEnd::Exhausted
    };
    msaa::answers(rig, vec![inputs::walk(Vec::new(), met)]).all()
}

/// A list that tells of its focus after its item did, with nothing between, as Qt's does,
/// hands it on to the item that has it: said once. Another control, one that reads
/// otherwise, and the item after a key are said.
#[test]
fn a_list_that_gives_the_focus_to_the_item_that_has_it_says_nothing() {
    for (is_it, named, key, says) in [
        (true, "Bold", false, false),
        (false, "Bold", false, true),
        (true, "Thin", false, true),
        (true, "Bold", true, true),
    ] {
        let case = format!("{is_it} {named} {key}");
        let (mut rig, mut did) = list_after_its_item(&[TO_ACTIVE], named, key);
        if !key {
            assert_eq!(did, IS_IT, "{case}");
            // The item itself is compared, and nothing above it, with the committed focus.
            assert!(are_of(&rig, 30), "{:?}", rig.steps_asked);
            let step = &rig.steps_asked[0];
            for part in [
                "include_start: true",
                "number: 21 }",
                "most: Some(Steps(1))",
            ] {
                assert!(step.contains(part), "{part}: {step}");
            }
            did = is_the_focus(&mut rig, is_it);
        }
        assert_eq!(did.concat().contains("say "), says, "{case}: {did:?}");
        let logged: &[&str] = if says {
            &[REDIRECTED]
        } else {
            &[REDIRECTED, "repeat"]
        };
        assert_eq!(rig.decided(), logged, "{case}");
    }
}

/// A rule that lets a focus repeat, on the list that hands it on or on the item that has
/// it, has the item said again. It is asked of a focus that would go unsaid alone, and what
/// it does is logged only there.
#[test]
fn a_focus_handed_on_to_the_item_that_has_it_repeats_by_a_rule() {
    let counts = "role = \"list-item\"\nchild-count = 0";
    for (on, named, asks, logged) in [
        ("role = \"list\"", "Bold", false, &[LETS, REDIRECTED][..]),
        ("role = \"list-item\"", "Bold", false, &[LETS, REDIRECTED]),
        (counts, "Bold", true, &[LETS, REDIRECTED]),
        (counts, "Thin", false, &[REDIRECTED]),
        ("role = \"button\"", "Bold", false, &[REDIRECTED, "repeat"]),
    ] {
        let case = format!("{on} {named}");
        let rules = [TO_ACTIVE, ("allow-repeat", on)];
        let (mut rig, did) = list_after_its_item(&rules, named, false);
        assert_eq!(did, IS_IT, "{case}");
        let mut did = is_the_focus(&mut rig, true);
        if asks {
            assert_eq!(did, ["ask 40 Subtree"], "{case}");
            let none = children(Vec::new(), ReaderTreeEnd::Done);
            did = rig.answer(APP, inputs::answered([none])).all();
        }
        let is_said = did.concat().contains(&format!("say {named}"));
        assert_eq!(is_said, !logged.contains(&"repeat"), "{case}: {did:?}");
        assert_eq!(rig.decided(), logged, "{case}");
    }
}

/// The same of an element, which a rule of its own interface alone lets repeat: NVDA's
/// `gainFocus` names no interface. A silence is judged by the same `Rounds::of_focus`.
#[test]
fn an_element_that_two_objects_give_the_focus_to_repeats_by_a_rule_on_elements() {
    for (backend, is_said) in [("uia", true), ("msaa", false)] {
        let module = with_rule_of(backend, "allow-repeat", &[TO_NEXT]);
        let (mut rig, _) = moves_by(EventKind::MsaaFocus, Role::List, module);
        assert!(goes_to_element(&mut rig).concat().contains("say Red"));
        assert_eq!(list_tells(&mut rig, msaa::client(4)), ["ask 40 PathFrom"]);
        assert_eq!(goes_to_element(&mut rig), IS_IT, "{backend}");
        let did = is_the_focus(&mut rig, true).concat();
        assert_eq!(did.contains("say Red"), is_said, "{backend}: {did}");
        let last = if is_said { LETS } else { "repeat" };
        assert!(rig.decided().iter().any(|line| line == last), "{backend}");
    }
}

/// A list that a rule lets repeat as it tells again of its focus has the item said again,
/// and no rule is asked, nor that logged, a second time at its turn.
#[test]
fn a_list_let_in_again_is_not_asked_again_at_its_turn() {
    let mut rig = Rig::listening_with(&[APP]);
    let rules = of_focus(&[TO_ACTIVE, ("allow-repeat", "role = \"list\"")]);
    let rules = begin_module(&mut rig, rules);
    let ids = msaa::client(0);
    for (number, logged) in [(21, &[REDIRECTED][..]), (22, &[LETS, REDIRECTED])] {
        rig.decided();
        let did = tried_on(&mut rig, rules, (number, ids), (Role::List, true));
        assert_eq!(did, TAKEN);
        assert_eq!(list_is_read(&mut rig, number, ids), ASKED);
        let did = goes_to_item(&mut rig, (number, 0), "Bold").concat();
        assert!(did.contains("say Bold"), "{number}: {did}");
        assert_eq!(rig.decided(), logged, "{number}");
    }
}
