//! `read Name` through MSAA: one read of the property per outcome of its
//! own, over mockapp's fixture. Its `gone` is `step_read`'s: the read is a
//! call to the object, which fails as every such call does once the object
//! has gone. Its `value` is `step_read`'s too, which reads and asserts the
//! property.

use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property};

/// A node with no name.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(property(&app, Child::Bare, PropertyId::Name), None);
}
