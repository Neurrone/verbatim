//! What the recorder registers with UI Automation, and each event as a
//! line. Every callback only reads the element's cache: no cross-process
//! call, and no call into a provider that has gone.

use std::sync::Arc;

use serde_json::{Value, json};
use verbatim_uia::{
    ById, Part, Subscription, followed_properties, variant_f64, variant_i32, variant_i32_array,
    variant_optional_bool, variant_string,
};
use verbatim_win32::window::focus_window;
use windows::Win32::System::Variant::{
    VARENUM, VARIANT, VT_BOOL, VT_BSTR, VT_EMPTY, VT_I4, VT_R8, VT_UNKNOWN,
};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, StructureChangeType, StructureChangeType_ChildAdded,
    StructureChangeType_ChildRemoved, StructureChangeType_ChildrenBulkAdded,
    StructureChangeType_ChildrenBulkRemoved, StructureChangeType_ChildrenInvalidated,
    StructureChangeType_ChildrenReordered, UIA_AsyncContentLoadedEventId,
    UIA_AutomationIdPropertyId, UIA_ClassNamePropertyId, UIA_ControlTypePropertyId,
    UIA_ControllerForPropertyId, UIA_Drag_DragCancelEventId, UIA_Drag_DragCompleteEventId,
    UIA_Drag_DragStartEventId, UIA_DropTarget_DragEnterEventId, UIA_DropTarget_DragLeaveEventId,
    UIA_DropTarget_DroppedEventId, UIA_EVENT_ID, UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_FrameworkIdPropertyId, UIA_HasKeyboardFocusPropertyId, UIA_HelpTextPropertyId,
    UIA_IsEnabledPropertyId, UIA_ItemStatusPropertyId, UIA_LayoutInvalidatedEventId,
    UIA_LiveRegionChangedEventId, UIA_MenuClosedEventId, UIA_MenuOpenedEventId, UIA_NamePropertyId,
    UIA_NativeWindowHandlePropertyId, UIA_PROPERTY_ID, UIA_ProcessIdPropertyId,
    UIA_RangeValueValuePropertyId, UIA_RuntimeIdPropertyId,
    UIA_SelectionItem_ElementAddedToSelectionEventId,
    UIA_SelectionItem_ElementRemovedFromSelectionEventId, UIA_SelectionItem_ElementSelectedEventId,
    UIA_SelectionItemIsSelectedPropertyId, UIA_SystemAlertEventId, UIA_Text_TextChangedEventId,
    UIA_Text_TextSelectionChangedEventId, UIA_ToggleToggleStatePropertyId,
    UIA_ToolTipClosedEventId, UIA_ToolTipOpenedEventId, UIA_ValueValuePropertyId,
    UIA_Window_WindowClosedEventId, UIA_Window_WindowOpenedEventId,
};

use crate::behind::Focus;
use crate::line::EventData;
use crate::target::{Target, window_in_target};
use crate::writer::{Arrivals, EventArrival, Message};

/// The events registered desktop-wide beside focus, so that a new window's
/// first event is not missed: only the target's are written. Each with the
/// name a line gives it.
const DESKTOP_EVENTS: [(UIA_EVENT_ID, &str); 3] = [
    (UIA_MenuOpenedEventId, "MenuOpened"),
    (UIA_Window_WindowOpenedEventId, "WindowOpened"),
    (UIA_ToolTipOpenedEventId, "ToolTipOpened"),
];

/// The automation events registered on the target's windows, each with the
/// name a line gives it.
const TARGET_EVENTS: [(UIA_EVENT_ID, &str); 18] = [
    (UIA_SelectionItem_ElementSelectedEventId, "ElementSelected"),
    (
        UIA_SelectionItem_ElementAddedToSelectionEventId,
        "ElementAddedToSelection",
    ),
    (
        UIA_SelectionItem_ElementRemovedFromSelectionEventId,
        "ElementRemovedFromSelection",
    ),
    (UIA_MenuClosedEventId, "MenuClosed"),
    (UIA_ToolTipClosedEventId, "ToolTipClosed"),
    (UIA_Window_WindowClosedEventId, "WindowClosed"),
    (UIA_LiveRegionChangedEventId, "LiveRegionChanged"),
    (UIA_SystemAlertEventId, "SystemAlert"),
    (UIA_LayoutInvalidatedEventId, "LayoutInvalidated"),
    (UIA_Drag_DragStartEventId, "DragStart"),
    (UIA_Drag_DragCancelEventId, "DragCancel"),
    (UIA_Drag_DragCompleteEventId, "DragComplete"),
    (UIA_DropTarget_DragEnterEventId, "DropTargetDragEnter"),
    (UIA_DropTarget_DragLeaveEventId, "DropTargetDragLeave"),
    (UIA_DropTarget_DroppedEventId, "DropTargetDropped"),
    (UIA_Text_TextChangedEventId, "TextChanged"),
    (UIA_Text_TextSelectionChangedEventId, "TextSelectionChanged"),
    (UIA_AsyncContentLoadedEventId, "AsyncContentLoaded"),
];

