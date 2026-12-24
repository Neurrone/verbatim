//! `read ChildCount` through MSAA: one read of the property per outcome of
//! its own, over mockapp's real tree view, whose items the control counts by
//! its messages.

use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::batch::StepOutcome;

use crate::common::{
    MockApp, Reader, answer_alone, count, msaa_child, node_of, read, text, values,
};

/// A tree view item's children, expanded or none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start_native();
    let set = [PropertyId::Name, PropertyId::ChildCount];
    let tree = app.native("SysTreeView32");
    let item = values(&answer_alone(read(msaa_child(tree, 1), &set)));
    assert_eq!(item, [text("Hardware"), count(2)]);
    let item = values(&answer_alone(read(msaa_child(tree, 4), &set)));
    assert_eq!(item, [text("Software"), count(0)]);
}

/// An item of another control has no count.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start_native();
    let set = [PropertyId::Name, PropertyId::ChildCount];
    let list = app.native("SysListView32");
    let item = values(&answer_alone(read(msaa_child(list, 1), &set)));
    assert_eq!(item, [text("readme.txt"), None]);
}

/// An item kept from before its application closed is not there.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let app = MockApp::start_native();
    let item = msaa_child(app.native("SysTreeView32"), 1);
    let mut reader = Reader::new();
    let (item, mut kept) = node_of(&mut |steps| reader.keep(steps), &item);
    app.quit();
    let mut outcomes = reader.keep(vec![read(&item, &[PropertyId::ChildCount])]);
    assert!(
        matches!(outcomes.first(), Some(StepOutcome::NotThere(_))),
        "{outcomes:?}"
    );
    reader.release_all(&mut [&mut kept, &mut outcomes]);
}
