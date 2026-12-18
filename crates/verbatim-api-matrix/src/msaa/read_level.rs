//! `read Level` through MSAA: one read of the property per outcome of its
//! own, over mockapp's fixtures. Its `gone` is `step_read`'s: the read is
//! a call to the object, which fails as every such call does once the
//! object has gone.

use verbatim_model::property::PropertyId;

use crate::common::{MockApp, answer_alone, count, msaa_child, read, text, values};

/// A real tree view's item's level is its `accValue` as a whole number,
/// as NVDA's `treeview_level` (`NVDAObjects/IAccessible/sysTreeView32.py`
/// 63 and 64), which comctl32 counts from 0 at the root
/// (`books/dev/src/explanation/design/focus-in-core.md`, "The reader rules").
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_native();
    let set = [PropertyId::Name, PropertyId::Level];
    let tree = app.native("SysTreeView32");
    let item = values(&answer_alone(read(msaa_child(tree, 1), &set)));
    assert_eq!(item, [text("Hardware"), count(0)]);
    let item = values(&answer_alone(read(msaa_child(tree, 2), &set)));
    assert_eq!(item, [text("Disks"), count(1)]);
}

/// A list view's item has no level.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_native();
    let set = [PropertyId::Name, PropertyId::Level];
    let list = app.native("SysListView32");
    let item = values(&answer_alone(read(msaa_child(list, 1), &set)));
    assert_eq!(item, [text("readme.txt"), None]);
}
