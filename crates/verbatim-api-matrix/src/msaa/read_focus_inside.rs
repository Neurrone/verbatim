//! `read FocusInside` through MSAA: whether an object's `accFocus` names
//! something inside it. An object that names nothing says no, so the read
//! cannot miss, and its `gone` is `step_read`'s, as every call to the object.

use verbatim_model::property::PropertyId;

use crate::common::control::{Controls, select};
use crate::common::{Api, MockApp, answer_alone, flag, msaa_child, read, values};

/// mockapp's list names its focused child, or itself; Windows' list view names
/// its focused item only while its window has the keyboard focus, as a tree view
/// and a list box do; and an item holds nothing.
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
    let list = app.native("SysListView32");
    assert_eq!(inside(list, 0), [flag(false)]);
    assert_eq!(inside(list, 2), [flag(false)]);
    drop(app);
    let mut app = MockApp::start_controls();
    let on = Controls::of(&app);
    app.apply("focus-item 1");
    select(on.tree, 1);
    for control in [on.files, on.tree, on.days] {
        assert_eq!(inside(control, 0), [flag(false)]);
        app.focus(control);
        assert_eq!(inside(control, 0), [flag(true)]);
        assert_eq!(inside(control, 1), [flag(false)]);
    }
}
