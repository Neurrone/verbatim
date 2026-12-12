//! `read Role` through MSAA: one read of the property per outcome of its
//! own, over mockapp's fixture. Its `gone` is `step_read`'s: the read is a
//! call to the object, which fails as every such call does once the object
//! has gone. Its `value` is `step_read`'s too, which reads and asserts the
//! property.

use verbatim_model::Role;
use verbatim_model::property::PropertyId;

use crate::common::{Api, Child, MockApp, property, role};

/// A role the object answers as empty parses to the unknown role, never
/// to a role the node does not have.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let mut app = MockApp::start(Api::Msaa);
    app.apply("answer-acc-role empty");
    assert_eq!(
        property(&app, Child::Notes, PropertyId::Role),
        role(Role::Unknown)
    );
}
