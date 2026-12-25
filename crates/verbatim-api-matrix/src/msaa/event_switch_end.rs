//! `event SwitchEnd`: `EVENT_SYSTEM_SWITCHEND`, heard by the listener's hooks.
//! mockapp raises it: a real one needs Alt+Tab, which changes the window in front
//! and is for a scenario.

use verbatim_protocol::peer::EventKind::{NameChange, SwitchEnd};

use crate::common::{Api, Listener, MockApp};

/// `EVENT_SYSTEM_SWITCHEND`.
const SWITCH_END: u32 = 0x15;

/// The event has the ids it was raised with: the window's, and the object id
/// mockapp gives the slider for its place in the tree.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start(Api::Msaa);
    let listener = Listener::hooks();
    app.apply(&format!("raise level {SWITCH_END}"));
    let ids = listener.win_events(&[app.window()], &[SwitchEnd], 1)[0].ids;
    assert_eq!((ids.object, ids.child), (3, 0));
}

/// It is heard in its place among the changes round it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start(Api::Msaa);
    let listener = Listener::hooks();
    app.apply("set-name level Before");
    app.apply(&format!("raise root {SWITCH_END}"));
    app.apply("set-name bare After");
    app.apply(&format!("raise notes {SWITCH_END}"));
    let heard = listener.win_events(&[app.window()], &[NameChange, SwitchEnd], 4);
    let heard: Vec<_> = heard
        .iter()
        .map(|tell| (tell.event.kind(), tell.ids.object))
        .collect();
    let expected = [
        (NameChange, 3),
        (SwitchEnd, 1),
        (NameChange, 4),
        (SwitchEnd, 2),
    ];
    assert_eq!(heard, expected);
}
