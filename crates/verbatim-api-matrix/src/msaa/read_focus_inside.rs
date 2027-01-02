//! `read FocusInside` through MSAA: whether an object's `accFocus` names
//! something inside it. An object that names nothing says no, so the read
//! cannot miss, and its `gone` is `step_read`'s, as every call to the object.

use verbatim_model::property::PropertyId;

use crate::common::control::{Controls, select};
use crate::common::{
    Api, MockApp, OwnWindow, answer_alone, bring_to_front, flag, msaa_child, read, until_active,
    until_unfocused, values,
};

/// mockapp's list names its focused child, or itself, and nothing while another list has
/// the focus; Windows' list view, tree
/// view and list box name their focused item only while they have the keyboard
/// focus and their window is in front; and an item holds nothing.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let inside = |window, child| {
        let set = [PropertyId::FocusInside];
        values(&answer_alone(read(msaa_child(window, child), &set)))
    };
    let mut app = MockApp::start_chosen(Api::Msaa);
    app.apply("focus choices");
    assert_eq!(inside(app.window(), 1), [flag(false)]);
    app.apply("focus one");
    assert_eq!(inside(app.window(), 1), [flag(true)]);
    app.apply("focus three");
    assert_eq!(inside(app.window(), 1), [flag(false)]);
    let list = app.native("SysListView32");
    assert_eq!(inside(list, 0), [flag(false)]);
    assert_eq!(inside(list, 2), [flag(false)]);
    drop(app);
    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    let controls = [on.files, on.tree, on.days];
    app.apply("focus-item 1");
    select(on.tree, 1);
    let own = OwnWindow::show_in_front();
    bring_to_front(app.window());
    until_active(app.window());
    for control in controls {
        app.focus(control);
        assert_eq!(inside(control, 0), [flag(true)]);
        assert_eq!(inside(control, 1), [flag(false)]);
    }
    bring_to_front(own.window());
    until_unfocused(app.window());
    for control in controls {
        assert_eq!(inside(control, 0), [flag(false)]);
    }
}