/// The properties recorded on the target's windows, beyond those the
/// outposts follow on the focus ([`followed_properties`]).
const EXTRA_PROPERTIES: [UIA_PROPERTY_ID; 2] = [
    UIA_ItemStatusPropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
];

/// An event's element as its line holds it, read from its cache, so that a
/// delivery makes no cross-process call, the runtime id included (no
/// `GetRuntimeId`).
#[derive(Clone, Debug)]
struct RecordedEvent {
    /// The name.
    name: Option<String>,
    /// The control type id.
    control_type: Option<i32>,
    /// The UIA class name.
    class_name: Option<String>,
    /// The automation id.
    automation_id: Option<String>,
    /// The UIA framework, such as `XAML` or `WinForm`.
    framework_id: Option<String>,
    /// The element's own window, none for an element that is not one,
    /// which UI Automation says with a handle of 0.
    hwnd: Option<isize>,
    /// The owning process.
    process_id: Option<u32>,
    /// Whether it has the keyboard focus.
    has_focus: bool,
    /// The runtime id.
    runtime_id: Option<Vec<i32>>,
}

impl RecordedEvent {
    /// What each part's cache request holds: what [`Self::read`] reads.
    const IDS: [i32; 9] = [
        UIA_NamePropertyId.0,
        UIA_ControlTypePropertyId.0,
        UIA_ClassNamePropertyId.0,
        UIA_AutomationIdPropertyId.0,
        UIA_FrameworkIdPropertyId.0,
        UIA_NativeWindowHandlePropertyId.0,
        UIA_ProcessIdPropertyId.0,
        UIA_HasKeyboardFocusPropertyId.0,
        UIA_RuntimeIdPropertyId.0,
    ];

    /// The element an event delivered to a part of [`part`]'s, read.
    fn delivered(element: &IUIAutomationElement) -> Self {
        Self::read(&ById::delivered(element.clone(), &Self::IDS))
    }

    /// `element`, filled with [`Self::IDS`], read from its cache. A
    /// property whose read failed is none, as one with no value is.
    fn read(element: &ById) -> Self {
        let value = |id: UIA_PROPERTY_ID| element.cached_or_default(id.0).ok();
        let text = |id| value(id).as_ref().and_then(variant_string);
        let number = |id| value(id).as_ref().and_then(variant_i32);
        Self {
            name: text(UIA_NamePropertyId),
            control_type: number(UIA_ControlTypePropertyId),
            class_name: text(UIA_ClassNamePropertyId),
            automation_id: text(UIA_AutomationIdPropertyId),
            framework_id: text(UIA_FrameworkIdPropertyId),
            hwnd: number(UIA_NativeWindowHandlePropertyId)
                .filter(|&handle| handle != 0)
                .map(|handle| handle as isize),
            process_id: number(UIA_ProcessIdPropertyId).map(i32::cast_unsigned),
            has_focus: value(UIA_HasKeyboardFocusPropertyId)
                .as_ref()
                .and_then(variant_optional_bool)
                .unwrap_or(false),
            runtime_id: value(UIA_RuntimeIdPropertyId)
                .as_ref()
                .and_then(variant_i32_array),
        }
    }
}

/// A part of `subscription`, its events' elements filled for
/// [`RecordedEvent::delivered`].
fn part(subscription: Subscription) -> Part {
    Part::by_ids(subscription, &RecordedEvent::IDS)
}

/// What every UI Automation callback shares.
#[derive(Clone)]
pub(crate) struct UiaEvents {
    arrivals: Arc<Arrivals>,
    target: Target,
}

impl UiaEvents {
    /// The recording's callbacks, for `target`.
    pub(crate) fn new(arrivals: Arc<Arrivals>, target: Target) -> Self {
        Self { arrivals, target }
    }

    /// Whether the element is the target's: its process, or in window
    /// mode the rule of [`window_in_target`] applied to its own window, or
    /// to the keyboard focus window for an element with none. Local, from
    /// the cache and local window reads.
    fn in_target(&self, fields: &RecordedEvent) -> bool {
        match self.target {
            Target::Process(pid) => fields.process_id == Some(pid),
            Target::Window { hwnd, pid } => {
                let own = fields.hwnd.or_else(focus_window);
                own.is_some_and(|own| window_in_target(hwnd, pid, own))
            }
        }
    }

