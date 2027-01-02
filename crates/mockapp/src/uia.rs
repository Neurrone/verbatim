//! The scripted UIA provider (the scripted provider of the real-API matrix and of recordings).
//!
//! Every node in the tree gets its own COM object on demand: the root
//! (index 0, corresponding to the host window) is a [`RootProvider`], every
//! other node a [`ChildProvider`]. Both implement `IRawElementProviderSimple`
//! and `IRawElementProviderFragment`; only the root additionally implements
//! `IRawElementProviderFragmentRoot`, matching real hwnd-rooted providers and
//! keeping non-root elements from misreporting themselves as fragment roots.
//! [`props`] holds the shared, tree-reading logic both structs delegate to.
//!
//! Boundary navigation results (no parent, no next sibling, pattern not
//! supported, and so on) are expressed as `Err(windows_core::Error::empty())`,
//! which the generated COM glue turns into `S_OK` with a null out-parameter —
//! the documented UIA contract for "nothing here" — since the interface
//! types themselves cannot represent a null interface pointer safely.

mod handler;
mod props;
mod table;

use verbatim_model::Role;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderFragment, IRawElementProviderSimple, NotificationKind_ItemAdded,
    NotificationProcessing_All, UIA_ActiveTextPositionChangedEventId,
    UIA_AutomationFocusChangedEventId, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
    UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId, UIA_DragIsGrabbedPropertyId,
    UIA_DropTargetDropTargetEffectsPropertyId, UIA_EVENT_ID, UIA_EditControlTypeId,
    UIA_GroupControlTypeId, UIA_HyperlinkControlTypeId, UIA_ImageControlTypeId,
    UIA_LegacyIAccessibleDefaultActionPropertyId, UIA_ListControlTypeId, UIA_ListItemControlTypeId,
    UIA_MenuBarControlTypeId, UIA_MenuControlTypeId, UIA_MenuItemControlTypeId, UIA_NamePropertyId,
    UIA_NotificationEventId, UIA_PROPERTY_ID, UIA_PaneControlTypeId, UIA_ProgressBarControlTypeId,
    UIA_RadioButtonControlTypeId, UIA_Selection2FirstSelectedItemPropertyId,
    UIA_Selection2ItemCountPropertyId, UIA_SliderControlTypeId, UIA_SpinnerControlTypeId,
    UIA_StatusBarControlTypeId, UIA_TabControlTypeId, UIA_TabItemControlTypeId,
    UIA_Text_TextSelectionChangedEventId, UIA_TextControlTypeId, UIA_ToolBarControlTypeId,
    UIA_TreeControlTypeId, UIA_TreeItemControlTypeId, UIA_ValueValuePropertyId,
    UIA_WindowControlTypeId, UiaRaiseActiveTextPositionChangedEvent, UiaRaiseAutomationEvent,
    UiaRaiseAutomationPropertyChangedEvent, UiaRaiseNotificationEvent,
};
use windows_core::Interface;

use crate::hits::Node;
use crate::stdin::TreeCommand;
use crate::tree::SharedTree;

pub(crate) use handler::{ChildProvider, RootProvider};

/// The root's provider, as a fragment.
pub(crate) fn root_fragment(tree: SharedTree, hwnd: HWND) -> IRawElementProviderFragment {
    RootProvider {
        node: Node::of_uia(tree, 0),
        hwnd,
    }
    .into()
}

/// The property `answer-property` names, by its numeric id, and how it is
/// answered; `None` while every property is answered as usual.
static PROPERTY_ANSWER: std::sync::Mutex<Option<(i32, crate::stdin::PropertyAnswer)>> =
    std::sync::Mutex::new(None);

/// Has every provider answer `GetPropertyValue` for `property` as `answer`
/// says from now on (`answer-property`). A property of a pattern is refused, since
/// Windows asks some of them of the pattern's object, which would answer as usual.
pub(crate) fn answer_property(
    property: i32,
    answer: crate::stdin::PropertyAnswer,
) -> Result<(), String> {
    let of_a_pattern = [
        (
            UIA_ValueValuePropertyId,
            UIA_LegacyIAccessibleDefaultActionPropertyId,
        ),
        (
            UIA_DragIsGrabbedPropertyId,
            UIA_DropTargetDropTargetEffectsPropertyId,
        ),
        (
            UIA_Selection2FirstSelectedItemPropertyId,
            UIA_Selection2ItemCountPropertyId,
        ),
    ];
    if of_a_pattern
        .iter()
        .any(|(first, last)| (first.0..=last.0).contains(&property))
    {
        return Err(format!("the property {property} is a pattern's"));
    }
    *PROPERTY_ANSWER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        (answer != crate::stdin::PropertyAnswer::Usual).then_some((property, answer));
    Ok(())
}

