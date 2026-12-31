//! `step Subtree` through MSAA: the nodes below a group of mockapp's.

use verbatim_protocol::peer::walk::Budget;

use crate::common::{
    Api, Child, MockApp, below, below_a_gone_node, below_fruit, deepest, hung, rows,
};

/// Every node below the group, each before those below it; a tree whose
/// box holds itself, which ends the walk at its deepest, since no identity
/// tells the box from itself; and the deepest tree a walk reads whole, and
/// one past it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start_tree(Api::Msaa);
    let (nodes, end) = below_fruit(&app);
    let whole = [
        ("Apples", None),
        ("Box", None),
        ("Pears", Some(1)),
        ("Hidden", Some(1)),
    ];
    assert_eq!(nodes, rows(&whole));
    assert_eq!(end, "Done");
    app.apply("loop box box");
    let (nodes, end) = below_fruit(&app);
    assert_eq!(end, "TooDeep");
    assert_eq!(nodes[..4], rows(&whole), "what it read is kept");
    drop(app);
    deepest(Api::Msaa);
}

/// A walk from an object gone where it stands finds no child.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    below_a_gone_node(Api::Msaa);
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start_tree(Api::Msaa);
    let (held, outcome) = hung(&mut app, Child::Notes, |start| below(&start, Budget::MAX));
    assert_eq!(held, "GetObject");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
