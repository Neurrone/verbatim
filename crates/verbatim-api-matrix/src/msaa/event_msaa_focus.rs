//! `event MsaaFocus`: `EVENT_OBJECT_FOCUS`, heard by the listener's hooks.

use verbatim_model::State;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::EventKind;

use crate::common::{Api, Listener, MockApp, Reached, property_after, text};

/// The focus moves to the slider, and the event's ids reach the slider,
/// which has the focus.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start(Api::Msaa);
    let listener = Listener::hooks();
    app.apply("focus level");
    let heard = listener.win_events(&[app.window()], &[EventKind::MsaaFocus], 1);
    let focused = Reached::Object(heard[0].ids);
    let name = property_after(Vec::new(), focused.clone(), PropertyId::Name);
    assert_eq!(name, text("Level"));
    let states = property_after(Vec::new(), focused, PropertyId::States);
    let Some(PropertyValue::States(states)) = states else {
        panic!("the slider has states: {states:?}");
    };
    assert!(states.contains(State::Focused), "{states:?}");
}

/// Three moves of the focus are heard as three events, in the order the
/// application raised them.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start(Api::Msaa);
    let listener = Listener::hooks();
    for id in ["level", "bare", "notes"] {
        app.apply(&format!("focus {id}"));
    }
    let heard = listener.win_events(&[app.window()], &[EventKind::MsaaFocus], 3);
    let objects: Vec<i32> = heard.iter().map(|tell| tell.ids.object).collect();
    // mockapp gives each node the object id of its place in the tree, the
    // window's own being 1.
    assert_eq!(objects, [3, 4, 2]);
}
