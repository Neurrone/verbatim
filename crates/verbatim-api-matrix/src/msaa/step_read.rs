//! `step Read` through MSAA: a read of a node of mockapp's fixture,
//! and of the shell's taskbar, a real application's window.

use verbatim_model::Role;
use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::{Missing, StepOutcome};
use verbatim_reader_rules::platform::{CallError, Field, GoneBy, TextField, Value};

use crate::common::control::{self, Controls};
use crate::common::{
    Api, CLIENT, Child, MockApp, Reader, Taskbar, after_gone, answer, hung, on_platform,
    raw_window, read, role, text, values,
};

const SET: [PropertyId; 2] = [PropertyId::Name, PropertyId::Role];

/// The fixture's node, the taskbar and real controls, read as they are.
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
    let set = [PropertyId::Name, PropertyId::Role, PropertyId::RawWindow];
    let mut outcomes = reader.keep(vec![read(taskbar.subject(Api::Msaa), &set)]);
    let read = values(&outcomes[0]);
    reader.release(&mut outcomes);
    assert_eq!(
        read,
        [
            text("Taskbar"),
            role(Role::Pane),
            raw_window("Shell_TrayWnd", 0)
        ]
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
    let own = |control| both(&|id| control::own(Api::Msaa, control, id));
    let item = |control| both(&|id| control::of_item(Api::Msaa, control, 1, id));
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

/// A node gone where it stands is not there; and a call on an object its
/// server disconnected decodes to gone ([`disconnected`]).
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| read(node, &SET));
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
    drop(app);
    disconnected();
}

/// A call on an object whose server has disconnected it decodes to gone:
/// mockapp answers every call on a node it disconnected with
/// `RPC_E_DISCONNECTED`, as COM does for a server's object it has
/// disconnected.
fn disconnected() {
    let mut app = MockApp::start(Api::Msaa);
    let (child, _) = Child::Notes.place();
    let ids = MsaaIds {
        window: app.window(),
        object: CLIENT,
        child,
    };
    let (made, disconnected) = std::sync::mpsc::channel();
    let (read, reads) = std::sync::mpsc::channel();
    let calls = std::thread::spawn(move || {
        on_platform(move |platform| {
            let object = platform.object(ids).expect("the node's object");
            let before = platform.field(&object, Field::Text(TextField::Name));
            made.send(()).expect("the test waits");
            reads.recv().expect("the node is disconnected");
            (
                before,
                platform.field(&object, Field::Text(TextField::Name)),
            )
        })
    });
    disconnected.recv().expect("the object is made");
    app.apply(&format!("disconnect {}", Child::Notes.id()));
    read.send(()).expect("the platform's thread reads");
    let (before, after) = calls.join().expect("the platform's thread");
    assert_eq!(before, Ok(Value::Text("Notes".to_owned())));
    assert!(
        matches!(after, Err(CallError::Gone(GoneBy::Answer(_)))),
        "the read after: {after:?}"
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
    // is refused, which stops the run there.
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
