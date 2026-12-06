//! `read UiaProvider` through MSAA: the provider probe of the node's
//! window, whose every answer is a value, so it has no `missing` outcome.

use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{Api, Child, MockApp, after_gone, property, read, values};

/// mockapp's MSAA window has no UI Automation provider of its own.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    let probe = property(&app, Child::Notes, PropertyId::UiaProvider);
    let Some(PropertyValue::Probe(probe)) = probe else {
        panic!("{probe:?}");
    };
    assert_eq!((probe.window, probe.provider), (app.window(), false));
}

/// The read makes no call into the application: an object gone where it
/// stands is named by its window and ids, so the probe of its window
/// answers as before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::UiaProvider])
    });
    let read = values(&outcome);
    let [Some(PropertyValue::Probe(probe))] = read.as_slice() else {
        panic!("{outcome:?}");
    };
    assert_eq!((probe.window, probe.provider), (app.window(), false));
}
