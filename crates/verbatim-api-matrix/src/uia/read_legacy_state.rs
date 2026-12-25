//! `read LegacyState` through UI Automation: the state an element's legacy MSAA
//! pattern gives, over mockapp's fixture of details. UI Automation makes one
//! itself for an element with no such pattern, so it has no `missing` outcome. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, integer, property};

/// The pattern's bits, checked and focusable; and for an element with no such
/// pattern those UI Automation makes, off screen and invisible as it is.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    assert_eq!(
        property(&app, Child::Level, PropertyId::LegacyState),
        integer(0x10_0010)
    );
    assert_eq!(
        property(&app, Child::Bare, PropertyId::LegacyState),
        integer(0x1_8000)
    );
}
