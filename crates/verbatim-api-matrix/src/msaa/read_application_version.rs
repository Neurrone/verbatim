//! `read ApplicationVersion` through MSAA: the version of the program that owns the
//! object's window, read from Windows and the program's file.

use verbatim_model::ProgramVersion;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::NodeRef;
use verbatim_protocol::peer::batch::Subject;

use crate::common::{Api, Child, MockApp, Taskbar, after_gone, answer_alone, read, values};

/// The version of the program of `window`, asked as Core asks it: of the window by its
/// handle, whatever interface its controls are read through.
fn of_window(window: Subject<NodeRef>) -> Option<PropertyValue> {
    let outcome = answer_alone(read(window, &[PropertyId::ApplicationVersion]));
    values(&outcome).pop().flatten()
}

/// File Explorer has a version, which Core can read again.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let version = of_window(Taskbar::find().subject(Api::Msaa));
    let Some(PropertyValue::Text(version)) = version else {
        panic!("{version:?}");
    };
    let least = ProgramVersion::written("6").expect("a version");
    let read = ProgramVersion::written(&version);
    assert!(read.is_some_and(|read| read > least), "{version}");
}

/// mockapp has none, whichever interface its window answers.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    for api in [Api::Msaa, Api::Uia] {
        let app = MockApp::start(api);
        assert_eq!(of_window(Api::Msaa.window(app.window())), None);
    }
}

/// The read makes no call into the application: an object gone where it stands is named
/// by its window and ids, so its window's program is read as before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::ApplicationVersion])
    });
    assert_eq!(values(&outcome), [None]);
}
