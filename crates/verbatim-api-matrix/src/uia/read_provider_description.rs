//! `read ProviderDescription` through UI Automation: UI Automation makes it itself, from the
//! providers that serve the element, so it has no `missing` outcome. Its `gone` is
//! `step_read`'s: UI Automation fills the element's cache in one call
//! whatever property it names.

use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{Api, Child, MockApp, property};

/// The description names the process that serves the element.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_details(Api::Uia);
    let read = property(&app, Child::Notes, PropertyId::ProviderDescription);
    let Some(PropertyValue::Text(described)) = read else {
        panic!("no text: {read:?}");
    };
    let process = format!("pid:{}", app.process());
    assert!(described.contains(&process), "{described}");
}
