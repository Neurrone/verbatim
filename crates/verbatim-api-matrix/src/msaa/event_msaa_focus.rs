//! `event MsaaFocus`: `EVENT_OBJECT_FOCUS`, heard by the listener's hooks.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{State, WindowHandle};
use verbatim_protocol::peer::EventKind::{self, MsaaFocus};

use crate::common::control::{Controls, DOWN, key};
use crate::common::{Api, Listener, MockApp, Reached, msaa_child, property_after, text};

/// The focus moves to the slider, and the event's ids reach the slider,
/// which has the focus. A real list view, tree view and list box each tell of
/// themselves first, and then of the item, by its child id, that has the focus
/// in them; a key then tells of the next item alone.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start(Api::Msaa);
    let listener = Listener::hooks();
    app.apply("focus level");
    let heard = listener.win_events(&[app.window()], &[EventKind::MsaaFocus], 1);
    let focused = Reached::Object(heard[0].ids);
    let name = property_after(Vec::new(), focused.clone(), PropertyId::Name);
    assert_eq!(name, text("Level"));
    let states = property_after(Vec::new(), focused, PropertyId::States);
    let Some(PropertyValue::States(states)) = states else {
        panic!("the slider has states: {states:?}");
    };
    assert!(states.contains(State::Focused), "{states:?}");
    drop(app);

    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    app.apply("focus-item 0");
    let items = [
        (on.files, 1, "readme.txt", 2, "notes.md"),
        (on.tree, 1, "Hardware", 4, "Software"),
        (on.days, 1, "Monday", 2, "Tuesday"),
    ];
    for (control, first, first_name, next, next_name) in items {
        app.focus(control);
        let to_control = [(MsaaFocus, control, 0), (MsaaFocus, control, first)];
        assert_eq!(on.heard(&listener, &[MsaaFocus], 2), to_control);
        assert_eq!(item_name(control, first), text(first_name));
        key(control, DOWN, None);
        let to_next = [(MsaaFocus, control, next)];
        assert_eq!(on.heard(&listener, &[MsaaFocus], 1), to_next);
        assert_eq!(item_name(control, next), text(next_name));
    }
}

/// The name now read of the item `child` of `control`.
fn item_name(control: WindowHandle, child: i32) -> Option<PropertyValue> {
    property_after(Vec::new(), msaa_child(control, child), PropertyId::Name)
}

/// Three moves of the focus are heard as three events, in the order the
/// application raised them; and so are those of a real list view's items.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start(Api::Msaa);
    let listener = Listener::hooks();
    for id in ["level", "bare", "notes"] {
        app.apply(&format!("focus {id}"));
    }
    let heard = listener.win_events(&[app.window()], &[EventKind::MsaaFocus], 3);
    let objects: Vec<i32> = heard.iter().map(|tell| tell.ids.object).collect();
    // mockapp gives each node the object id of its place in the tree, the
    // window's own being 1.
    assert_eq!(objects, [3, 4, 2]);
    drop(app);

    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    app.focus(on.files);
    for row in [2, 0, 3] {
        app.apply(&format!("focus-item {row}"));
    }
    let heard = on.heard(&listener, &[MsaaFocus], 4);
    let children = [0, 3, 1, 4];
    assert_eq!(heard, children.map(|child| (MsaaFocus, on.files, child)));
}