/// The answer `answer-property` set for `property`, if it set one: the
/// call's failure, or the empty value.
fn set_property_answer(
    property: windows::Win32::UI::Accessibility::UIA_PROPERTY_ID,
) -> Option<windows::core::Result<windows::Win32::System::Variant::VARIANT>> {
    let answer = *PROPERTY_ANSWER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match answer {
        Some((named, crate::stdin::PropertyAnswer::Fail)) if named == property.0 => {
            Some(Err(windows::Win32::Foundation::E_FAIL.into()))
        }
        Some((named, crate::stdin::PropertyAnswer::Empty)) if named == property.0 => {
            Some(Ok(windows::Win32::System::Variant::VARIANT::default()))
        }
        _ => None,
    }
}

mod text;

/// Builds the root's provider, for answering `WM_GETOBJECT`.
pub(crate) fn root_provider(
    tree: SharedTree,
    hwnd: HWND,
) -> windows::core::Result<IRawElementProviderSimple> {
    root_fragment(tree, hwnd).cast()
}

/// Applies a parsed stdin [`Command`] against `tree` and raises the matching
/// UIA notification. Runs on the window thread.
pub(crate) fn apply_command(
    tree: &SharedTree,
    hwnd: HWND,
    command: TreeCommand,
) -> Result<(), String> {
    let unknown = |id: &str| format!("no node has the id {id}");
    match command {
        TreeCommand::SetDescription(..) => {
            return Err("set-description is not supported on the uia backend".into());
        }
        TreeCommand::SetName(id, text) => {
            let index = set_name(tree, &id, text).ok_or_else(|| unknown(&id))?;
            raise_property_changed(tree, hwnd, index, (UIA_NamePropertyId, None))?;
        }
        TreeCommand::SetText(id, text) => {
            let mut tree = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = tree.index_of(&id).ok_or_else(|| unknown(&id))?;
            tree.nodes[index].text = Some(text.encode_utf16().collect());
        }
        TreeCommand::SetValue(id, value) => {
            let mut tree = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = tree.index_of(&id).ok_or_else(|| unknown(&id))?;
            tree.nodes[index].value = Some(value);
        }
        TreeCommand::Unlink(id) => {
            let mut tree = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = tree.index_of(&id).ok_or_else(|| unknown(&id))?;
            for node in &mut tree.nodes {
                node.children.retain(|child| *child != index);
            }
        }
        TreeCommand::Fault(id, fault) => {
            let mut tree = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = tree.index_of(&id).ok_or_else(|| unknown(&id))?;
            tree.nodes[index].formats.fault = Some(fault);
        }
        TreeCommand::Caret(id, start, end, at_end) => {
            set_selection(tree, &id, (start, end), at_end)?;
        }
        TreeCommand::Select(id, start, end, at_end) => {
            let index = set_selection(tree, &id, (start, end), at_end)?;
            raise(tree, hwnd, index, UIA_Text_TextSelectionChangedEventId)?;
        }
        TreeCommand::Focus(id) => {
            let index = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .focus(&id)?;
            raise(tree, hwnd, index, UIA_AutomationFocusChangedEventId)?;
        }
        TreeCommand::Raise(id, number, value) => {
            let index = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .index_of(&id)
                .ok_or_else(|| unknown(&id))?;
            raise_numbered(tree, hwnd, index, (number, value.as_ref()))?;
        }
        TreeCommand::ClientIdentity => {
            return Err("client-identity is not supported on the uia backend".into());
        }
        TreeCommand::Disconnect(id, None) => tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .disconnect(&id)?,
        TreeCommand::Disconnect(id, Some(method)) => {
            let tree = tree.clone();
            crate::hits::run_in(
                method,
                Box::new(move || {
                    let gone = tree
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .disconnect(&id);
                    if let Err(why) = gone {
                        eprintln!("mockapp: {why}");
                    }
                }),
            );
        }
        TreeCommand::Loop(id, to) => tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .loop_to(&id, &to)?,
    }
    Ok(())
}

fn set_name(tree: &SharedTree, id: &str, name: Option<String>) -> Option<usize> {
    let mut guard = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let index = guard.index_of(id)?;
    guard.nodes[index].name = name;
    Some(index)
}

