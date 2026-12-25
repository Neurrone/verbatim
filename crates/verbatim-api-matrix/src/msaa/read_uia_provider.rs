//! `read UiaProvider` through MSAA: the provider probe of the node's
//! window, one `WM_GETOBJECT` into its application. A probe the window does
//! not answer in time is its `missing` outcome.

use verbatim_model::objects::ProviderAnswer;
use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::{
    Api, Child, MockApp, after_gone, msaa_child, property, property_after, read, values,
};

/// mockapp's MSAA window has no UI Automation provider of its own, and its UI
/// Automation window has one.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    let probe = property(&app, Child::Notes, PropertyId::UiaProvider);
    let Some(PropertyValue::Probe(probe)) = probe else {
        panic!("{probe:?}");
    };
    assert_eq!(
        (probe.window, probe.answer),
        (app.window(), ProviderAnswer::NoProvider)
    );
    drop(app);

    let app = MockApp::start(Api::Uia);
    let own = msaa_child(app.window(), 0);
    let probe = property_after(Vec::new(), own, PropertyId::UiaProvider);
    let Some(PropertyValue::Probe(probe)) = probe else {
        panic!("{probe:?}");
    };
    assert_eq!(
        (probe.window, probe.answer),
        (app.window(), ProviderAnswer::Provider)
    );
}

/// A window that answers later than the probe waits has its own answer,
/// which the API decision reads as no provider.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let mut app = MockApp::start(Api::Msaa);
    // Past the probe's wait (`UIA_RAW_PROBE_TIMEOUT_MS`).
    app.apply("slow 3200");
    let probe = property(&app, Child::Notes, PropertyId::UiaProvider);
    let Some(PropertyValue::Probe(probe)) = probe else {
        panic!("{probe:?}");
    };
    assert_eq!(
        (probe.window, probe.answer),
        (app.window(), ProviderAnswer::TimedOut)
    );
}

/// The probe asks the object's window, not the object: an object gone where it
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
    assert_eq!(
        (probe.window, probe.answer),
        (app.window(), ProviderAnswer::NoProvider)
    );
}
