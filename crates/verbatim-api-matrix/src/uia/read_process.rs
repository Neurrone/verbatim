//! `read Process` through UI Automation: the process that serves an element. UI
//! Automation knows it whatever the provider says, so it has no `missing`
//! outcome. Its `gone` is `step_read`'s: UI Automation fills the element's
//! cache in one call whatever property it names.

use verbatim_model::Pid;
use verbatim_model::property::{PropertyId, PropertyValue};

use crate::common::control::{self, Controls};
use crate::common::{Api, Child, MockApp, property};

/// mockapp's, of an element whose provider says it, of one whose provider
/// answers none, and of a real control, whose provider is Windows' own.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let process = |app: &MockApp| Pid::known(app.process()).map(PropertyValue::Process);
    let mut app = MockApp::start(Api::Uia);
    let read = |app: &MockApp| property(app, Child::Notes, PropertyId::Process);
    assert_eq!(read(&app), process(&app));
    app.apply("answer-property 30002 empty");
    assert_eq!(read(&app), process(&app));
    drop(app);
    let app = MockApp::start_controls();
    let slider = Controls::of(&app).slider;
    assert_eq!(
        control::own(Api::Uia, slider, PropertyId::Process),
        process(&app)
    );
}