/// Selects from the first to the second of `selection` in node `id`'s text,
/// its caret at the end when `at_end`; the node's index.
fn set_selection(
    tree: &SharedTree,
    id: &str,
    selection: (usize, usize),
    at_end: bool,
) -> Result<usize, String> {
    let mut guard = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let index = guard
        .index_of(id)
        .ok_or_else(|| format!("no node has the id {id}"))?;
    let length = guard.nodes[index]
        .text
        .as_ref()
        .ok_or_else(|| format!("{id} has no text"))?
        .len();
    crate::tree::check_selection(selection.0, selection.1, length)?;
    guard.nodes[index].selection = selection;
    guard.nodes[index].caret_at_end = at_end;
    Ok(index)
}

/// Raises `event` on the node at `index`, its tree not locked: UI
/// Automation reads the node's properties as it raises it.
fn raise(tree: &SharedTree, hwnd: HWND, index: usize, event: UIA_EVENT_ID) -> Result<(), String> {
    let provider = simple(&props::provider_for(tree.clone(), hwnd, index))?;
    // SAFETY: `provider` is a live COM object of this thread's.
    unsafe { UiaRaiseAutomationEvent(&provider, event) }
        .map_err(|error| format!("the event could not be raised: {error}"))
}

/// Raises UI Automation's event `number` on the node at `index`, or its
/// event of a change of the property `number` to `value`: UI Automation
/// numbers its events from 20000 and its properties from 30000.
fn raise_numbered(
    tree: &SharedTree,
    hwnd: HWND,
    index: usize,
    (number, value): (i32, Option<&serde_json::Value>),
) -> Result<(), String> {
    if number >= 30_000 {
        return raise_property_changed(tree, hwnd, index, (UIA_PROPERTY_ID(number), value));
    }
    if value.is_some() {
        return Err(format!("event {number} carries no value"));
    }
    let event = UIA_EVENT_ID(number);
    let provider = simple(&props::provider_for(tree.clone(), hwnd, index))?;
    let raised = if event == UIA_NotificationEventId {
        // SAFETY: `provider` is a live COM object of this thread's.
        unsafe {
            UiaRaiseNotificationEvent(
                &provider,
                NotificationKind_ItemAdded,
                NotificationProcessing_All,
                &windows_core::BSTR::from("Raised"),
                &windows_core::BSTR::from("mockapp"),
            )
        }
    } else if event == UIA_ActiveTextPositionChangedEventId {
        // SAFETY: as above; the range is optional.
        unsafe { UiaRaiseActiveTextPositionChangedEvent(&provider, None) }
    } else {
        return raise(tree, hwnd, index, event);
    };
    raised.map_err(|error| format!("the event could not be raised: {error}"))
}

/// The simple provider of a node's fragment.
fn simple(
    fragment: &windows::Win32::UI::Accessibility::IRawElementProviderFragment,
) -> Result<IRawElementProviderSimple, String> {
    fragment
        .cast::<IRawElementProviderSimple>()
        .map_err(|error| format!("the node's provider is not a simple provider: {error}"))
}

/// Raises a change of `property` on the node at `index` with the new value
/// given it, or with none: UI Automation passes it on as it is, and fills a
/// client's cache from the provider.
fn raise_property_changed(
    tree: &SharedTree,
    hwnd: HWND,
    index: usize,
    (property, value): (UIA_PROPERTY_ID, Option<&serde_json::Value>),
) -> Result<(), String> {
    let fragment = props::provider_for(tree.clone(), hwnd, index);
    let provider = simple(&fragment)?;
    let old = props::empty_variant();
    let new = match value {
        None => props::empty_variant(),
        Some(serde_json::Value::Array(ids)) => named_elements(tree, hwnd, ids)?,
        Some(value) => props::json_variant(value)?,
    };
    // SAFETY: `provider` is a live COM object of this thread's, and the
    // values are locals'.
    unsafe { UiaRaiseAutomationPropertyChangedEvent(&provider, property, &old, &new) }
        .map_err(|error| format!("the property change could not be raised: {error}"))
}

/// The value of an element-array property: the nodes that `ids` name.
fn named_elements(
    tree: &SharedTree,
    hwnd: HWND,
    ids: &[serde_json::Value],
) -> Result<windows::Win32::System::Variant::VARIANT, String> {
    let element = |id: &serde_json::Value| {
        let index = id.as_str().and_then(|id| {
            tree.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .index_of(id)
        });
        let index = index.ok_or_else(|| format!("no node has the id {id}"))?;
        simple(&props::provider_for(tree.clone(), hwnd, index))
    };
    let elements: Vec<_> = ids.iter().map(element).collect::<Result<_, _>>()?;
    Ok(props::elements_variant(&elements))
}

