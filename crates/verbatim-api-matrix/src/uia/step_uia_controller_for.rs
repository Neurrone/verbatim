//! `step UiaControllerFor`: the elements a provider's `ControllerFor`
//! property names.

use crate::common::{Api, Child, MockApp, after_gone, answer, controller_for, hung, text, values};

/// The text field names the slider; the slider names nothing.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    for (child, names) in [
        (Child::Notes, vec![text("Level")]),
        (Child::Level, Vec::new()),
    ] {
        let outcome = answer(&app, child, |start| controller_for(&start));
        assert_eq!(values(&outcome), names, "{child:?}");
    }
}

/// An element gone where it stands names none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, |start| controller_for(&start));
    assert_eq!(values(&outcome), Vec::new());
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = hung(&mut app, Child::Notes, |start| controller_for(&start));
    assert_eq!(held, "FragmentRoot");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
