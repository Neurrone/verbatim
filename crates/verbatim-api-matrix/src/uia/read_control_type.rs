//! `read ControlType` through UI Automation: UI Automation's own number. An element that
//! gives none has UI Automation's default, a custom control's, so it has no
//! `missing` outcome. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, integer, property};

/// `UIA_ListControlTypeId`, and `UIA_TreeItemControlTypeId`.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::ControlType),
        integer(50008)
    );
    assert_eq!(
        property(&app, Child::Level, PropertyId::ControlType),
        integer(50024)
    );
}
