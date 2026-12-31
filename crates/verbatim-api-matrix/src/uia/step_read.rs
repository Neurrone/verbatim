//! `step Read` through UI Automation: a read of a node of mockapp's fixture,
//! and of the shell's taskbar, a real application's window.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::CoreRef;
use verbatim_protocol::peer::batch::{Missing, StepOutcome, StepPlace, Subject, SubjectSeal};
use verbatim_protocol::peer::plan::focus_of;
use verbatim_protocol::peer::reference::UiaNode;
use verbatim_reader_rules::platform::{Access, CallError, GoneBy, Value, cached};
use verbatim_reader_rules::values::uia;

use crate::common::control::{self, Controls};
use crate::common::{
    Api, Child, MockApp, Reached, Reader, Taskbar, after_gone, answer, hung, hung_after,
    on_platform, read, role, text, values,
};

use super::event_uia_focus::in_front;

const SET: [PropertyId; 2] = [PropertyId::Name, PropertyId::Role];

/// The fixture's node, the taskbar and real controls, read as they are.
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
    let set = [
        PropertyId::Name,
        PropertyId::Role,
        PropertyId::TopLevelWindowClass,
    ];
    let mut outcomes = reader.keep(vec![read(taskbar.subject(Api::Uia), &set)]);
    let read = values(&outcomes[0]);
    reader.release(&mut outcomes);
    assert_eq!(
        read,
        [text("Taskbar"), role(Role::Pane), text("Shell_TrayWnd")]
    );
    drop(taskbar);
    real_controls();
}

/// Real controls and an item of two, their roles and their names, an access
/// key's mark left out.
fn real_controls() {
    let app = MockApp::start_controls();
    let on = Controls::of(&app);
    let both = |read: &dyn Fn(PropertyId) -> Option<PropertyValue>| SET.map(read);
    let own = |control| both(&|id| control::own(Api::Uia, control, id));
    let item = |control| both(&|id| control::of_item(Api::Uia, control, 1, id));
    assert_eq!(
        [
            own(on.save),
            own(on.history),
            own(on.same),
            own(on.combo_box),
            own(on.slider),
            own(on.progress),
            item(on.days),
            item(on.tree),
        ],
        [
            [text("Save"), role(Role::Button)],
            [text("Keep history"), role(Role::CheckBox)],
            [text("Same window"), role(Role::RadioButton)],
            [text("Open to"), role(Role::ComboBox)],
            [text("Volume"), role(Role::Slider)],
            [text("Copied"), role(Role::ProgressBar)],
            [text("Monday"), role(Role::ListItem)],
            [text("Hardware"), role(Role::TreeItem)],
        ]
    );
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
                .connecting()
                .expect("an outpost\'s")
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
/// the program answers finds the slider, fetched with what is read of it: what
/// a web page's element says of itself too, of which this one says nothing.
fn stops_at_the_first_request_of_its_focus() {
    let (mut app, _own, listener) = in_front();
    app.apply("focus level");
    // UI Automation asks mockapp as it tells the listener of that focus, and the
    // call held is the next of any client.
    let _heard = listener.focuses(app.process(), 1);
    let asked = || {
        let asked = focus_of::<()>().into_batch().0;
        asked.expect("a batch").into_steps()
    };
    let twice = [asked(), asked()].into_iter().flatten().collect();
    let (held, outcome) = hung_after(&mut app, Child::Notes, |_, _| twice);
    assert_eq!(
        (held.as_str(), outcome.is_none()),
        ("GetObject", true),
        "{outcome:?}"
    );
    let of_a_page = read(
        Subject::<CoreRef<UiaNode>>::focus(SubjectSeal::fixture()),
        &[
            PropertyId::AriaRole,
            PropertyId::AriaProperties,
            PropertyId::LandmarkType,
            PropertyId::HasInvokePattern,
        ],
    );
    let mut reader = Reader::new();
    let mut steps = asked();
    let focus = Reached::Answered(StepPlace(0));
    steps.push(read(focus, &[PropertyId::RuntimeId, PropertyId::Name]));
    steps.push(of_a_page);
    let mut found = reader.keep(steps);
    let read = values(&found[1]);
    let [name, Some(PropertyValue::RuntimeId(_))] = read.as_slice() else {
        panic!("the focus is not found: {found:?}");
    };
    assert_eq!(name, &text("Level"));
    let nothing = [text(""), text(""), None, None];
    assert_eq!(values(&found[2]), nothing);
    reader.release(&mut found);
}
