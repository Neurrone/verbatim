//! `step Subtree` through MSAA: the nodes below a group of mockapp's.

use verbatim_protocol::peer::walk::{Budget, Depth};

use crate::common::{Api, Child, MockApp, Nodes, Way, after_gone, answer, below, hung, walked};

/// `nodes` as a walk answers them.
fn rows(nodes: &[(&str, Option<u32>)]) -> Nodes {
    let nodes = nodes.iter();
    nodes
        .map(|(name, under)| ((*name).to_owned(), *under))
        .collect()
}

/// What a walk below the group "Fruit" answers.
fn below_fruit(app: &MockApp, way: Way) -> (Nodes, String) {
    walked(&answer(app, Child::Notes, |start| {
        below(&start, way, Budget::MAX)
    }))
}

/// Every node below the group, each before those below it; a tree whose
/// box holds itself, which ends the walk at its deepest, since no identity
/// tells the box from itself; and the deepest tree a walk reads whole, and
/// one past it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_tree(Api::Msaa);
    let (nodes, end) = below_fruit(&app, Way::Children);
    let whole = [
        ("Apples", None),
        ("Box", None),
        ("Pears", Some(1)),
        ("Hidden", Some(1)),
    ];
    assert_eq!(nodes, rows(&whole));
    assert_eq!(end, "Done");
    drop(app);

    let mut app = MockApp::start_tree(Api::Msaa);
    app.apply("loop box box");
    let (nodes, end) = below_fruit(&app, Way::Children);
    assert_eq!(end, "TooDeep");
    assert_eq!(nodes[..4], rows(&whole), "what it read is kept");
    drop(app);
    deep();
}

/// A tree as deep as a walk goes is read whole; one a level deeper ends the
/// walk with what it read kept.
fn deep() {
    let groups = Depth::MAX.get() - 1;
    for (deeper, how) in [(false, "Done"), (true, "TooDeep")] {
        let app = MockApp::start_deep(Api::Msaa, deeper);
        let (nodes, end) = below_fruit(&app, Way::Children);
        assert_eq!(end, how);
        let names: Vec<&str> = nodes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names[..2], ["Apples", "Nest 1"], "what it read is kept");
        assert_eq!(names.len(), groups + 2, "{names:?}");
        assert_eq!(
            names.last(),
            Some(if deeper { &"Nest 100" } else { &"Pears" })
        );
    }
}

/// A walk from an object gone where it stands finds no child.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start_tree(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |start| {
        below(&start, Way::Children, Budget::MAX)
    });
    assert_eq!(walked(&outcome), (Vec::new(), "Done".to_owned()));
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start_tree(Api::Msaa);
    let (held, outcome) = hung(&mut app, Child::Notes, |start| {
        below(&start, Way::Children, Budget::MAX)
    });
    assert_eq!(held, "GetObject");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
