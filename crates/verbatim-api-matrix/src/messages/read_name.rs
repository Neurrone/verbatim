//! `read Name` of a window without its application: its text, which Windows
//! keeps for it (`InternalGetWindowText`). A hung application's is
//! `facts::a_hung_window_is_read_without_its_application`'s.

use verbatim_model::WindowHandle;
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::CoreRef;
use verbatim_protocol::peer::batch::{Missing, StepOutcome, Subject};
use verbatim_protocol::peer::reference::PlainWindow;

use super::plain;
use crate::common::control::Controls;
use crate::common::{MockApp, answer_alone, read, text};

/// A window's title, and a control's text, its access key's mark with it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    assert_eq!(plain(app.window(), PropertyId::Name), text("Matrix Window"));
    assert_eq!(plain(on.save, PropertyId::Name), text("&Save"));
}

/// A window with no text.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_controls();
    assert_eq!(plain(app.native("SysListView32"), PropertyId::Name), None);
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
    let outcome = answer_alone(read(window, &[PropertyId::Name]));
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
}
