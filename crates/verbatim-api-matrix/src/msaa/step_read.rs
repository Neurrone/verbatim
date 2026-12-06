//! `step Read` through MSAA: a read of a node of mockapp's fixture,
//! and of the shell's taskbar, a real application's window.

use verbatim_model::Role;
use verbatim_model::peer::batch::{Missing, StepOutcome};
use verbatim_model::property::PropertyId;

use crate::common::{
    Api, Child, MockApp, Reader, Taskbar, after_gone, answer, hung, read, role, text, values,
};

const SET: [PropertyId; 2] = [PropertyId::Name, PropertyId::Role];

/// The fixture's node, and the taskbar, read as they are.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    {
        let app = MockApp::start(Api::Msaa);
        let outcome = answer(&app, Child::Notes, |node| read(node, &SET));
        assert_eq!(values(&outcome), [text("Notes"), role(Role::EditableText)]);
    }
    let taskbar = Taskbar::find();
    let mut reader = Reader::new();
    let set = [PropertyId::Name, PropertyId::Role, PropertyId::WindowClass];
    let mut outcomes = reader.keep(vec![read(taskbar.subject(Api::Msaa), &set)]);
    let read = values(&outcomes[0]);
    reader.release(&mut outcomes);
    assert_eq!(
        read,
        [text("Taskbar"), role(Role::Pane), text("Shell_TrayWnd")]
    );
}

/// A node gone where it stands is not there.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| read(node, &SET));
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Msaa);
    let (held, outcome) = hung(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::Name])
    });
    assert_eq!(held, "GetObject");
    // The call held was the object's own request; every call after it
    // is refused.
    assert!(matches!(outcome, StepOutcome::Failed), "{outcome:?}");
}
