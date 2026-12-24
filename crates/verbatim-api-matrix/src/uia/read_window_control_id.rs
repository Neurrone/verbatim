//! `read WindowControlId` through UI Automation: the control id of the element's
//! nearest window, read from Windows. It cannot miss while the window is
//! there, so it has no `missing` outcome. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, integer, property};

/// mockapp's window has none, which Windows answers as 0. The MSAA case reads
/// one that is not.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::WindowControlId),
        integer(0)
    );
}