    /// Writes one UI Automation event as a line.
    fn record(
        &self,
        kind: &'static str,
        fields: &RecordedEvent,
        (property, value): (Option<String>, Option<Value>),
        focus: Option<Focus>,
    ) {
        let in_target = self.in_target(fields);
        let window = fields.hwnd.or_else(focus_window);
        let data = EventData {
            kind,
            in_target,
            pid: fields.process_id,
            window,
            runtime_id: fields.runtime_id.clone(),
            name: fields.name.clone(),
            control_type: fields.control_type.map(control_type_name),
            class: fields.class_name.clone(),
            automation_id: fields.automation_id.clone(),
            framework: fields.framework_id.clone(),
            property,
            value,
            is_focus: Some(fields.has_focus),
            event: None,
            object: None,
            child: None,
        };
        self.arrivals.arrive(Message::Event(Box::new(EventArrival {
            data,
            focus,
            raised_ago_us: None,
        })));
    }
}

/// Registers desktop-wide: the focus handler, written for every process,
/// and the three events that start a new window, written only for the
/// target's.
pub(crate) fn desktop_parts(events: &UiaEvents) -> Vec<Part> {
    let focus_events = events.clone();
    let opened_events = events.clone();
    vec![
        part(Subscription::Focus {
            callback: Arc::new(move |element: &IUIAutomationElement| {
                let fields = RecordedEvent::delivered(element);
                let focus = fields
                    .process_id
                    .zip(fields.hwnd)
                    .map(|(process, window)| Focus::Uia { process, window });
                focus_events.record("uia_focus", &fields, (None, None), focus);
            }),
        }),
        part(Subscription::Events {
            events: DESKTOP_EVENTS.iter().map(|(event, _)| *event).collect(),
            callback: Arc::new(move |element: &IUIAutomationElement, event| {
                let fields = RecordedEvent::delivered(element);
                if opened_events.in_target(&fields) {
                    opened_events.record(
                        "uia_event",
                        &fields,
                        (Some(event_name(event)), None),
                        None,
                    );
                }
            }),
        }),
    ]
}

/// Registers on the target's windows: everything recorded of them but
/// focus and the three desktop-wide events.
pub(crate) fn target_parts(events: &UiaEvents) -> Vec<Part> {
    let properties: Vec<UIA_PROPERTY_ID> = followed_properties()
        .into_iter()
        .chain(EXTRA_PROPERTIES)
        .collect();
    let [
        for_properties,
        for_structure,
        for_events,
        for_notifications,
        for_position,
    ] = [events, events, events, events, events].map(Clone::clone);
    vec![
        part(Subscription::PropertyValues {
            properties,
            callback: Arc::new(
                move |element: &IUIAutomationElement, property, value: &VARIANT| {
                    for_properties.record(
                        "uia_property",
                        &RecordedEvent::delivered(element),
                        (Some(property_name(property)), value_of(value)),
                        None,
                    );
                },
            ),
        }),
        part(Subscription::Structure {
            callback: Arc::new(
                move |element: &IUIAutomationElement, change: StructureChangeType| {
                    for_structure.record(
                        "uia_structure",
                        &RecordedEvent::delivered(element),
                        (None, Some(json!(structure_name(change)))),
                        None,
                    );
                },
            ),
        }),
        part(Subscription::Events {
            events: TARGET_EVENTS.iter().map(|(event, _)| *event).collect(),
            callback: Arc::new(move |element: &IUIAutomationElement, event| {
                for_events.record(
                    "uia_event",
                    &RecordedEvent::delivered(element),
                    (Some(event_name(event)), None),
                    None,
                );
            }),
        }),
        part(Subscription::Notifications {
            callback: Arc::new(
                move |element: &IUIAutomationElement,
                      _kind,
                      _processing,
                      display: Option<String>,
                      activity: Option<String>| {
                    for_notifications.record(
                        "uia_event",
                        &RecordedEvent::delivered(element),
                        (
                            Some("Notification".to_owned()),
                            display.or(activity).map(Value::from),
                        ),
                        None,
                    );
                },
            ),
        }),
        part(Subscription::ActiveTextPosition {
            callback: Arc::new(move |element: &IUIAutomationElement, _range| {
                for_position.record(
                    "uia_event",
                    &RecordedEvent::delivered(element),
                    (Some("ActiveTextPositionChanged".to_owned()), None),
                    None,
                );
            }),
        }),
    ]
}

/// A property change's new value, null for an element-valued property.
fn value_of(value: &VARIANT) -> Option<Value> {
    let vt: VARENUM = value.vt();
    if vt == VT_EMPTY || vt == VT_UNKNOWN {
        None
    } else if vt == VT_BOOL {
        variant_optional_bool(value).map(Value::from)
    } else if vt == VT_I4 {
        variant_i32(value).map(Value::from)
    } else if vt == VT_R8 {
        variant_f64(value).map(Value::from)
    } else if vt == VT_BSTR {
        Some(Value::from(variant_string(value).unwrap_or_default()))
    } else {
        variant_string(value).map(Value::from)
    }
}

