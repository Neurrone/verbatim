//! `read ApplicationVersion` through MSAA: the version of the program that owns the
//! object's window, read from Windows and the program's file.

use verbatim_model::ProgramVersion;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::NodeRef;
use verbatim_protocol::peer::batch::{Done, StepOutcome, Subject};

use crate::common::{Api, MockApp, Taskbar, answer_alone, msaa_child, read, values};

/// The version of the program of `window`, asked as Core asks it: of the window by its
/// handle, whatever interface its controls are read through.
fn of_window(window: Subject<NodeRef>) -> Option<PropertyValue> {
    let outcome = answer_alone(read(window, &[PropertyId::ApplicationVersion]));
    values(&outcome).pop().flatten()
}

/// File Explorer has a version.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let version = of_window(Taskbar::find().subject(Api::Msaa));
    let Some(PropertyValue::Version(version)) = version else {
        panic!("{version:?}");
    };
    let least = ProgramVersion::written("6").expect("a version");
    assert!(version > least, "{version}");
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

/// The read makes no call into the application: an object is named by its window and ids,
/// so the program of its window is read though File Explorer has no such object.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let taskbar = Taskbar::find();
    let gone = || Subject::from(msaa_child(taskbar.window(), 9999));
    let named = answer_alone(read(gone(), &[PropertyId::Name]));
    let StepOutcome::Done(Done::Read(named)) = named else {
        panic!("{named:?}");
    };
    assert!(named.values.0[0].value.is_err(), "{named:?}");
    let version = of_window(gone());
    assert!(
        matches!(version, Some(PropertyValue::Version(_))),
        "{version:?}"
    );
}
