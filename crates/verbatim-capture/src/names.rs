//! UI Automation's names for its properties, text attributes and events,
//! each list in the order of their ids from its first, as
//! `UIAutomationClient.h` numbers them.

use std::collections::BTreeMap;

use verbatim_world::format::{Property, Value, Views};

/// The first property's id.
pub const FIRST_PROPERTY: i32 = 30000;

/// Every property UI Automation defines, by which a capture names what an
/// event or a read answers.
pub const PROPERTIES: [&str; 175] = [
    "RuntimeId",
    "BoundingRectangle",
    "ProcessId",
    "ControlType",
    "LocalizedControlType",
    "Name",
    "AcceleratorKey",
    "AccessKey",
    "HasKeyboardFocus",
    "IsKeyboardFocusable",
    "IsEnabled",
    "AutomationId",
    "ClassName",
    "HelpText",
    "ClickablePoint",
    "Culture",
    "IsControlElement",
    "IsContentElement",
    "LabeledBy",
    "IsPassword",
    "NativeWindowHandle",
    "ItemType",
    "IsOffscreen",
    "Orientation",
    "FrameworkId",
    "IsRequiredForForm",
    "ItemStatus",
    "IsDockPatternAvailable",
    "IsExpandCollapsePatternAvailable",
    "IsGridItemPatternAvailable",
    "IsGridPatternAvailable",
    "IsInvokePatternAvailable",
    "IsMultipleViewPatternAvailable",
    "IsRangeValuePatternAvailable",
    "IsScrollPatternAvailable",
    "IsScrollItemPatternAvailable",
    "IsSelectionItemPatternAvailable",
    "IsSelectionPatternAvailable",
    "IsTablePatternAvailable",
    "IsTableItemPatternAvailable",
    "IsTextPatternAvailable",
    "IsTogglePatternAvailable",
    "IsTransformPatternAvailable",
    "IsValuePatternAvailable",
    "IsWindowPatternAvailable",
    "ValueValue",
    "ValueIsReadOnly",
    "RangeValueValue",
    "RangeValueIsReadOnly",
    "RangeValueMinimum",
    "RangeValueMaximum",
    "RangeValueLargeChange",
    "RangeValueSmallChange",
    "ScrollHorizontalScrollPercent",
    "ScrollHorizontalViewSize",
    "ScrollVerticalScrollPercent",
    "ScrollVerticalViewSize",
    "ScrollHorizontallyScrollable",
    "ScrollVerticallyScrollable",
    "SelectionSelection",
    "SelectionCanSelectMultiple",
    "SelectionIsSelectionRequired",
    "GridRowCount",
    "GridColumnCount",
    "GridItemRow",
    "GridItemColumn",
    "GridItemRowSpan",
    "GridItemColumnSpan",
    "GridItemContainingGrid",
    "DockDockPosition",
    "ExpandCollapseExpandCollapseState",
    "MultipleViewCurrentView",
    "MultipleViewSupportedViews",
    "WindowCanMaximize",
    "WindowCanMinimize",
    "WindowWindowVisualState",
    "WindowWindowInteractionState",
    "WindowIsModal",
    "WindowIsTopmost",
    "SelectionItemIsSelected",
    "SelectionItemSelectionContainer",
    "TableRowHeaders",
    "TableColumnHeaders",
    "TableRowOrColumnMajor",
    "TableItemRowHeaderItems",
    "TableItemColumnHeaderItems",
    "ToggleToggleState",
    "TransformCanMove",
    "TransformCanResize",
    "TransformCanRotate",
    "IsLegacyIAccessiblePatternAvailable",
    "LegacyIAccessibleChildId",
    "LegacyIAccessibleName",
    "LegacyIAccessibleValue",
    "LegacyIAccessibleDescription",
    "LegacyIAccessibleRole",
    "LegacyIAccessibleState",
    "LegacyIAccessibleHelp",
    "LegacyIAccessibleKeyboardShortcut",
    "LegacyIAccessibleSelection",
    "LegacyIAccessibleDefaultAction",
    "AriaRole",
    "AriaProperties",
    "IsDataValidForForm",
    "ControllerFor",
    "DescribedBy",
    "FlowsTo",
    "ProviderDescription",
    "IsItemContainerPatternAvailable",
    "IsVirtualizedItemPatternAvailable",
    "IsSynchronizedInputPatternAvailable",
    "OptimizeForVisualContent",
    "IsObjectModelPatternAvailable",
    "AnnotationAnnotationTypeId",
    "AnnotationAnnotationTypeName",
    "AnnotationAuthor",
    "AnnotationDateTime",
    "AnnotationTarget",
    "IsAnnotationPatternAvailable",
    "IsTextPattern2Available",
    "StylesStyleId",
    "StylesStyleName",
    "StylesFillColor",
    "StylesFillPatternStyle",
    "StylesShape",
    "StylesFillPatternColor",
    "StylesExtendedProperties",
    "IsStylesPatternAvailable",
    "IsSpreadsheetPatternAvailable",
    "SpreadsheetItemFormula",
    "SpreadsheetItemAnnotationObjects",
    "SpreadsheetItemAnnotationTypes",
    "IsSpreadsheetItemPatternAvailable",
    "Transform2CanZoom",
    "IsTransformPattern2Available",
    "LiveSetting",
    "IsTextChildPatternAvailable",
    "IsDragPatternAvailable",
    "DragIsGrabbed",
    "DragDropEffect",
    "DragDropEffects",
    "IsDropTargetPatternAvailable",
    "DropTargetDropTargetEffect",
    "DropTargetDropTargetEffects",
    "DragGrabbedItems",
    "Transform2ZoomLevel",
    "Transform2ZoomMinimum",
    "Transform2ZoomMaximum",
    "FlowsFrom",
    "IsTextEditPatternAvailable",
    "IsPeripheral",
    "IsCustomNavigationPatternAvailable",
    "PositionInSet",
    "SizeOfSet",
    "Level",
    "AnnotationTypes",
    "AnnotationObjects",
    "LandmarkType",
    "LocalizedLandmarkType",
    "FullDescription",
    "FillColor",
    "OutlineColor",
    "FillType",
    "VisualEffects",
    "OutlineThickness",
    "CenterPoint",
    "Rotation",
    "Size",
    "IsSelectionPattern2Available",
    "Selection2FirstSelectedItem",
    "Selection2LastSelectedItem",
    "Selection2CurrentSelectedItem",
    "Selection2ItemCount",
    "HeadingLevel",
    "IsDialog",
];