/// The name of a UI Automation control type id, or its number for one
/// this table has not heard of.
fn control_type_name(id: i32) -> String {
    const NAMES: [&str; 41] = [
        "Button",
        "Calendar",
        "CheckBox",
        "ComboBox",
        "Edit",
        "Hyperlink",
        "Image",
        "ListItem",
        "List",
        "Menu",
        "MenuBar",
        "MenuItem",
        "ProgressBar",
        "RadioButton",
        "ScrollBar",
        "Slider",
        "Spinner",
        "StatusBar",
        "Tab",
        "TabItem",
        "Text",
        "ToolBar",
        "ToolTip",
        "Tree",
        "TreeItem",
        "Custom",
        "Group",
        "Thumb",
        "DataGrid",
        "DataItem",
        "Document",
        "SplitButton",
        "Window",
        "Pane",
        "Header",
        "HeaderItem",
        "Table",
        "TitleBar",
        "Separator",
        "SemanticZoom",
        "AppBar",
    ];
    usize::try_from(id - 50000)
        .ok()
        .and_then(|index| NAMES.get(index))
        .map_or_else(|| id.to_string(), |name| (*name).to_owned())
}

/// The name a line gives property `id`, its number for one not in the table.
fn property_name(id: i32) -> String {
    let property = UIA_PROPERTY_ID(id);
    let name = if property == UIA_NamePropertyId {
        "Name"
    } else if property == UIA_ValueValuePropertyId {
        "Value"
    } else if property == UIA_RangeValueValuePropertyId {
        "RangeValue"
    } else if property == UIA_ToggleToggleStatePropertyId {
        "ToggleState"
    } else if property == UIA_IsEnabledPropertyId {
        "IsEnabled"
    } else if property == UIA_ExpandCollapseExpandCollapseStatePropertyId {
        "ExpandCollapseState"
    } else if property == UIA_HelpTextPropertyId {
        "HelpText"
    } else if property == UIA_ControllerForPropertyId {
        "ControllerFor"
    } else if property == UIA_ItemStatusPropertyId {
        "ItemStatus"
    } else if property == UIA_SelectionItemIsSelectedPropertyId {
        "IsSelected"
    } else {
        return id.to_string();
    };
    name.to_owned()
}

/// The name a line gives automation event `id`, or its number for an event
/// no list names.
fn event_name(id: i32) -> String {
    DESKTOP_EVENTS
        .iter()
        .chain(&TARGET_EVENTS)
        .find(|(event, _)| event.0 == id)
        .map_or_else(|| id.to_string(), |(_, name)| (*name).to_owned())
}

/// A structure change's name.
fn structure_name(change: StructureChangeType) -> &'static str {
    if change == StructureChangeType_ChildAdded {
        "ChildAdded"
    } else if change == StructureChangeType_ChildRemoved {
        "ChildRemoved"
    } else if change == StructureChangeType_ChildrenInvalidated {
        "ChildrenInvalidated"
    } else if change == StructureChangeType_ChildrenBulkAdded {
        "ChildrenBulkAdded"
    } else if change == StructureChangeType_ChildrenBulkRemoved {
        "ChildrenBulkRemoved"
    } else if change == StructureChangeType_ChildrenReordered {
        "ChildrenReordered"
    } else {
        "Unknown"
    }
}

#[cfg(test)]
mod tests {
    use verbatim_uia::Uia;
    use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;

    use super::*;

    /// The desktop's root, which UI Automation serves in this process,
    /// is read from its cache as a line holds it.
    #[test]
    fn an_events_element_is_read_from_its_cache() {
        let uia = Uia::new().expect("a client");
        let root = uia.root_element().expect("the desktop's root");
        let runtime = verbatim_uia::runtime_id(&root).expect("its runtime id");
        let request = uia.id_request(&RecordedEvent::IDS).expect("a request");
        let fields = RecordedEvent::read(&request.fill(&root).expect("the root, filled"));
        // SAFETY: takes no argument.
        let desktop = unsafe { GetDesktopWindow() };
        assert_eq!(
            fields.control_type.map(control_type_name).as_deref(),
            Some("Pane")
        );
        assert_eq!(fields.class_name.as_deref(), Some("#32769"));
        assert_eq!(fields.framework_id.as_deref(), Some("Win32"));
        assert_eq!(fields.automation_id, None);
        assert_eq!(fields.hwnd, Some(desktop.0 as isize));
        assert!(fields.name.is_some(), "the root has a name");
        assert!(fields.process_id.is_some_and(|process| process != 0));
        assert!(!fields.has_focus);
        assert_eq!(fields.runtime_id, Some(runtime));
    }
}
