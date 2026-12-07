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
    references_to_the_live_desktop_are_decoded(&root);
    // The list, the relations and the custom properties NVDA registers.
    let read: BTreeSet<_> = names::READ.iter().chain(&names::RELATIONS).collect();
    assert_eq!(root.props.len(), read.len() + 3);
    assert!(!root.props.contains_key("StylesStyleName"));
    // Relations name other windows, which can disappear between the cache
    // read and reading their runtime IDs. Their decoding is checked above
    // against the desktop itself, whose lifetime covers this test.
    let other = root
        .props
        .iter()
        .filter(|(name, _)| !names::RELATIONS.contains(&name.as_str()))
        .filter(|(_, property)| {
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

#[expect(
    unsafe_code,
    reason = "This native COM fixture constructs live element arrays to test the capture wrapper's decoding"
)]
fn references_to_the_live_desktop_are_decoded(
    root: &Found<windows::Win32::UI::Accessibility::IUIAutomationElement>,
) {
    use verbatim_capture::variant::value;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{CUIAutomation8, IUIAutomation6, TreeScope_Element};
    use windows::core::{IUnknown, Interface};

    // SAFETY: Uia::new has initialized COM; this is a local system client.
    let client: IUIAutomation6 =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
            .expect("a client for native element arrays");
    let mut kept = Vec::new();
    let one = VARIANT::from(
        root.node
            .cast::<IUnknown>()
            .expect("the desktop's interface"),
    );
    assert_eq!(value(&one, &mut kept), Value::Element(root.id.clone()));
    assert_eq!(kept.len(), 1);
    assert!(
        // SAFETY: both elements are live, and this only compares their identity.
        unsafe { client.CompareElements(&root.node, &kept[0].1) }
            .expect("same desktop")
            .as_bool()
    );
    kept.clear();

    // SAFETY: local conditions; neither searches nor changes the session's windows.
    let yes = unsafe { client.CreateTrueCondition() }.expect("true condition");
    // SAFETY: as above.
    let no = unsafe { client.CreateFalseCondition() }.expect("false condition");
    for (condition, expected) in [(yes, vec![root.id.clone()]), (no, vec![])] {
        // SAFETY: Element scope searches only the live desktop itself, not its children.
        let array =
            unsafe { root.node.FindAll(TreeScope_Element, &condition) }.expect("native array");
        let raw = VARIANT::from(array.cast::<IUnknown>().expect("the array's interface"));
        assert_eq!(value(&raw, &mut kept), Value::Elements(expected.clone()));
        assert_eq!(kept.len(), expected.len());
        for (_, element) in &kept {
            assert!(
                // SAFETY: both references are live elements of this desktop.
                unsafe { client.CompareElements(&root.node, element) }
                    .expect("same desktop")
                    .as_bool()
            );
        }
        kept.clear();
    }
}