/// The properties read of an element: those that headless NVDA and
/// Verbatim's replay were traced reading over the recordings of
/// `dialog_in_notepad`, `explorer_focus`, `switching_windows`, `mockapp_dialog`,
/// `notepad_caret`, `review_word` and `say_all_in_notepad`, the availability
/// of each pattern NVDA asked about, the runtime id and whether an element
/// has a text, which the recorder judges by (Dickson, 2026-12-05). With
/// [`RELATIONS`] and the custom properties NVDA registers, they are always
/// read. Every other property is a miss in a world, and a replay's miss is
/// what adds one here.
pub const READ: [&str; 44] = [
    "RuntimeId",
    "ProcessId",
    "ControlType",
    "Name",
    "AcceleratorKey",
    "AccessKey",
    "HasKeyboardFocus",
    "IsKeyboardFocusable",
    "IsEnabled",
    "AutomationId",
    "ClassName",
    "HelpText",
    "IsControlElement",
    "IsContentElement",
    "IsPassword",
    "NativeWindowHandle",
    "IsOffscreen",
    "FrameworkId",
    "IsRequiredForForm",
    "IsSelectionItemPatternAvailable",
    "IsTextPatternAvailable",
    "ValueIsReadOnly",
    "SelectionCanSelectMultiple",
    "GridItemRow",
    "GridItemColumn",
    "GridItemRowSpan",
    "GridItemColumnSpan",
    "ExpandCollapseExpandCollapseState",
    "SelectionItemIsSelected",
    "SelectionItemSelectionContainer",
    "TableItemRowHeaderItems",
    "TableItemColumnHeaderItems",
    "ToggleToggleState",
    "IsDataValidForForm",
    "ControllerFor",
    "DragIsGrabbed",
    "PositionInSet",
    "Level",
    "AnnotationTypes",
    "FullDescription",
    "IsSelectionPattern2Available",
    "IsDialog",
    // Read by NVDA of `mockapp_dialog`'s buttons (Claude, 2026-12-07).
    "ValueValue",
    "RangeValueValue",
];

