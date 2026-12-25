//! `step Read` through UI Automation: a read of a node of mockapp's fixture,
//! and of the shell's taskbar, a real application's window.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::CoreRef;
use verbatim_protocol::peer::batch::{Missing, StepOutcome, Subject, SubjectSeal};
use verbatim_protocol::peer::reference::UiaNode;
use verbatim_reader_rules_rewrite::platform::{Access, CallError, GoneBy, Value, cached};
use verbatim_reader_rules_rewrite::values::uia;

use crate::common::{
    Api, Child, MockApp, Reader, Taskbar, after_gone, answer, hung, hung_after, on_platform, read,
    role, text, values,
};

use super::event_uia_focus::in_front;

const SET: [PropertyId; 2] = [PropertyId::Name, PropertyId::Role];

/// The fixture's node, and the taskbar, read as they are.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    {
        let app = MockApp::start(Api::Uia);
        let outcome = answer(&app, Child::Notes, |node| read(node, &SET));
        assert_eq!(values(&outcome), [text("Notes"), role(Role::EditableText)]);
    }
    let taskbar = Taskbar::find();
    let mut reader = Reader::new();
    let set = [PropertyId::Name, PropertyId::Role, PropertyId::WindowClass];
    let mut outcomes = reader.keep(vec![read(taskbar.subject(Api::Uia), &set)]);
    let read = values(&outcomes[0]);
    reader.release(&mut outcomes);
    assert_eq!(
        read,
        [text("Taskbar"), role(Role::Pane), text("Shell_TrayWnd")]
    );
    the_focus();
}

/// The focused element, fetched with what is read of it, in one call: what a
/// web page's element says of itself too, of which this one knows nothing.
fn the_focus() {
    let (mut app, _own, _listener) = in_front();
    app.apply("focus level");
    let set = [
        PropertyId::Name,
        PropertyId::AriaRole,
        PropertyId::AriaProperties,
        PropertyId::LandmarkType,
    ];
    let focus = Subject::<CoreRef<UiaNode>>::focus(SubjectSeal::fixture());
    let mut reader = Reader::new();
    let mut found = reader.keep(vec![read(focus, &set)]);
    let read = values(&found[0]);
    reader.release(&mut found);
    assert_eq!(read, [text("Level"), text(""), text(""), None]);
}

/// A node gone where it stands is not there; and a call on an element
/// whose window was destroyed decodes to gone, its cache still read
/// ([`after_its_window_is_destroyed`]).
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, |node| read(node, &SET));
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
    drop(app);
    after_its_window_is_destroyed();
}

/// An element read with its class cached, whose window is then destroyed:
/// a live read of it decodes to gone, and the cached class is still read
/// from its cache, which the cached read's failure being a defect rests on.
/// The element is a
/// window of the system's `STATIC` class, which UI Automation's own proxy
/// reads from the window, in a process that goes on running.
fn after_its_window_is_destroyed() {
    let mut app = MockApp::start(Api::Uia);
    let child = app.thread_window();
    let (made, destroyed) = std::sync::mpsc::channel();
    let (read, reads) = std::sync::mpsc::channel();
    let calls = std::thread::spawn(move || {
        on_platform(move |platform| {
            let element = platform
                .window_element(
                    WindowHandle::new(child).expect("a window"),
                    &[uia::CLASS_NAME],
                )
                .expect("the child window's element");
            let before = cached(
                platform.api(),
                &element,
                uia::CLASS_NAME,
                Access::AbsentIfLacking,
            )
            .or_fail();
            made.send(()).expect("the test waits");
            reads.recv().expect("the window is destroyed");
            let live = platform.current(&element, uia::CLASS_NAME, Access::AbsentIfLacking);
            let after = cached(
                platform.api(),
                &element,
                uia::CLASS_NAME,
                Access::AbsentIfLacking,
            )
            .or_fail();
            (before, live, after)
        })
    });
    destroyed.recv().expect("the element is made");
    app.close(child);
    assert!(
        !verbatim_win32::window::window_exists(child),
        "the child window is destroyed"
    );
    read.send(()).expect("the platform's thread reads");
    let (before, live, cached) = calls.join().expect("the platform's thread");
    let Ok(Value::Text(class)) = before else {
        panic!("the cached class before: {before:?}");
    };
    assert_eq!(class, "Static");
    assert!(
        matches!(live, Err(CallError::Gone(GoneBy::Answer(_)))),
        "the live read: {live:?}"
    );
    assert!(
        matches!(&cached, Ok(Value::Text(after)) if *after == class),
        "the cached read: {cached:?}, not {class:?}"
    );
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = hung(&mut app, Child::Notes, |node| {
        read(node, &[PropertyId::Name])
    });
    assert_eq!(held, "FragmentRoot");
    // The call held was the read's own: UI Automation fills the
    // element's cache in that one call, so its answer is whole.
    let outcome = outcome.expect("the held call was the step's last");
    assert_eq!(values(&outcome), [text("Notes")]);
    drop(app);
    stops_at_the_first_request_of_its_focus();
}

/// A program that stops answering exactly as Core first asks it for its focused
/// element (`focus_of`), mockapp in front with its slider focused: the call
/// held is the window's own answer to `WM_GETOBJECT`, before mockapp is asked
/// what has the focus, so the reader has no element. The same request made once
/// the program answers finds the slider.
fn stops_at_the_first_request_of_its_focus() {
    let (mut app, _own, _listener) = in_front();
    app.apply("focus level");
    // What `focus_of` asks, the focused element's identity, and its name.
    let asked = || {
        let focus = Subject::<CoreRef<UiaNode>>::focus(SubjectSeal::fixture());
        read(focus, &[PropertyId::RuntimeId, PropertyId::Name])
    };
    let (held, outcome) = hung_after(&mut app, Child::Notes, |_, _| vec![asked(), asked()]);
    assert_eq!(
        (held.as_str(), outcome.is_none()),
        ("GetObject", true),
        "{outcome:?}"
    );
    let mut reader = Reader::new();
    let mut found = reader.keep(vec![asked()]);
    let read = values(&found[0]);
    let [name, Some(PropertyValue::RuntimeId(_))] = read.as_slice() else {
        panic!("the focus is not found: {found:?}");
    };
    assert_eq!(name, &text("Level"));
    reader.release(&mut found);
}
