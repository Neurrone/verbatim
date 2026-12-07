//! What needs no application: the client with everything it asks for, and
//! the desktop's own element, which UI Automation serves in this process. It
//! is a program of its own, since nothing else in a process may use UI
//! Automation while the client is made.

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

use std::collections::BTreeSet;

use verbatim_capture::clock::Clock;
use verbatim_capture::elements::{Found, Tree};
use verbatim_capture::names;
use verbatim_capture::uia::{Sink, Uia, listen};
use verbatim_world::format::Value;

#[test]
fn the_desktops_element_is_read_by_the_list_and_nvdas_events_can_be_asked_for() {
    let clock = Clock::start().expect("a clock");
    let mut uia = Uia::new(clock).expect("UI Automation");
    let root = uia.root().expect("the desktop's element");
    // The list, the relations and the custom properties NVDA registers.
    let read: BTreeSet<_> = names::READ.iter().chain(&names::RELATIONS).collect();
    assert_eq!(root.props.len(), read.len() + 3);
    assert!(!root.props.contains_key("StylesStyleName"));
    let other = root.props.iter().filter(|(_, property)| {
        matches!(property.plain, Value::Failed(_) | Value::Other(_))
            || matches!(property.ex, Value::Failed(_) | Value::Other(_))
    });
    let other: Vec<_> = other.map(|(name, _)| name.as_str()).collect();
    assert_eq!(other, Vec::<&str>::new());
    assert_eq!(
        root.props["ClassName"].plain,
        Value::Text("#32769".to_owned())
    );
    assert_eq!(root.props["ValueIsReadOnly"].ex, Value::NotSupported);
    assert_eq!(root.props["ValueIsReadOnly"].plain, Value::Bool(true));
    // Each custom id is one this machine gave.
    let given = uia
        .custom_properties
        .values()
        .chain(uia.custom_annotations.values());
    assert!(given.clone().all(|id| *id > 0), "{given:?}");
    // With its children, which are the session's top-level windows: it is
    // read whole, they without what is not asked of a child.
    let read = uia
        .read(&root.node, true)
        .expect("the desktop with its children");
    let keys = |found: &Found<_>| -> BTreeSet<String> { found.props.keys().cloned().collect() };
    assert_eq!(keys(&read), keys(&root));
    let children = read.children.expect("its children");
    assert!(!children.is_empty(), "the session has top-level windows");
    let mut narrow = keys(&root);
    narrow.retain(|name| !names::NOT_OF_SIBLINGS.contains(&name.as_str()));
    assert_eq!(
        narrow.len() + names::NOT_OF_SIBLINGS.len(),
        root.props.len()
    );
    for child in &children {
        assert_eq!(keys(child), narrow, "{:?}", child.id);
    }
    let sink: Sink = std::sync::Arc::new(|_| ());
    listen(&mut uia, clock, sink).expect("NVDA's events");
    uia.stop().expect("the events taken back");
}
