//! `read States` of a window without its application: what its style word
//! says. A hung application's is
//! `facts::a_hung_window_is_read_without_its_application`'s.

use verbatim_model::property::PropertyId;
use verbatim_model::{State, WindowHandle};
use verbatim_protocol::peer::CoreRef;
use verbatim_protocol::peer::batch::{Missing, StepOutcome, Subject};
use verbatim_protocol::peer::reference::PlainWindow;

use super::plain;
use crate::common::control::Controls;
use crate::common::{Api, MockApp, answer_alone, read, states};

/// A disabled control, an edit control of several lines in a window that is
/// not shown, and that window.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    assert_eq!(
        plain(on.updates, PropertyId::States),
        states(&[State::Disabled])
    );
    drop(app);
    let app = MockApp::start(Api::Msaa);
    assert_eq!(
        plain(app.native("Edit"), PropertyId::States),
        states(&[State::Multiline])
    );
    assert_eq!(
        plain(app.window(), PropertyId::States),
        states(&[State::Invisible])
    );
}

/// A control with no such state, whose set is empty: its style says neither
/// that it is checked nor that it can have the focus.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    assert_eq!(plain(on.same, PropertyId::States), states(&[]));
}

/// A window destroyed is not there.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start_controls();
    let window = app.thread_window();
    app.close(window);
    let window = WindowHandle::new(window).expect("a window's handle");
    let window = Subject::<CoreRef<PlainWindow>>::plain(window);
    let outcome = answer_alone(read(window, &[PropertyId::States]));
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
}
