//! `step PathFrom` through MSAA: each relation from mockapp's objects, and from
//! a real list view's simple children, whose sibling is one `accNavigate` from
//! the child id and whose list's first child is `AccessibleChildren`'s first.

use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::batch::Op;
use verbatim_protocol::peer::walk::{NamedChild, Relation, StepMove};

use crate::common::{
    Api, Child, MockApp, Reached, after_gone, answer, answer_alone, hung, msaa_child, path,
    path_name, path_of, text,
};

/// The path of `moves` from a node, reading the name of the one it reaches.
fn along(moves: &'static [StepMove]) -> impl Fn(Reached) -> Op {
    move |start| path(start, moves, &[PropertyId::Name])
}

/// Each relation from the tree's objects and from a list view's items,
/// which have no children; paths of several; and a path that ends early,
/// with the place of the relation that gave nothing. Then [`named_children`].
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    use StepMove::{FirstChild, LastChild, Next, Parent, Previous};
    let app = MockApp::start_tree(Api::Msaa);
    for (moves, name) in [
        (&[Parent] as &[_], Ok(text("Matrix Window"))),
        (&[FirstChild], Ok(text("Apples"))),
        (&[LastChild], Ok(text("Box"))),
        (&[FirstChild, Next], Ok(text("Box"))),
        (&[LastChild, Previous], Ok(text("Apples"))),
        (&[LastChild, FirstChild, Parent], Ok(text("Box"))),
        (&[FirstChild, FirstChild], Err(1)),
    ] {
        let reached = answer(&app, Child::Notes, along(moves));
        assert_eq!(path_name(&reached), name, "{moves:?}");
    }
    drop(app);
    let app = MockApp::start_native();
    let list = app.native("SysListView32");
    for (child, moves, name) in [
        (0, &[FirstChild] as &[_], Ok(text("readme.txt"))),
        (2, &[Next], Ok(text("todo.txt"))),
        (2, &[Previous], Ok(text("readme.txt"))),
        (2, &[FirstChild], Err(0)),
    ] {
        let reached = answer_alone(along(moves)(msaa_child(list, child)));
        assert_eq!(path_name(&reached), name, "{child} {moves:?}");
    }
    drop(app);
    navigation_by_number_and_by_failure();
    named_children();
}

/// An `accNavigate` that answers a number names, for an object's sibling, a
/// child of the object's parent, and for its first child, a child of its own
/// (NVDA's `IAccessibleHandler/__init__.py` 500 to 506). One that fails, or
/// answers 0, leaves a first or last child to `AccessibleChildren`
/// (`NVDAObjects/IAccessible/__init__.py` 1311 to 1347), and gives no sibling.
fn navigation_by_number_and_by_failure() {
    use StepMove::{FirstChild, LastChild, Next, Previous};
    let mut app = MockApp::start_tree(Api::Msaa);
    for (navigates, step, name) in [
        ("1", Next, Ok(text("Fruit"))),
        ("1", Previous, Ok(text("Fruit"))),
        ("2", FirstChild, Ok(text("Box"))),
        ("0", Next, Err(0)),
        ("0", FirstChild, Ok(text("Apples"))),
        ("fail", FirstChild, Ok(text("Apples"))),
        ("fail", LastChild, Ok(text("Box"))),
        ("fail", Next, Err(0)),
    ] {
        app.apply(&format!("answer-acc-navigate {navigates}"));
        let moves: &'static [StepMove] = match step {
            FirstChild => &[FirstChild],
            LastChild => &[LastChild],
            Next => &[Next],
            Previous => &[Previous],
            StepMove::Parent => &[StepMove::Parent],
        };
        let reached = answer(&app, Child::Notes, along(moves));
        assert_eq!(path_name(&reached), name, "{navigates} {step:?}");
    }
}

/// The child an object names as focused or selected: mockapp's list names an
/// object of its own; Windows' list view its first of two selected, which it
/// gives as an enumerator, and its tree view one child's id. A list view names
/// a focused item only while it has the keyboard focus, which it has not here.
/// A control that names none, and an item, have none.
fn named_children() {
    use NamedChild::{Focused, Selected};
    let mut app = MockApp::start_chosen(Api::Msaa);
    app.apply("focus one");
    let choices = msaa_child(app.window(), 1);
    let list = app.native("SysListView32");
    let tree = msaa_child(app.native("SysTreeView32"), 0);
    for (start, which, name) in [
        (choices.clone(), Focused, Ok(text("One"))),
        (choices, Selected, Ok(text("Two"))),
        (msaa_child(list, 0), Focused, Err(0)),
        (msaa_child(list, 0), Selected, Ok(text("notes.md"))),
        (msaa_child(list, 3), Selected, Err(0)),
        (tree.clone(), Selected, Ok(text("Software"))),
    ] {
        let relations = vec![Relation::Names(which)];
        let reached = answer_alone(path_of(start.clone(), relations, &[PropertyId::Name]));
        assert_eq!(path_name(&reached), name, "{start:?} {which:?}");
    }
    drop(app);
    let app = MockApp::start_native();
    let list = msaa_child(app.native("SysListView32"), 0);
    for which in [Focused, Selected] {
        let relations = vec![Relation::Names(which)];
        let reached = answer_alone(path_of(list.clone(), relations, &[PropertyId::Name]));
        assert_eq!(path_name(&reached), Err(0), "{which:?}");
    }
}

/// A step from an object gone where it stands: its relation gives no node,
/// as NVDA's getter gives none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, along(&[StepMove::Next]));
    assert_eq!(path_name(&outcome), Err(0));
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Msaa);
    let (held, outcome) = hung(&mut app, Child::Notes, along(&[StepMove::Next]));
    assert_eq!(held, "GetObject");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