/// The properties of [`READ`] not asked of an element that comes only in a
/// children list. The first `IsOffscreen` of the Open dialog's title bar
/// took 1.6 and 2.0 s in two probes, where NVDA never asked for it
/// (Claude, 2026-12-07; `experiments/nvda-beside-the-recorder/open-dialog/`).
pub const NOT_OF_SIBLINGS: [&str; 1] = ["IsOffscreen"];

/// Every property whose value is an element or a list of elements: what an
/// element's relations name, whose targets are read with the sender and
/// the focus (Dickson, 2026-12-03). Read with [`READ`], so that a target is
/// found from what is read. The legacy selection is a list of MSAA objects,
/// which UI Automation answers as elements.
pub const RELATIONS: [&str; 20] = [
    "LabeledBy",
    "DescribedBy",
    "FlowsTo",
    "FlowsFrom",
    "ControllerFor",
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

/// What comes cached with each event's sender: NVDA's base cache
/// (`baseCachePropertyIDs` in `source/UIAHandler/__init__.py` 61 to 74),
/// the window's handle, which NVDA asks for with it, the dialog and toggle
/// states (Dickson, 2026-12-05), and every property Verbatim's replay reads
/// of an event's sender, which a test in `verbatim-scenario-replay`'s
/// `event.rs` holds to Verbatim's table. The header's defaults are only of
/// these, so that a property never read of a sender is a miss.
pub const EVENT_CACHE: [&str; 30] = [
    "FrameworkId",
    "AutomationId",
    "ClassName",
    "ControlType",
    "ProviderDescription",
    "ProcessId",
    "IsTextPatternAvailable",
    "IsContentElement",
    "IsControlElement",
    "Name",
    "LocalizedControlType",
    "HasKeyboardFocus",
    "NativeWindowHandle",
    "IsDialog",
    "ToggleToggleState",
    // Verbatim's: its states, values and changed properties.
    "IsOffscreen",
    "IsEnabled",
    "IsKeyboardFocusable",
    "IsPassword",
    "IsRequiredForForm",
    "IsDataValidForForm",
    "IsValuePatternAvailable",
    "ValueValue",
    "ValueIsReadOnly",
    "RangeValueValue",
    "ExpandCollapseExpandCollapseState",
    "SelectionItemIsSelected",
    "HelpText",
    "FullDescription",
    "ControllerFor",
];

/// The first text attribute's id.
pub const FIRST_ATTRIBUTE: i32 = 40000;

/// Every text attribute.
pub const ATTRIBUTES: [&str; 44] = [
    "AnimationStyle",
    "BackgroundColor",
    "BulletStyle",
    "CapStyle",
    "Culture",
    "FontName",
    "FontSize",
    "FontWeight",
    "ForegroundColor",
    "HorizontalTextAlignment",
    "IndentationFirstLine",
    "IndentationLeading",
    "IndentationTrailing",
    "IsHidden",
    "IsItalic",
    "IsReadOnly",
    "IsSubscript",
    "IsSuperscript",
    "MarginBottom",
    "MarginLeading",
    "MarginTop",
    "MarginTrailing",
    "OutlineStyles",
    "OverlineColor",
    "OverlineStyle",
    "StrikethroughColor",
    "StrikethroughStyle",
    "Tabs",
    "TextFlowDirections",
    "UnderlineColor",
    "UnderlineStyle",
    "AnnotationTypes",
    "AnnotationObjects",
    "StyleName",
    "StyleId",
    "Link",
    "IsActive",
    "SelectionActiveEnd",
    "CaretPosition",
    "CaretBidiMode",
    "LineSpacing",
    "BeforeParagraphSpacing",
    "AfterParagraphSpacing",
    "SayAsInterpretAs",
];

/// The first event's id.
pub const FIRST_EVENT: i32 = 20000;

/// Every event.
pub const EVENTS: [&str; 37] = [
    "ToolTipOpened",
    "ToolTipClosed",
    "StructureChanged",
    "MenuOpened",
    "AutomationPropertyChanged",
    "AutomationFocusChanged",
    "AsyncContentLoaded",
    "MenuClosed",
    "LayoutInvalidated",
    "Invoke_Invoked",
    "SelectionItem_ElementAddedToSelection",
    "SelectionItem_ElementRemovedFromSelection",
    "SelectionItem_ElementSelected",
    "Selection_Invalidated",
    "Text_TextSelectionChanged",
    "Text_TextChanged",
    "Window_WindowOpened",
    "Window_WindowClosed",
    "MenuModeStart",
    "MenuModeEnd",
    "InputReachedTarget",
    "InputReachedOtherElement",
    "InputDiscarded",
    "SystemAlert",
    "LiveRegionChanged",
    "HostedFragmentRootsInvalidated",
    "Drag_DragStart",
    "Drag_DragCancel",
    "Drag_DragComplete",
    "DropTarget_DragEnter",
    "DropTarget_DragLeave",
    "DropTarget_Dropped",
    "TextEdit_TextChanged",
    "TextEdit_ConversionTargetChanged",
    "Changes",
    "Notification",
    "ActiveTextPositionChanged",
];

/// A property's id, by its name in [`PROPERTIES`].
#[must_use]
pub fn property_id(name: &str) -> Option<i32> {
    let index = PROPERTIES.iter().position(|listed| *listed == name)?;
    FIRST_PROPERTY.checked_add(i32::try_from(index).ok()?)
}

/// An event's id, by its name in [`EVENTS`].
#[must_use]
pub fn event_id(name: &str) -> Option<i32> {
    let index = EVENTS.iter().position(|listed| *listed == name)?;
    FIRST_EVENT.checked_add(i32::try_from(index).ok()?)
}

/// The name of an event, or its number when a newer Windows has given it.
#[must_use]
pub fn event(id: i32) -> String {
    let index = id
        .checked_sub(FIRST_EVENT)
        .and_then(|index| usize::try_from(index).ok());
    let name = index.and_then(|index| EVENTS.get(index));
    name.map_or_else(|| id.to_string(), |name| (*name).to_owned())
}

/// Which patterns these properties say the element supports.
#[must_use]
pub fn patterns(props: &BTreeMap<String, Property>) -> BTreeMap<String, bool> {
    let named = props.iter().filter_map(|(name, property)| {
        let pattern = name.strip_prefix("Is")?.strip_suffix("Available")?;
        match property.plain {
            Value::Bool(supported) => Some((pattern.replacen("Pattern", "", 1), supported)),
            Value::Empty
            | Value::I4(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Element(_)
            | Value::Elements(_)
            | Value::NotSupported
            | Value::Mixed
            | Value::Failed(_)
            | Value::Other(_) => None,
        }
    });
    named.collect()
}

/// Which views these properties put the element in.
#[must_use]
pub fn views(props: &BTreeMap<String, Property>) -> Views {
    let says = |name| {
        let property: Option<&Property> = props.get(name);
        property.is_some_and(|property| property.plain == Value::Bool(true))
    };
    Views {
        control: says("IsControlElement"),
        content: says("IsContentElement"),
    }
}

#[cfg(test)]
mod tests;
