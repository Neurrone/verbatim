//! `step Subtree` through UI Automation: the nodes below a group of mockapp's.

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

/// Every node below the group, each before those below it: NVDA's children,
/// UI Automation's control view, leave out an element that view does not
/// hold, and the raw walker's do not. A tree whose box holds itself ends
/// the walk there, and the deepest tree a walk reads whole is told from one
/// past it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let whole = [
        ("Apples", None),
        ("Box", None),
        ("Pears", Some(1)),
        ("Hidden", Some(1)),
    ];
    for (way, nodes) in [(Way::Children, &whole[..3]), (Way::Walker, &whole[..])] {
        let app = MockApp::start_tree(Api::Uia);
        let walk = below_fruit(&app, way);
        assert_eq!(walk, (rows(nodes), "Done".to_owned()), "{way:?}");
        drop(app);

        let mut app = MockApp::start_tree(Api::Uia);
        app.apply("loop box box");
        let walk = below_fruit(&app, way);
        assert_eq!(walk, (rows(nodes), "Repeated".to_owned()), "{way:?}");
        drop(app);
        deep(way);
    }
}

/// A tree as deep as a walk goes is read whole; one a level deeper ends the
/// walk with what it read kept.
fn deep(way: Way) {
    let groups = Depth::MAX.get() - 1;
    for (deeper, how) in [(false, "Done"), (true, "TooDeep")] {
        let app = MockApp::start_deep(Api::Uia, deeper);
        let (nodes, end) = below_fruit(&app, way);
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

/// A walk from an element gone where it stands: UI Automation answers a
/// child its provider fails to give as none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    for way in [Way::Children, Way::Walker] {
        let mut app = MockApp::start_tree(Api::Uia);
        let outcome = after_gone(&mut app, Child::Notes, |start| {
            below(&start, way, Budget::MAX)
        });
        assert_eq!(walked(&outcome), (Vec::new(), "Done".to_owned()), "{way:?}");
    }
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start_tree(Api::Uia);
    let (held, outcome) = hung(&mut app, Child::Notes, |start| {
        below(&start, Way::Children, Budget::MAX)
    });
    assert_eq!(held, "FragmentRoot");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
