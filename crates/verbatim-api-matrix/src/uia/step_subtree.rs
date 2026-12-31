//! `step Subtree` through UI Automation: the nodes below a group of mockapp's.

use verbatim_protocol::peer::walk::Budget;

use crate::common::{
    Api, Child, MockApp, below, below_a_gone_node, below_fruit, deepest, hung, rows,
};

/// Every node below the group, each before those below it: NVDA's children,
/// UI Automation's control view, leave out an element that view does not
/// hold. A tree whose box holds itself ends the walk there, and the deepest
/// tree a walk reads whole is told from one past it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let nodes = rows(&[("Apples", None), ("Box", None), ("Pears", Some(1))]);
    let mut app = MockApp::start_tree(Api::Uia);
    assert_eq!(below_fruit(&app), (nodes.clone(), "Done".to_owned()));
    app.apply("loop box box");
    assert_eq!(below_fruit(&app), (nodes, "Repeated".to_owned()));
    drop(app);
    deepest(Api::Uia);
}

/// A walk from an element gone where it stands: UI Automation answers a
/// child its provider fails to give as none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    below_a_gone_node(Api::Uia);
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start_tree(Api::Uia);
    let (held, outcome) = hung(&mut app, Child::Notes, |start| below(&start, Budget::MAX));
    assert_eq!(held, "FragmentRoot");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
