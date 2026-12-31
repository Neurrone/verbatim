//! `step PathFrom` through UI Automation: each relation from mockapp's
//! elements.

use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::batch::Op;
use verbatim_protocol::peer::walk::{NamedChild, Relation, StepMove};

use crate::common::{
    Api, Child, MockApp, Reached, after_gone, answer, answer_alone, hung, path, path_name, path_of,
    text, window,
};

/// The path of `moves` from a node, reading the name of the one it reaches.
fn along(moves: &'static [StepMove]) -> impl Fn(Reached) -> Op {
    move |start| path(start, moves, &[PropertyId::Name])
}

/// Each relation, paths of several, and a path that ends early, with the
/// place of the relation that gave nothing.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    use StepMove::{FirstChild, LastChild, Next, Parent, Previous};
    let app = MockApp::start_tree(Api::Uia);
    for (moves, name) in [
        (&[Parent] as &[_], Ok(text("Matrix Window"))),
        (&[FirstChild], Ok(text("Apples"))),
        (&[LastChild], Ok(text("Box"))),
        (&[FirstChild, Next], Ok(text("Box"))),
        (&[LastChild, Previous], Ok(text("Apples"))),
        // The raw view, which holds an element that the control view leaves out.
        (&[LastChild, FirstChild, Next], Ok(text("Hidden"))),
        (&[LastChild, FirstChild, Parent], Ok(text("Box"))),
        (&[FirstChild, FirstChild], Err(1)),
    ] {
        let reached = answer(&app, Child::Notes, along(moves));
        assert_eq!(path_name(&reached), name, "{moves:?}");
    }
    drop(app);
    named_children();
}

/// The child an element names as selected: the first of two, the only one, whose
/// own parent is that list, and none of a list with none selected. An element
/// names no focused child.
fn named_children() {
    use NamedChild::{Focused, Selected};
    use StepMove::{LastChild, Parent, Previous};
    let app = MockApp::start_chosen(Api::Uia);
    let (last, before, named) = (
        Relation::Move(LastChild),
        Relation::Move(Previous),
        Relation::Names(Selected),
    );
    for (relations, name) in [
        (vec![last, named], Ok(text("Five"))),
        (vec![last, before, named], Ok(text("Four"))),
        (
            vec![last, before, named, Relation::Move(Parent)],
            Ok(text("Single")),
        ),
        (vec![last, before, before, named], Err(3)),
        (vec![last, Relation::Names(Focused)], Err(1)),
    ] {
        let step = path_of(window(&app), relations.clone(), &[PropertyId::Name]);
        assert_eq!(path_name(&answer_alone(step)), name, "{relations:?}");
    }
}

/// A step from an element gone where it stands: UI Automation answers a
/// sibling its provider fails to give as none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, along(&[StepMove::Next]));
    assert_eq!(path_name(&outcome), Err(0));
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = hung(&mut app, Child::Notes, along(&[StepMove::Next]));
    assert_eq!(held, "FragmentRoot");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
