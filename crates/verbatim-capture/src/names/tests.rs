use std::collections::{BTreeMap, BTreeSet};

use verbatim_world::format::{Property, Value};

use super::{EVENT_CACHE, PROPERTIES, READ, RELATIONS, patterns};

/// The patterns NVDA's UI Automation object fetches from an element, by
/// `_get_UIASelectionItemPattern`, `_get_UIASelectionPattern2` and
/// `_get_UIATextPattern` (`nvda/source/NVDAObjects/UIA/__init__.py` 1693 to
/// 1716 and 1767 to 1773).
const ASKED: [&str; 3] = ["Selection2", "SelectionItem", "Text"];

#[test]
fn the_read_list_says_whether_each_pattern_nvda_asks_for_is_supported() {
    let read: BTreeMap<String, Property> = READ
        .iter()
        .map(|name| {
            let supported = Property {
                plain: Value::Bool(true),
                ex: Value::Bool(true),
                remote: None,
            };
            ((*name).to_owned(), supported)
        })
        .collect();
    let known = patterns(&read);
    let unknown: Vec<_> = ASKED
        .iter()
        .filter(|asked| !known.contains_key(**asked))
        .collect();
    assert!(unknown.is_empty(), "not read: {unknown:?}");
}

#[test]
fn the_read_list_holds_what_the_recorder_itself_judges_by() {
    // An element's window, its text, the focus's events, a reused runtime
    // id (`elements.rs`, `TELLING`) and a dialog's text (`Found::dialog_part`).
    let own = [
        "RuntimeId",
        "NativeWindowHandle",
        "IsTextPatternAvailable",
        "ClassName",
        "AutomationId",
        "Name",
        "ControlType",
        "SelectionItemSelectionContainer",
        "IsDialog",
        "ValueIsReadOnly",
    ];
    let unread: Vec<_> = own.iter().filter(|name| !READ.contains(name)).collect();
    assert!(unread.is_empty(), "not read: {unread:?}");
}

/// The properties whose value UI Automation gives as an element or an array
/// of elements (`VT_UNKNOWN`, alone or in an array), from its reference of
/// automation element property identifiers, with the legacy selection, an
/// array of MSAA objects that UI Automation answers as elements.
const ELEMENT_VALUED: [&str; 20] = [
    "LabeledBy",
    "ControllerFor",
    "DescribedBy",
    "FlowsTo",
    "FlowsFrom",
    "SelectionSelection",
    "SelectionItemSelectionContainer",
    "GridItemContainingGrid",
    "TableRowHeaders",
    "TableColumnHeaders",
    "TableItemRowHeaderItems",
    "TableItemColumnHeaderItems",
    "AnnotationObjects",
    "AnnotationTarget",
    "SpreadsheetItemAnnotationObjects",
    "DragGrabbedItems",
    "Selection2FirstSelectedItem",
    "Selection2LastSelectedItem",
    "Selection2CurrentSelectedItem",
    "LegacyIAccessibleSelection",
];

/// Main's rule, kept by Dickson's ruling (2026-12-03): every relation's
/// targets are read, so every element-valued property is read.
#[test]
fn the_read_lists_hold_every_relation() {
    let table: BTreeSet<_> = ELEMENT_VALUED.iter().copied().collect();
    assert!(table.iter().all(|name| PROPERTIES.contains(name)));
    let read: BTreeSet<_> = READ.iter().chain(&RELATIONS).copied().collect();
    let unread: Vec<_> = table.difference(&read).collect();
    assert!(unread.is_empty(), "not read: {unread:?}");
    assert!(RELATIONS.iter().all(|name| table.contains(name)));
}

#[test]
fn the_event_cache_names_properties() {
    assert!(EVENT_CACHE.iter().all(|name| PROPERTIES.contains(name)));
}
