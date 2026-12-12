//! `read ClientChildCount` through MSAA: one read of the property per
//! outcome of its own, over mockapp's fixtures. Its `gone` is
//! `step_read`'s: the read is a call to the object, which fails as every
//! such call does once the object has gone.

use verbatim_model::property::PropertyId;

use crate::common::{MockApp, answer_alone, count, msaa_child, read, values};
use verbatim_model::Role;
use verbatim_model::property::PropertyValue;

/// A client object at child 0 whose MSAA role is client answers its
/// `accChildCount`, here none, as NVDA reads it to choose its
/// `ContentGenericClient` (`NVDAObjects/IAccessible/__init__.py` 769 to
/// 777); its role, client, is read as a pane.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_client();
    let set = [PropertyId::Role, PropertyId::ClientChildCount];
    let client = values(&answer_alone(read(msaa_child(app.window(), 0), &set)));
    assert_eq!(client, [Some(PropertyValue::Role(Role::Pane)), count(0)]);
}

/// A client object whose MSAA role is not client has no count: mockapp's
/// host, whose role is window.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_native();
    let set = [PropertyId::Role, PropertyId::ClientChildCount];
    let host = values(&answer_alone(read(msaa_child(app.window(), 0), &set)));
    assert_eq!(host, [Some(PropertyValue::Role(Role::Window)), None]);
}
