//! `read FocusInside` through MSAA: whether an object's `accFocus` names
//! something inside it. An object that names nothing says no, so the read
//! cannot miss, and its `gone` is `step_read`'s, as every call to the object.

use verbatim_model::property::PropertyId;

use crate::common::{Api, MockApp, answer_alone, flag, msaa_child, read, values};

/// mockapp's list names its focused child, or itself; Windows' list view names
/// its focused item only while its window has the keyboard focus, which it has
/// not here; and an item holds nothing.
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
}
