//! What needs no application: the client with everything it asks for, and
//! the desktop's own element, which UI Automation serves in this process. It
//! is a program of its own, since nothing else in a process may use UI
//! Automation while the client is made.

use verbatim_capture::clock::Clock;
use verbatim_capture::names;
use verbatim_capture::uia::{Sink, Uia, asked};
use verbatim_world::format::{Double, Value};

#[test]
fn the_desktops_element_is_read_whole_and_every_event_can_be_asked_for() {
    let clock = Clock::start();
    let uia = Uia::new(clock).expect("UI Automation");
    let root = uia.root().expect("the desktop's element");
    assert_eq!(root.props.len(), names::PROPERTIES.len() + 3);
    // Only these two are arrays of strings, which no reader asks for.
    let other = root.props.iter().filter(|(_, property)| {
        matches!(property.plain, Value::Failed(_) | Value::Other(_))
            || matches!(property.ex, Value::Failed(_) | Value::Other(_))
    });
    let other: Vec<_> = other.map(|(name, _)| name.as_str()).collect();
    assert_eq!(other, ["DragDropEffects", "DropTargetDropTargetEffects"]);
    assert_eq!(
        root.props["ClassName"].plain,
        Value::Text("#32769".to_owned())
    );
    assert_eq!(root.props["RangeValueValue"].ex, Value::NotSupported);
    assert_eq!(root.props["RangeValueValue"].plain, Value::R8(Double(0.0)));
    // Each custom id is one this machine gave.
    let given = uia
        .custom_properties
        .values()
        .chain(uia.custom_annotations.values());
    assert!(given.clone().all(|id| *id > 0), "{given:?}");
    let sink: Sink = std::sync::Arc::new(|_| ());
    asked(&uia, clock, sink).expect("a group of every event");
}
