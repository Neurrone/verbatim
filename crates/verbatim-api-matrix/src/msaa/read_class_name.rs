//! `read ClassName` through MSAA: the class of the node's window, as an MSAA
//! object names none of its own, read from Windows. It cannot miss while the node is there, so it has no
//! `missing` outcome.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, property_gone, text};

/// The class of mockapp's window.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::ClassName),
        text("VerbatimMockAppWindow")
    );
}

/// The read makes no call into the application: an object gone where it
/// stands is named by its window and ids, so its window's class is read as
/// before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let gone = property_gone(&mut app, Child::Notes, PropertyId::ClassName);
    assert_eq!(gone, text("VerbatimMockAppWindow"));
}
