//! `event UiaFocus`: UI Automation's focus change, heard by the listener's
//! registration over the desktop.
//!
//! mockapp's window is in front, since UI Automation gives none of the focus
//! changes a hidden window's application raises (run 51590861278).

use verbatim_live::reader::platform::Element;
use verbatim_protocol::peer::EventKind;
use verbatim_reader_rules_rewrite::event::Heard;
use verbatim_reader_rules_rewrite::platform::{Access, Call, Value};
use verbatim_reader_rules_rewrite::values::uia;

use crate::common::{Api, Listener, MockApp, OwnWindow, bring_to_front, on_blocking_platform};

/// The name of an event's element and whether it has the keyboard focus, each
/// read from the application.
fn named(heard: Heard<Element>) -> (Call<Value>, Call<Value>) {
    on_blocking_platform(move |platform, may_block| {
        let element = heard.object.element.open(may_block);
        let name = platform.current(&element, uia::NAME, Access::AbsentIfLacking);
        let focused = platform.current(&element, uia::HAS_KEYBOARD_FOCUS, Access::AbsentIfLacking);
        (name, focused)
    })
}

/// A text value.
fn value(text: &str) -> Value {
    Value::Text(text.to_owned())
}

/// mockapp in front, and what listens to the desktop, with no focus event of
/// mockapp's still to come. UI Automation makes a focus event of the
/// `WinEvent` Windows raises for the window's own focus, so the registration
/// is made once that has been heard.
pub(super) fn in_front() -> (MockApp, OwnWindow, Listener) {
    let app = MockApp::start_shown(Api::Uia);
    let own = OwnWindow::show_in_front();
    let hooks = Listener::hooks();
    bring_to_front(app.window());
    let _focused = hooks.win_events(&[app.window()], &[EventKind::MsaaFocus], 1);
    drop(hooks);
    (app, own, Listener::desktop())
}

/// The focus moves to the slider, and the handler is given the slider, which
/// has the focus.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let (mut app, _own, listener) = in_front();
    app.apply("focus level");
    let heard = listener.focuses(app.process(), 1).remove(0);
    assert_eq!(named(heard), (Ok(value("Level")), Ok(Value::Bool(true))));
}

/// Two moves of the focus are heard as two events, in the order the
/// application raised them.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let (mut app, _own, listener) = in_front();
    app.apply("focus level");
    app.apply("focus notes");
    let heard = listener.focuses(app.process(), 2);
    let names: Vec<Call<Value>> = heard.into_iter().map(|heard| named(heard).0).collect();
    assert_eq!(names, [Ok(value("Level")), Ok(value("Notes"))]);
}
