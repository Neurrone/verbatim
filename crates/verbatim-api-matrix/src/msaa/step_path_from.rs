//! `step PathFrom` through MSAA: each relation from mockapp's objects, and from
//! a real list view's simple children, whose sibling is one `accNavigate` from
//! the child id and whose list's first child is `AccessibleChildren`'s first;
//! one step from each of its items; and the relations NVDA takes by window.

use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Op, ReadSet, Redirect, StepOutcome, Subject,
};
use verbatim_protocol::peer::walk::{
    NamedChild, NodeReads, PathFrom, RawPath, Relation, Starts, StepMove,
};
use verbatim_protocol::peer::walk_answers::{ReaderPathAnswer, ReaderPathEnd};
use verbatim_protocol::peer::{
    CoreRef, MsaaNodeRef, NamesIds as _, NoAnswer, NodeRef, ReaderNodeRef, UiaNode,
};
use verbatim_win32::window::desktop_window;

use crate::common::{
    Api, Child, Job, MockApp, Reached, Reader, after_gone, answer, answer_alone, hide, hung,
    msaa_child, path, path_name, path_of, path_window, place_under, role, text,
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
    windows_beside();
    a_skipped_window_object();
    several_starts();
}

/// One step from each of a list view's three items, held by the worker: the item
/// before each, the first of which has none, and a start released since is gone
/// while the others are answered.
fn several_starts() {
    let app = MockApp::start_native();
    let list = app.native("SysListView32");
    let mut reader = Reader::new();
    let read = (1..=3).map(|child| path(msaa_child(list, child), &[], &[PropertyId::Name]));
    let mut items = reader.keep(read.collect());
    let names: Vec<_> = items.iter().map(path_name).collect();
    let nodes: Vec<_> = items.iter().map(held).collect();
    let before = |reader: &mut Reader| {
        let step = PathFrom::Each {
            starts: Starts::new(nodes.clone()).expect("some starts"),
            path: RawPath::of([Relation::Move(StepMove::Previous)]),
            reads: NodeReads::always(ReadSet::of(&[PropertyId::Name])),
        };
        reader.keep(vec![BatchStep { step, when: None }.into()])
    };
    let mut answered = before(&mut reader);
    let none = Ok(Err(0));
    let [first, second] = [names[0].clone(), names[1].clone()].map(Ok);
    assert_eq!(ends(&answered[0]), [none.clone(), first, second.clone()]);
    let mut released = Vec::new();
    items[1].names_ids(&mut |named| released.push(named.id()));
    reader.run(Job::Release(released, Vec::new()));
    items.remove(1);
    let mut again = before(&mut reader);
    assert_eq!(ends(&again[0]), [none, Err(NoAnswer::Gone), second]);
    reader.release_all(&mut [&mut items, &mut answered, &mut again]);
}

/// The node a path from one start reached, as the worker holds it.
fn held(outcome: &StepOutcome) -> ReaderNodeRef {
    let StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(node))) = outcome else {
        panic!("no node: {outcome:?}");
    };
    node.node.clone()
}

/// What the path from each of several starts answered: the name read of the node
/// it reached, or the place of the relation that gave none, or why the start has
/// no answer.
fn ends(outcome: &StepOutcome) -> Vec<Result<Result<Option<PropertyValue>, u8>, NoAnswer>> {
    let StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Each(ends))) = outcome else {
        panic!("not an answer for each start: {outcome:?}");
    };
    let end = |end: &ReaderPathEnd<NodeRef>| match end {
        ReaderPathEnd::Node(node) => match node.values.0.as_slice() {
            [name] => Ok(name.value.clone().expect("its name is read")),
            reads => panic!("not a name alone: {reads:?}"),
        },
        ReaderPathEnd::Missed { at } | ReaderPathEnd::Msaa { at, .. } => Err(*at),
    };
    let ends = ends.iter();
    ends.map(|each| each.as_ref().map(end).map_err(|why| *why))
        .collect()
}

/// `window`'s own window object.
fn window_object(window: WindowHandle) -> Subject<NodeRef> {
    let ids = MsaaIds {
        window,
        object: 0,
        child: 0,
    };
    Subject::<MsaaNodeRef>::event(ids, Redirect::No).into()
}

/// The window, whether it is plain, and the name and role, that `moves` from
/// `start` reach.
fn window_along(
    start: impl Into<Subject<NodeRef>>,
    moves: &[StepMove],
) -> Result<(WindowHandle, bool, Vec<Option<PropertyValue>>), u8> {
    let set = [PropertyId::Name, PropertyId::Role];
    path_window(&answer_alone(path(start, moves, &set)))
}

/// A window's own object steps to the windows beside it, each its window
/// object, over a hidden one, and has none past the last
/// (`NVDAObjects/window/__init__.py` 255 to 267); above a top-level window's
/// is the desktop, a plain window with no parent (287 to 293). A child element
/// that is an MSAA window's root is that window's window object, not its
/// client (`NVDAObjects/UIA/__init__.py` 2130 to 2134).
fn windows_beside() {
    use StepMove::{FirstChild, Next, Parent, Previous};
    let app = MockApp::start_group_box();
    let [colour, red, close] = app.natives("Button")[..] else {
        panic!("mockapp made other buttons");
    };
    let window = |handle, name| Ok((handle, false, vec![text(name), role(Role::Window)]));
    let red_window = || window_object(red);
    assert_eq!(window_along(red_window(), &[Next]), window(close, "Close"));
    assert_eq!(
        window_along(red_window(), &[Previous]),
        window(colour, "Colour")
    );
    assert_eq!(window_along(red_window(), &[Next, Next]), Err(1));
    assert_eq!(window_along(red_window(), &[Previous, Previous]), Err(1));
    let host = Subject::<CoreRef<UiaNode>>::window(app.window());
    assert_eq!(window_along(host, &[FirstChild]), window(colour, "Colour"));
    hide(isize::from(red));
    assert_eq!(
        window_along(window_object(colour), &[Next]),
        window(close, "Close"),
        "over the hidden button"
    );
    let above = window_along(window_object(app.window()), &[Parent]);
    let Ok((desktop, true, values)) = above else {
        panic!("not a plain window: {above:?}");
    };
    assert_eq!(Some(isize::from(desktop)), desktop_window());
    assert_eq!(values[1], role(Role::Window));
    let past = window_along(window_object(app.window()), &[Parent, Parent]);
    assert_eq!(past, Err(1));
}

/// A root whose `accParent` answers its parent window's client object, over its
/// own window's object, has that object as its parent, whose own is the client
/// (`NVDAObjects/IAccessible/__init__.py` 1245 to 1255); one whose `accParent`
/// answers the client of a window that is not its window's parent has it.
fn a_skipped_window_object() {
    use StepMove::Parent;
    let mut app = MockApp::start_client();
    let above = app.thread_window();
    app.apply(&format!("answer-acc-parent {above}"));
    let root = || msaa_child(app.window(), 0);
    let above_window = WindowHandle::new(above).expect("a window");
    let reached = |moves| {
        window_along(root(), moves)
            .map(|(window, plain, values)| (window, plain, values[1].clone()))
    };
    let (handle, plain, not_put_back) = reached(&[Parent]).expect("a parent");
    assert_eq!((handle, plain), (above_window, false));
    assert_ne!(not_put_back, role(Role::Window));
    place_under(isize::from(app.window()), above);
    assert_eq!(
        reached(&[Parent]),
        Ok((app.window(), false, role(Role::Window)))
    );
    let (handle, plain, client) = reached(&[Parent, Parent]).expect("its parent");
    assert_eq!((handle, plain, client), (above_window, false, not_put_back));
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