/// Maps a normalized [`Role`] to the UIA control type mockapp serves for it
/// — the inverse of the readers' own mapping
/// (`verbatim_reading::values`), restricted to the
/// roles that map cleanly in both directions. A fixture author who picks
/// [`Role::Dialog`] or [`Role::PropertyPage`] gets [`Role::Window`] back on
/// read, because UIA has no distinct control type for either; that mirrors
/// UIA itself (and the readers' own forward map), not a mockapp gap.
/// [`Role::ToggleButton`] shares the Button control type with
/// [`Role::Button`] itself, matching real UIA: what distinguishes them is
/// `TogglePattern` availability ([`props::toggle_available`]).
fn role_to_control_type(role: Role) -> i32 {
    match role {
        Role::Button | Role::ToggleButton => UIA_ButtonControlTypeId.0,
        Role::CheckBox => UIA_CheckBoxControlTypeId.0,
        Role::ComboBox => UIA_ComboBoxControlTypeId.0,
        Role::EditableText => UIA_EditControlTypeId.0,
        Role::Slider => UIA_SliderControlTypeId.0,
        Role::ProgressBar => UIA_ProgressBarControlTypeId.0,
        Role::SpinButton => UIA_SpinnerControlTypeId.0,
        Role::List => UIA_ListControlTypeId.0,
        Role::ListItem => UIA_ListItemControlTypeId.0,
        Role::Menu => UIA_MenuControlTypeId.0,
        Role::MenuBar => UIA_MenuBarControlTypeId.0,
        Role::MenuItem => UIA_MenuItemControlTypeId.0,
        Role::Window | Role::Dialog | Role::PropertyPage => UIA_WindowControlTypeId.0,
        Role::StaticText => UIA_TextControlTypeId.0,
        Role::TabControl => UIA_TabControlTypeId.0,
        Role::Tab => UIA_TabItemControlTypeId.0,
        Role::Link => UIA_HyperlinkControlTypeId.0,
        Role::Graphic => UIA_ImageControlTypeId.0,
        Role::Document => UIA_DocumentControlTypeId.0,
        Role::ToolBar => UIA_ToolBarControlTypeId.0,
        Role::StatusBar => UIA_StatusBarControlTypeId.0,
        Role::Group => UIA_GroupControlTypeId.0,
        Role::RadioButton => UIA_RadioButtonControlTypeId.0,
        Role::Tree => UIA_TreeControlTypeId.0,
        Role::TreeItem => UIA_TreeItemControlTypeId.0,
        // These roles serve as an unstyled pane rather than failing to
        // answer.
        Role::Pane
        | Role::SplitButton
        | Role::DropDownButton
        | Role::MenuButton
        | Role::ScrollBar
        | Role::Table
        | Role::Row
        | Role::Cell
        | Role::ColumnHeader
        | Role::RowHeader
        | Role::Header
        | Role::HeaderItem
        | Role::DataGrid
        | Role::DataItem
        | Role::Calendar
        | Role::ToolTip
        | Role::TitleBar
        | Role::Separator
        | Role::Application
        | Role::Alert
        | Role::HotkeyField
        | Role::Thumb
        | Role::Terminal
        | Role::IpAddress
        | Role::Animation
        | Role::Clock
        | Role::DropList
        | Role::Dial
        | Role::Grip
        | Role::Indicator
        | Role::Border
        | Role::Whitespace
        | Role::Math
        | Role::Chart
        | Role::Diagram
        | Role::Column
        | Role::Character
        | Role::Sound
        | Role::TreeViewButton
        | Role::DropDownButtonGrid
        | Role::HelpBalloon
        | Role::Caret
        | Role::Cursor
        | Role::BusyIndicator
        | Role::Heading
        | Role::Paragraph
        | Role::BlockQuote
        | Role::Section
        | Role::Article
        | Role::Region
        | Role::Landmark
        | Role::Figure
        | Role::Caption
        | Role::Footnote
        | Role::Endnote
        | Role::Note
        | Role::Comment
        | Role::Suggestion
        | Role::Definition
        | Role::MarkedContent
        | Role::InsertedContent
        | Role::DeletedContent
        | Role::Page
        | Role::Footer
        | Role::Form
        | Role::Frame
        | Role::InternalFrame
        | Role::TextFrame
        | Role::EmbeddedObject
        | Role::Icon
        | Role::DesktopIcon
        | Role::ImageMap
        | Role::Canvas
        | Role::Shape
        | Role::ChartElement
        | Role::Video
        | Role::Audio
        | Role::Switch
        | Role::Label
        | Role::Box
        | Role::Panel
        | Role::Filler
        | Role::Line
        | Role::Ruler
        | Role::Viewport
        | Role::LayeredPane
        | Role::RootPane
        | Role::ScrollPane
        | Role::SplitPane
        | Role::GlassPane
        | Role::OptionPane
        | Role::DesktopPane
        | Role::DirectoryPane
        | Role::InputWindow
        | Role::EditBar
        | Role::RichEdit
        | Role::PasswordEdit
        | Role::DateEditor
        | Role::CheckMenuItem
        | Role::RadioMenuItem
        | Role::TearOffMenu
        | Role::ColorChooser
        | Role::FileChooser
        | Role::FontChooser
        | Role::TableBody
        | Role::TableFooter
        | Role::RedundantObject
        | Role::Unknown => UIA_PaneControlTypeId.0,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use windows::Win32::Foundation::S_OK;
    use windows::Win32::UI::Accessibility::{
        IDragProvider, IDropTargetProvider, IExpandCollapseProvider, IGridItemProvider,
        IGridProvider, IInvokeProvider, ILegacyIAccessibleProvider, IRangeValueProvider,
        ISelectionItemProvider, ISelectionProvider, ISelectionProvider2, ITableItemProvider,
        ITableProvider, ITextProvider2, IToggleProvider, IValueProvider, UIA_DragPatternId,
        UIA_DropTargetPatternId, UIA_E_ELEMENTNOTAVAILABLE, UIA_ExpandCollapsePatternId,
        UIA_GridItemPatternId, UIA_GridPatternId, UIA_InvokePatternId,
        UIA_LegacyIAccessiblePatternId, UIA_PATTERN_ID, UIA_RangeValuePatternId,
        UIA_SelectionItemPatternId, UIA_SelectionPattern2Id, UIA_SelectionPatternId,
        UIA_TableItemPatternId, UIA_TablePatternId, UIA_TextPattern2Id, UIA_TogglePatternId,
        UIA_ValuePatternId,
    };
    use windows::core::HRESULT;

    use super::*;
    use crate::stdin::PropertyAnswer;

    /// How a call ended; a null answer is `S_OK`.
    fn code<T>(answer: windows::core::Result<T>) -> HRESULT {
        answer.map_or_else(|error| error.code(), |_| S_OK)
    }

    /// Two calls or more on each object that a client can hold of a node, one of
    /// them, where the object has one, a call that reads nothing of the node: none
    /// fails before `disconnect`, and each does after, as on a node that is gone.
    #[test]
    #[expect(
        unsafe_code,
        clippy::multiple_unsafe_ops_per_block,
        reason = "raw COM calls on this test's own objects"
    )]
    fn every_object_held_of_a_gone_node_fails() {
        let fixture = r#"{"id": "root", "role": "window", "children": [
            {"id": "check", "role": "check_box", "value": "on", "default_action": "press",
             "states": ["collapsed", "selectable", "dragging", "multi_selectable"],
             "text": "abc", "legacy": {"state": 1, "description": "old"},
             "cell": {"grid": "grid", "row": 0, "column": 0, "row_headers": ["head"]}},
            {"id": "list", "role": "list"},
            {"id": "bar", "role": "progress_bar", "value": "3"},
            {"id": "head", "role": "static_text"},
            {"id": "grid", "role": "pane"}
        ]}"#;
        let fixture = crate::fixture::parse(fixture).expect("the fixture parses");
        let tree = Arc::new(Mutex::new(crate::tree::Tree::build(fixture)));
        let of = |id: &str, pattern: UIA_PATTERN_ID| {
            let index = tree.lock().unwrap().index_of(id).expect("a node");
            let node = simple(&props::provider_for(tree.clone(), HWND::default(), index));
            // SAFETY: a live provider.
            unsafe { node.expect("a provider").GetPatternProvider(pattern) }.expect("the pattern")
        };
        macro_rules! held {
            ($id:literal, $pattern:ident, $interface:ident) => {
                of($id, $pattern)
                    .cast::<$interface>()
                    .expect("its interface")
            };
        }
        let value = held!("check", UIA_ValuePatternId, IValueProvider);
        let toggle = held!("check", UIA_TogglePatternId, IToggleProvider);
        let expand = held!(
            "check",
            UIA_ExpandCollapsePatternId,
            IExpandCollapseProvider
        );
        let invoke = held!("check", UIA_InvokePatternId, IInvokeProvider);
        let item = held!("check", UIA_SelectionItemPatternId, ISelectionItemProvider);
        let many = held!("check", UIA_SelectionPatternId, ISelectionProvider);
        let legacy = held!(
            "check",
            UIA_LegacyIAccessiblePatternId,
            ILegacyIAccessibleProvider
        );
        let drag = held!("check", UIA_DragPatternId, IDragProvider);
        let drop = held!("check", UIA_DropTargetPatternId, IDropTargetProvider);
        let cell = held!("check", UIA_GridItemPatternId, IGridItemProvider);
        let headed = held!("check", UIA_TableItemPatternId, ITableItemProvider);
        let text = held!("check", UIA_TextPattern2Id, ITextProvider2);
        let list = held!("list", UIA_SelectionPattern2Id, ISelectionProvider2);
        let bar = held!("bar", UIA_RangeValuePatternId, IRangeValueProvider);
        let table = held!("grid", UIA_TablePatternId, ITableProvider);
        let grid = held!("grid", UIA_GridPatternId, IGridProvider);
        // SAFETY: a live provider, as below.
        let range = unsafe { text.DocumentRange() }.expect("the text's range");
        // SAFETY: live objects of this thread's own, and a local that outlives the call.
        // What they answer is left to leak.
        let calls = || unsafe {
            let mut active = windows_core::BOOL::default();
            [
                ("value", code(value.Value())),
                ("value, read-only", code(value.IsReadOnly())),
                ("toggle", code(toggle.ToggleState())),
                ("expand", code(expand.ExpandCollapseState())),
                ("expand, collapse", code(expand.Collapse())),
                ("invoke", code(invoke.Invoke())),
                ("item", code(item.IsSelected())),
                ("item, container", code(item.SelectionContainer())),
                ("many", code(many.GetSelection())),
                ("many, required", code(many.IsSelectionRequired())),
                ("legacy", code(legacy.State())),
                ("legacy, name", code(legacy.Name())),
                ("drag", code(drag.IsGrabbed())),
                ("drag, items", code(drag.GetGrabbedItems())),
                ("drop", code(drop.DropTargetEffect())),
                ("drop, effects", code(drop.DropTargetEffects())),
                ("cell", code(cell.Row())),
                ("cell, grid", code(cell.ContainingGrid())),
                ("headed", code(headed.GetRowHeaderItems())),
                ("headed, columns", code(headed.GetColumnHeaderItems())),
                ("text", code(text.GetSelection())),
                ("text, visible", code(text.GetVisibleRanges())),
                ("text, document", code(text.DocumentRange())),
                ("text, caret", code(text.GetCaretRange(&raw mut active))),
                (
                    "text, point",
                    code(
                        text.RangeFromPoint(windows::Win32::UI::Accessibility::UiaPoint::default()),
                    ),
                ),
                ("range, clone", code(range.Clone())),
                ("range, compare", code(range.Compare(&range))),
                ("range, scroll", code(range.ScrollIntoView(true))),
                ("range, add", code(range.AddToSelection())),
                ("list", code(list.ItemCount())),
                ("list, first", code(list.FirstSelectedItem())),
                ("bar", code(bar.Value())),
                ("bar, maximum", code(bar.Maximum())),
                ("table", code(table.RowOrColumnMajor())),
                ("table, headers", code(table.GetRowHeaders())),
                ("grid", code(grid.RowCount())),
                ("grid, item", code(grid.GetItem(0, 0))),
            ]
        };
        for (what, ended) in calls() {
            assert!(ended == S_OK, "{what}: {ended:?}");
        }
        for id in ["check", "list", "bar", "grid"] {
            tree.lock().unwrap().disconnect(id).expect("it goes");
        }
        for (what, ended) in calls() {
            assert_eq!(ended.0, UIA_E_ELEMENTNOTAVAILABLE.cast_signed(), "{what}");
        }
    }

    /// The toggle state is a pattern's; the name is the element's.
    #[test]
    fn a_patterns_property_is_not_answered_for() {
        assert!(answer_property(30086, PropertyAnswer::Fail).is_err());
        assert_eq!(answer_property(30005, PropertyAnswer::Usual), Ok(()));
    }
}
