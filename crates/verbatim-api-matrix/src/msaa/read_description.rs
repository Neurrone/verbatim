//! `read Description` through MSAA: one read of the property per outcome of
//! its own, over mockapp's fixture. Its `gone` is `step_read`'s: the read
//! is a call to the object, which fails as every such call does once the
//! object has gone.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, text};

/// The value the fixture gives the node.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::Description),
        text("What to remember")
    );
}

/// A node with no description, which answers no string, and beside it one
/// whose description is empty, told apart across the processes.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(property(&app, Child::Bare, PropertyId::Description), None);
    assert_eq!(
        property(&app, Child::Level, PropertyId::Description),
        text("")
    );
}
