//! `event NameChange`: `EVENT_OBJECT_NAMECHANGE`, heard by the listener's hooks.

use verbatim_protocol::peer::EventKind::NameChange;

use verbatim_model::property::PropertyId;

use crate::common::control::{Controls, set_text};
use crate::common::{Api, Listener, MockApp, Reached, msaa_child, property_after, text};

/// A real check box is given another text, and a scripted node another name:
/// the event's ids reach each, whose new name is then read.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let listener = Listener::hooks();
    set_text(on.check_box, "Play music");
    let changed = [(NameChange, on.check_box, 0)];
    assert_eq!(on.heard(&listener, &[NameChange], 1), changed);
    let name = property_after(Vec::new(), msaa_child(on.check_box, 0), PropertyId::Name);
    assert_eq!(name, text("Play music"));
    drop(app);

    let mut app = MockApp::start(Api::Msaa);
    app.apply("set-name level Loudness");
    let heard = listener.win_events(&[app.window()], &[NameChange], 1);
    let renamed = Reached::Object(heard[0].ids);
    let name = property_after(Vec::new(), renamed, PropertyId::Name);
    assert_eq!(name, text("Loudness"));
}

/// Changes of three controls are heard in the order they were made.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let listener = Listener::hooks();
    for control in [on.own, on.check_box, on.same] {
        set_text(control, "Changed");
    }
    let changed = [on.own, on.check_box, on.same].map(|control| (NameChange, control, 0));
    assert_eq!(on.heard(&listener, &[NameChange], 3), changed);
}
