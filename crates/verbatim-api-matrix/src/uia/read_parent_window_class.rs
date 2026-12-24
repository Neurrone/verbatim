//! `read ParentWindowClass` through UI Automation: the class of the parent of the
//! element's nearest window, read from Windows. Only the desktop window has no
//! parent, so it has no `missing` outcome. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, text};

/// The desktop window's class, whose child mockapp's window is.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::ParentWindowClass),
        text("#32769")
    );
}
