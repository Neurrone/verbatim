//! `read SetSize` through MSAA: one read of the property per outcome
//! of its own, over mockapp's fixtures. Its `gone` is `step_read`'s: the
//! read is a call to the object, which fails as every such call does once
//! the object has gone.

use verbatim_model::property::PropertyId;

use crate::common::{
    Api, Child, MockApp, answer_alone, count, msaa_child, property, read, text, values,
};

/// A real list view's items are counted by `LVM_GETITEMCOUNT`, and a real
/// tree view's item's siblings by the control's messages
/// (`books/dev/src/explanation/design/focus-in-core.md`, "The reader rules").
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_native();
    let set = [PropertyId::Name, PropertyId::SetSize];
    let list = app.native("SysListView32");
    let item = values(&answer_alone(read(msaa_child(list, 2), &set)));
    assert_eq!(item, [text("notes.md"), count(3)]);
    let tree = app.native("SysTreeView32");
    let item = values(&answer_alone(read(msaa_child(tree, 3), &set)));
    assert_eq!(item, [text("Display"), count(2)]);
    let item = values(&answer_alone(read(msaa_child(tree, 5), &set)));
    assert_eq!(item, [text("Settings"), count(3)]);
}

/// An object that is no item has no set.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(property(&app, Child::Notes, PropertyId::SetSize), None);
}
