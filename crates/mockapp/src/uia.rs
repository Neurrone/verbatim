//! The scripted UIA provider (the scripted provider of the real-API matrix and of recordings, `docs/design/rewrite/design.md`, "Three kinds of test").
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

use verbatim_model::Role;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderFragment, IRawElementProviderSimple, UIA_ButtonControlTypeId,
    UIA_CheckBoxControlTypeId, UIA_ComboBoxControlTypeId, UIA_EditControlTypeId,
    UIA_GroupControlTypeId, UIA_HyperlinkControlTypeId, UIA_ListControlTypeId,
    UIA_ListItemControlTypeId, UIA_MenuBarControlTypeId, UIA_MenuControlTypeId,
    UIA_MenuItemControlTypeId, UIA_NamePropertyId, UIA_PROPERTY_ID, UIA_PaneControlTypeId,
    UIA_ProgressBarControlTypeId, UIA_RadioButtonControlTypeId, UIA_SliderControlTypeId,
    UIA_SpinnerControlTypeId, UIA_StatusBarControlTypeId, UIA_TabControlTypeId,
    UIA_TabItemControlTypeId, UIA_TextControlTypeId, UIA_ToolBarControlTypeId,
    UIA_TreeControlTypeId, UIA_TreeItemControlTypeId, UIA_WindowControlTypeId,
    UiaRaiseAutomationPropertyChangedEvent,
};
use windows_core::Interface;

use crate::stdin::TreeCommand;
use crate::tree::SharedTree;

pub(crate) use handler::{ChildProvider, CountingRootProvider, RootProvider};

/// Whether the root's provider counts client registrations
/// (`--count-registrations`): it then also implements
/// `IRawElementProviderAdviseEvents`, which changes the calls UIA makes as
/// clients register, so only the tests that count registrations ask for it.
static COUNT_REGISTRATIONS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Has the root's provider count client registrations from now on.
pub(crate) fn count_registrations() {
    COUNT_REGISTRATIONS.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The root's provider, as a fragment: a [`RootProvider`], or a
/// [`CountingRootProvider`] around one when registrations are counted.
pub(crate) fn root_fragment(tree: SharedTree, hwnd: HWND) -> IRawElementProviderFragment {
    let root = windows_core::ComObject::new(RootProvider {
        tree,
        hwnd,
        index: 0,
    });
    if !COUNT_REGISTRATIONS.load(std::sync::atomic::Ordering::Relaxed) {
        return root.to_interface();
    }
    CountingRootProvider::around(&root)
}

/// The property `answer-property` names, by its numeric id, and how it is
/// answered; `None` while every property is answered as usual.
static PROPERTY_ANSWER: std::sync::Mutex<Option<(i32, crate::stdin::PropertyAnswer)>> =
    std::sync::Mutex::new(None);

/// Has every provider answer `GetPropertyValue` for `property` as `answer`
/// says from now on (`answer-property`).
pub(crate) fn answer_property(property: i32, answer: crate::stdin::PropertyAnswer) {
    *PROPERTY_ANSWER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        (answer != crate::stdin::PropertyAnswer::Usual).then_some((property, answer));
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
        TreeCommand::SetName(id, text) => {
            let index = set_name(tree, &id, text).ok_or_else(|| unknown(&id))?;
            raise_property_changed(tree, hwnd, index, UIA_NamePropertyId)?;
        }
        TreeCommand::Caret(id, start, end, at_end) => {
            let mut guard = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = guard.index_of(&id).ok_or_else(|| unknown(&id))?;
            let length = guard.nodes[index]
                .text
                .as_ref()
                .ok_or_else(|| format!("{id} has no text"))?
                .len();
            crate::tree::check_selection(start, end, length)?;
            guard.nodes[index].selection = (start, end);
            guard.nodes[index].caret_at_end = at_end;
        }
        TreeCommand::ClientIdentity => {
            return Err("client-identity is not supported on the uia backend".into());
        }
        TreeCommand::Disconnect(id) => tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .disconnect(&id)?,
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

/// The simple provider of a node's fragment.
fn simple(
    fragment: &windows::Win32::UI::Accessibility::IRawElementProviderFragment,
) -> Result<IRawElementProviderSimple, String> {
    fragment
        .cast::<IRawElementProviderSimple>()
        .map_err(|error| format!("the node's provider is not a simple provider: {error}"))
}

fn raise_property_changed(
    tree: &SharedTree,
    hwnd: HWND,
    index: usize,
    property: UIA_PROPERTY_ID,
) -> Result<(), String> {
    let fragment = props::provider_for(tree.clone(), hwnd, index);
    let provider = simple(&fragment)?;
    let old = props::empty_variant();
    let new = props::empty_variant();
    // SAFETY: `provider` is a live COM object for the just-updated node; UIA
    // re-reads the current value via `GetPropertyValue` rather than trusting
    // the old/new payload, so empty placeholders are sufficient here.
    unsafe { UiaRaiseAutomationPropertyChangedEvent(&provider, property, &old, &new) }
        .map_err(|error| format!("the property change could not be raised: {error}"))
}

/// Maps a normalized [`Role`] to the UIA control type mockapp serves for it
/// — the inverse of `verbatim_uia::map::role_from_control_type` (further
/// refined by `verbatim_uia::map::refine_button_role`), restricted to the
/// roles that map cleanly in both directions. A fixture author who picks
/// [`Role::Dialog`] or [`Role::PropertyPage`] gets [`Role::Window`] back on
/// read, because UIA has no distinct control type for either; that mirrors
/// UIA itself (and `verbatim_uia`'s own forward map), not a mockapp gap.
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
        | Role::Graphic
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
        | Role::Document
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
        | Role::Unknown => UIA_PaneControlTypeId.0,
    }
}

/// Shared, tree-reading logic used by both [`RootProvider`] and
/// [`ChildProvider`]. Kept free of the `#[implement]` macro's generated glue
/// so it reads (and lints) like ordinary code.
mod props {
    use std::mem::ManuallyDrop;

    use verbatim_model::State;
    use windows::Win32::Foundation::{HWND, VARIANT_FALSE, VARIANT_TRUE};
    use windows::Win32::System::Com::SAFEARRAY;
    use windows::Win32::System::Ole::{
        SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement,
    };
    use windows::Win32::System::Variant::{
        VARENUM, VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_ARRAY, VT_BOOL, VT_BSTR, VT_I4,
        VT_UNKNOWN,
    };
    use windows::Win32::UI::Accessibility::{
        ExpandCollapseState, ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded,
        IRawElementProviderFragment, IRawElementProviderSimple, NavigateDirection,
        NavigateDirection_FirstChild, NavigateDirection_LastChild, NavigateDirection_NextSibling,
        NavigateDirection_Parent, NavigateDirection_PreviousSibling, ToggleState,
        ToggleState_Indeterminate, ToggleState_On, UIA_AccessKeyPropertyId,
        UIA_ClassNamePropertyId, UIA_ControlTypePropertyId, UIA_ControllerForPropertyId,
        UIA_E_ELEMENTNOTAVAILABLE, UIA_ExpandCollapseExpandCollapseStatePropertyId,
        UIA_FullDescriptionPropertyId, UIA_GridItemColumnPropertyId, UIA_GridItemRowPropertyId,
        UIA_HasKeyboardFocusPropertyId, UIA_HelpTextPropertyId, UIA_IsContentElementPropertyId,
        UIA_IsEnabledPropertyId, UIA_IsExpandCollapsePatternAvailablePropertyId,
        UIA_IsGridItemPatternAvailablePropertyId, UIA_IsKeyboardFocusablePropertyId,
        UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId,
        UIA_IsSelectionItemPatternAvailablePropertyId, UIA_IsTogglePatternAvailablePropertyId,
        UIA_LevelPropertyId, UIA_NamePropertyId, UIA_NativeWindowHandlePropertyId, UIA_PROPERTY_ID,
        UIA_PositionInSetPropertyId, UIA_ProcessIdPropertyId,
        UIA_SelectionItemIsSelectedPropertyId, UIA_SizeOfSetPropertyId,
        UIA_ToggleToggleStatePropertyId, UIA_ValueValuePropertyId, UiaAppendRuntimeId,
        UiaHostProviderFromHwnd,
    };
    use windows::core::{BSTR, Interface, Result as WinResult};
    use windows_core::Error;

    use super::{ChildProvider, role_to_control_type};
    use crate::tree::SharedTree;

    /// Builds the provider for `index`: the root gets a [`RootProvider`],
    /// every other node a [`ChildProvider`].
    pub(super) fn provider_for(
        tree: SharedTree,
        hwnd: HWND,
        index: usize,
    ) -> IRawElementProviderFragment {
        if index == 0 {
            super::root_fragment(tree, hwnd)
        } else {
            ChildProvider { tree, hwnd, index }.into()
        }
    }

    pub(super) fn empty_variant() -> VARIANT {
        VARIANT::default()
    }

    fn i32_variant(value: i32) -> VARIANT {
        VARIANT {
            Anonymous: VARIANT_0 {
                Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                    vt: VT_I4,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: VARIANT_0_0_0 { lVal: value },
                }),
            },
        }
    }

    fn bool_variant(value: bool) -> VARIANT {
        VARIANT {
            Anonymous: VARIANT_0 {
                Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                    vt: VT_BOOL,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: VARIANT_0_0_0 {
                        boolVal: if value { VARIANT_TRUE } else { VARIANT_FALSE },
                    },
                }),
            },
        }
    }

    /// A vector of `vt` elements holding `elements`, null when it cannot be
    /// created or an element cannot be put, in which case the array is
    /// destroyed rather than leaked or answered partly filled.
    ///
    /// # Safety
    ///
    /// Each pointer must be what `SafeArrayPutElement` takes for `vt`: an
    /// interface pointer for `VT_UNKNOWN`, or a pointer to the value for a
    /// value type; it is copied (or its interface referenced) by the call.
    pub(super) unsafe fn filled_vector(
        vt: VARENUM,
        elements: &[*const std::ffi::c_void],
    ) -> *mut SAFEARRAY {
        let Ok(count) = u32::try_from(elements.len()) else {
            return std::ptr::null_mut();
        };
        // SAFETY: creates a new vector, owned here until returned.
        let array = unsafe { SafeArrayCreateVector(vt, 0, count) };
        if array.is_null() {
            return array;
        }
        for (index, &element) in (0i32..).zip(elements) {
            // SAFETY: `index` is within the vector's bounds, and `element`
            // is what the call takes for `vt` (the caller's guarantee).
            let put = unsafe { SafeArrayPutElement(array, &raw const index, element) };
            if put.is_err() {
                // SAFETY: the array was created above and is not returned.
                let _ = unsafe { SafeArrayDestroy(array) };
                return std::ptr::null_mut();
            }
        }
        array
    }

    /// A one-element array of `element`, as UIA reads an element-array
    /// property such as `ControllerFor`.
    fn element_array_variant(element: &IRawElementProviderSimple) -> VARIANT {
        // SAFETY: the provider's interface pointer, for a `VT_UNKNOWN`
        // vector; `SafeArrayPutElement` takes its own reference to it.
        let array = unsafe { filled_vector(VT_UNKNOWN, &[element.as_raw().cast_const()]) };
        if array.is_null() {
            return empty_variant();
        }
        // The returned VARIANT owns the array.
        VARIANT {
            Anonymous: VARIANT_0 {
                Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                    vt: VARENUM(VT_ARRAY.0 | VT_UNKNOWN.0),
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: VARIANT_0_0_0 { parray: array },
                }),
            },
        }
    }

    fn bstr_variant(text: &str) -> VARIANT {
        VARIANT {
            Anonymous: VARIANT_0 {
                Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                    vt: VT_BSTR,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: VARIANT_0_0_0 {
                        bstrVal: ManuallyDrop::new(BSTR::from(text)),
                    },
                }),
            },
        }
    }

    /// Whether `role` reports `TogglePattern` availability. Gated on role
    /// alone (rather than current state) so an unchecked box still reports
    /// availability, matching real toggle-capable controls. A toggle button
    /// is toggle-capable by role too, same as a check box or radio button.
    pub(super) fn toggle_available(role: verbatim_model::Role) -> bool {
        matches!(
            role,
            verbatim_model::Role::CheckBox
                | verbatim_model::Role::RadioButton
                | verbatim_model::Role::ToggleButton
        )
    }

    /// Whether `states` reports `ExpandCollapsePattern` availability. Driven
    /// by the fixture's own `expanded`/`collapsed` states, since (unlike
    /// toggle) there is no single expand-capable role in the vocabulary.
    pub(super) fn expand_available(states: verbatim_model::StateSet) -> bool {
        states.contains(State::Expanded) || states.contains(State::Collapsed)
    }

    /// Whether `states` reports `SelectionItemPattern` availability. Driven
    /// by the fixture's `selectable` (or already-`selected`) states, like
    /// [`expand_available`].
    pub(super) fn selection_available(states: verbatim_model::StateSet) -> bool {
        states.contains(State::Selectable) || states.contains(State::Selected)
    }

    /// Whether `role` also serves `SelectionPattern2`: a list does, and a
    /// tab control does not, as a provider without the newer pattern.
    pub(super) fn selection2_container(role: verbatim_model::Role) -> bool {
        role == verbatim_model::Role::List
    }

    /// Whether `role` serves the `SelectionPattern`: a list or a tab
    /// control, as real ones do, and a combo box, whose selected item is
    /// its value when it has no `Value` pattern.
    pub(super) fn selection_container(role: verbatim_model::Role) -> bool {
        matches!(
            role,
            verbatim_model::Role::List
                | verbatim_model::Role::TabControl
                | verbatim_model::Role::ComboBox
        )
    }

    /// The children of `index` in the `selected` state, as a `VT_UNKNOWN`
    /// array of their providers, which the caller owns.
    pub(super) fn selected_children(tree: &SharedTree, hwnd: HWND, index: usize) -> *mut SAFEARRAY {
        let providers: Vec<IRawElementProviderSimple> = selected_indices(tree, index)
            .into_iter()
            .filter_map(|child| child_provider(tree, hwnd, child))
            .collect();
        provider_array(&providers)
    }

    /// The tree indices of the children of `index` in the `selected` state,
    /// in order.
    pub(super) fn selected_indices(tree: &SharedTree, index: usize) -> Vec<usize> {
        let guard = tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.nodes[index]
            .children
            .iter()
            .copied()
            .filter(|&child| guard.nodes[child].states.contains(State::Selected))
            .collect()
    }

    /// The provider of the node at `child`.
    pub(super) fn child_provider(
        tree: &SharedTree,
        hwnd: HWND,
        child: usize,
    ) -> Option<IRawElementProviderSimple> {
        provider_for(tree.clone(), hwnd, child).cast().ok()
    }

    /// A `VT_UNKNOWN` vector of `providers`, or null when it cannot be
    /// built. `SafeArrayPutElement` takes its own reference to each.
    fn provider_array(providers: &[IRawElementProviderSimple]) -> *mut SAFEARRAY {
        let elements: Vec<_> = providers
            .iter()
            .map(|provider| provider.as_raw().cast_const())
            .collect();
        // SAFETY: the providers' interface pointers, for a `VT_UNKNOWN`
        // vector; they stay alive across the call.
        unsafe { filled_vector(VT_UNKNOWN, &elements) }
    }

    pub(super) fn get_property_value(
        tree: &SharedTree,
        hwnd: HWND,
        index: usize,
        property_id: UIA_PROPERTY_ID,
    ) -> VARIANT {
        let id = property_id.0;
        let guard = tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let node = &guard.nodes[index];
        if id == UIA_NamePropertyId.0 {
            node.name
                .as_deref()
                .map_or_else(empty_variant, bstr_variant)
        } else if id == UIA_ClassNamePropertyId.0 {
            node.class_name
                .as_deref()
                .map_or_else(empty_variant, bstr_variant)
        } else if id == UIA_ControlTypePropertyId.0 {
            i32_variant(role_to_control_type(node.role))
        } else if id == UIA_ValueValuePropertyId.0 {
            node.value
                .as_deref()
                .map_or_else(empty_variant, bstr_variant)
        } else if id == UIA_ProcessIdPropertyId.0 {
            i32_variant(i32::try_from(std::process::id()).unwrap_or(0))
        } else if id == UIA_NativeWindowHandlePropertyId.0 {
            if index == 0 {
                i32_variant(i32::try_from(hwnd.0 as isize).unwrap_or(0))
            } else {
                i32_variant(0)
            }
        } else if id == UIA_IsEnabledPropertyId.0 {
            bool_variant(!node.states.contains(State::Disabled))
        } else if id == UIA_HasKeyboardFocusPropertyId.0 {
            bool_variant(node.states.contains(State::Focused))
        } else if id == UIA_IsKeyboardFocusablePropertyId.0 {
            bool_variant(node.states.contains(State::Focusable))
        } else if id == UIA_IsOffscreenPropertyId.0 {
            bool_variant(node.states.contains(State::Offscreen))
        } else if id == UIA_IsPasswordPropertyId.0 {
            bool_variant(node.states.contains(State::Protected))
        } else if id == UIA_IsTogglePatternAvailablePropertyId.0 {
            bool_variant(toggle_available(node.role))
        } else if id == UIA_ToggleToggleStatePropertyId.0 {
            i32_variant(toggle_state_value(node.states).0)
        } else if id == UIA_IsExpandCollapsePatternAvailablePropertyId.0 {
            bool_variant(expand_available(node.states))
        } else if id == UIA_ExpandCollapseExpandCollapseStatePropertyId.0 {
            i32_variant(expand_collapse_state_value(node.states).0)
        } else if id == UIA_IsSelectionItemPatternAvailablePropertyId.0 {
            bool_variant(selection_available(node.states))
        } else if id == UIA_SelectionItemIsSelectedPropertyId.0 {
            bool_variant(node.states.contains(State::Selected))
        } else if id == UIA_IsGridItemPatternAvailablePropertyId.0 {
            bool_variant(node.cell.is_some())
        } else if id == UIA_GridItemRowPropertyId.0 {
            node.cell.map_or_else(empty_variant, |cell| {
                i32_variant(i32::try_from(cell.row).unwrap_or(0))
            })
        } else if id == UIA_GridItemColumnPropertyId.0 {
            node.cell.map_or_else(empty_variant, |cell| {
                i32_variant(i32::try_from(cell.column).unwrap_or(0))
            })
        } else if id == UIA_FullDescriptionPropertyId.0 || id == UIA_HelpTextPropertyId.0 {
            node.description
                .as_deref()
                .map_or_else(empty_variant, bstr_variant)
        } else if id == windows::Win32::UI::Accessibility::UIA_AutomationIdPropertyId.0 {
            node.automation_id
                .as_deref()
                .map_or_else(empty_variant, bstr_variant)
        } else if id == UIA_AccessKeyPropertyId.0 {
            node.keyboard_shortcut
                .as_deref()
                .map_or_else(empty_variant, bstr_variant)
        } else if id == UIA_PositionInSetPropertyId.0 {
            one_based_variant(node.position_in_set)
        } else if id == UIA_SizeOfSetPropertyId.0 {
            one_based_variant(node.set_size)
        } else if id == UIA_LevelPropertyId.0 {
            one_based_variant(node.level)
        } else if id == UIA_ControllerForPropertyId.0 {
            node.controller_for
                .and_then(|controlled| {
                    provider_for(std::sync::Arc::clone(tree), hwnd, controlled)
                        .cast::<IRawElementProviderSimple>()
                        .ok()
                })
                .map_or_else(empty_variant, |element| element_array_variant(&element))
        } else if id == UIA_IsContentElementPropertyId.0 && !node.content {
            // Left to UIA's default, content, unless the fixture says not.
            bool_variant(false)
        } else {
            empty_variant()
        }
    }

    /// A one-based integer detail (`PositionInSet`, `SizeOfSet`, `Level`) as
    /// a `VT_I4` variant. `None` answers an empty variant, which UIA turns
    /// into the property's zero default on the client side — exactly the
    /// "not reported" convention `verbatim-uia`'s mapping treats as absent.
    fn one_based_variant(value: Option<u32>) -> VARIANT {
        value.map_or_else(empty_variant, |value| {
            i32_variant(i32::try_from(value).unwrap_or(0))
        })
    }

    /// The `ToggleState` for `states`, independent of whether the pattern is
    /// actually available — callers gate on [`toggle_available`] separately.
    /// Both `Checked` and `Pressed` (a toggle button's pressed state) serve
    /// `ToggleState_On`: a fixture author writes whichever of the two
    /// matches the node's role, and this is the single UIA-side value both
    /// collapse to, same as real UIA.
    pub(super) fn toggle_state_value(states: verbatim_model::StateSet) -> ToggleState {
        if states.contains(State::Checked) || states.contains(State::Pressed) {
            ToggleState_On
        } else if states.contains(State::Mixed) {
            ToggleState_Indeterminate
        } else {
            ToggleState(0)
        }
    }

    /// The `ExpandCollapseState` for `states`, independent of whether the
    /// pattern is actually available — callers gate on [`expand_available`]
    /// separately.
    pub(super) fn expand_collapse_state_value(
        states: verbatim_model::StateSet,
    ) -> ExpandCollapseState {
        if states.contains(State::Expanded) {
            ExpandCollapseState_Expanded
        } else if states.contains(State::Collapsed) {
            ExpandCollapseState_Collapsed
        } else {
            ExpandCollapseState(0)
        }
    }

    pub(super) fn host_raw_element_provider(
        hwnd: HWND,
        index: usize,
    ) -> WinResult<IRawElementProviderSimple> {
        if index == 0 {
            // SAFETY: `hwnd` is the mockapp window's own handle, live for the
            // process's lifetime.
            unsafe { UiaHostProviderFromHwnd(hwnd) }
        } else {
            Err(Error::empty())
        }
    }

    pub(super) fn navigate(
        tree: &SharedTree,
        hwnd: HWND,
        index: usize,
        direction: NavigateDirection,
    ) -> WinResult<IRawElementProviderFragment> {
        let target = {
            let guard = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if direction == NavigateDirection_Parent {
                guard.nodes[index].parent
            } else if direction == NavigateDirection_FirstChild {
                guard.nodes[index].children.first().copied()
            } else if direction == NavigateDirection_LastChild {
                guard.nodes[index].children.last().copied()
            } else if direction == NavigateDirection_NextSibling {
                guard.sibling(index, 1)
            } else if direction == NavigateDirection_PreviousSibling {
                guard.sibling(index, -1)
            } else {
                None
            }
        };
        target
            .map(|target_index| provider_for(tree.clone(), hwnd, target_index))
            .ok_or_else(Error::empty)
    }

    /// Fails as UIA's element-not-available error when node `index` has
    /// died (`disconnect`), as every call on a gone element does.
    pub(super) fn alive(tree: &SharedTree, index: usize) -> WinResult<()> {
        let dead = tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .nodes[index]
            .dead;
        if dead {
            return Err(Error::from(windows::core::HRESULT(
                UIA_E_ELEMENTNOTAVAILABLE.cast_signed(),
            )));
        }
        Ok(())
    }

    /// The node's runtime id, made from its index, which no other node
    /// has.
    pub(super) fn get_runtime_id(index: usize) -> WinResult<*mut SAFEARRAY> {
        if index == 0 {
            // The hwnd-rooted element derives its runtime id from the window
            // handle automatically; returning null is the documented UIA
            // contract for that case.
            return Ok(std::ptr::null_mut());
        }
        let marker = i32::try_from(UiaAppendRuntimeId).unwrap_or(0);
        let unique = i32::try_from(index).unwrap_or(0);
        let elements = [(&raw const marker).cast(), (&raw const unique).cast()];
        // SAFETY: pointers to two live `i32`s, for a `VT_I4` vector;
        // ownership of the array passes to the caller, matching
        // `GetRuntimeId`'s documented contract.
        let array = unsafe { filled_vector(VT_I4, &elements) };
        if array.is_null() {
            return Err(Error::empty());
        }
        Ok(array)
    }

    pub(super) fn get_focus(
        tree: &SharedTree,
        hwnd: HWND,
    ) -> WinResult<IRawElementProviderFragment> {
        let focused = tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .focused;
        focused
            .map(|index| provider_for(tree.clone(), hwnd, index))
            .ok_or_else(Error::empty)
    }
}

/// The `#[implement]`-generated COM objects live in their own module so the
/// module-level allow covers the macro's generated glue, matching the
/// pattern `verbatim-uia`'s `focus` and `events` modules use.
mod handler {
    #![allow(
        clippy::inline_always,
        clippy::ref_as_ptr,
        clippy::used_underscore_binding
    )]

    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::SAFEARRAY;
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        IExpandCollapseProvider, IExpandCollapseProvider_Impl, IGridItemProvider,
        IGridItemProvider_Impl, IInvokeProvider, IInvokeProvider_Impl, ILegacyIAccessibleProvider,
        ILegacyIAccessibleProvider_Impl, IRawElementProviderAdviseEvents,
        IRawElementProviderAdviseEvents_Impl, IRawElementProviderFragment,
        IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
        IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple,
        IRawElementProviderSimple_Impl, ISelectionItemProvider, ISelectionItemProvider_Impl,
        ISelectionProvider, ISelectionProvider_Impl, ISelectionProvider2, ISelectionProvider2_Impl,
        IToggleProvider, IToggleProvider_Impl, NavigateDirection, ProviderOptions,
        ProviderOptions_ServerSideProvider, ProviderOptions_UseComThreading, UIA_EVENT_ID,
        UIA_ExpandCollapsePatternId, UIA_GridItemPatternId, UIA_InvokePatternId,
        UIA_LegacyIAccessiblePatternId, UIA_PATTERN_ID, UIA_PROPERTY_ID,
        UIA_SelectionItemPatternId, UIA_SelectionPattern2Id, UIA_SelectionPatternId,
        UIA_TextPattern2Id, UIA_TextPatternId, UIA_TogglePatternId, UIA_ValuePatternId, UiaRect,
    };
    use windows::core::Result as WinResult;
    use windows_core::{Error, IUnknown, Interface, implement};

    use super::{props, text};
    use crate::hits;
    use crate::tree::SharedTree;

    /// The provider for the root node (index 0), which also answers as the
    /// fragment root — the only node that does, matching real hwnd-rooted
    /// providers.
    #[implement(
        IRawElementProviderSimple,
        IRawElementProviderFragment,
        IRawElementProviderFragmentRoot,
        Agile = false
    )]
    pub(crate) struct RootProvider {
        pub(crate) tree: SharedTree,
        pub(crate) hwnd: HWND,
        pub(crate) index: usize,
    }

    /// The root's provider when client registrations are counted
    /// (`--count-registrations`): a [`RootProvider`] it answers every call
    /// through, which as the fragment root is also told of every client
    /// registration for an event in its fragment, and of its removal
    /// (`IRawElementProviderAdviseEvents`), and counts them
    /// ([`hits::advise`]), for the tests that check a client removed its
    /// handlers.
    #[implement(
        IRawElementProviderSimple,
        IRawElementProviderFragment,
        IRawElementProviderFragmentRoot,
        IRawElementProviderAdviseEvents,
        Agile = false
    )]
    pub(crate) struct CountingRootProvider {
        simple: IRawElementProviderSimple,
        fragment: IRawElementProviderFragment,
        root: IRawElementProviderFragmentRoot,
    }

    impl CountingRootProvider {
        /// A counting provider answering through `root`, a
        /// [`RootProvider`].
        pub(crate) fn around(
            root: &windows_core::ComObject<RootProvider>,
        ) -> IRawElementProviderFragment {
            Self {
                simple: root.to_interface(),
                fragment: root.to_interface(),
                root: root.to_interface(),
            }
            .into()
        }
    }

    impl IRawElementProviderSimple_Impl for CountingRootProvider_Impl {
        fn ProviderOptions(&self) -> WinResult<ProviderOptions> {
            // SAFETY: an in-process call on a live provider of this process.
            unsafe { self.simple.ProviderOptions() }
        }
        fn GetPatternProvider(&self, pattern_id: UIA_PATTERN_ID) -> WinResult<IUnknown> {
            // SAFETY: as above.
            unsafe { self.simple.GetPatternProvider(pattern_id) }
        }
        fn GetPropertyValue(&self, property_id: UIA_PROPERTY_ID) -> WinResult<VARIANT> {
            // SAFETY: as above.
            unsafe { self.simple.GetPropertyValue(property_id) }
        }
        fn HostRawElementProvider(&self) -> WinResult<IRawElementProviderSimple> {
            // SAFETY: as above.
            unsafe { self.simple.HostRawElementProvider() }
        }
    }

    impl IRawElementProviderFragment_Impl for CountingRootProvider_Impl {
        fn Navigate(&self, direction: NavigateDirection) -> WinResult<IRawElementProviderFragment> {
            // SAFETY: as above.
            unsafe { self.fragment.Navigate(direction) }
        }
        fn GetRuntimeId(&self) -> WinResult<*mut SAFEARRAY> {
            // SAFETY: as above.
            unsafe { self.fragment.GetRuntimeId() }
        }
        fn BoundingRectangle(&self) -> WinResult<UiaRect> {
            // SAFETY: as above.
            unsafe { self.fragment.BoundingRectangle() }
        }
        fn GetEmbeddedFragmentRoots(&self) -> WinResult<*mut SAFEARRAY> {
            // SAFETY: as above.
            unsafe { self.fragment.GetEmbeddedFragmentRoots() }
        }
        fn SetFocus(&self) -> WinResult<()> {
            // SAFETY: as above.
            unsafe { self.fragment.SetFocus() }
        }
        fn FragmentRoot(&self) -> WinResult<IRawElementProviderFragmentRoot> {
            // SAFETY: as above.
            unsafe { self.fragment.FragmentRoot() }
        }
    }

    impl IRawElementProviderFragmentRoot_Impl for CountingRootProvider_Impl {
        fn ElementProviderFromPoint(
            &self,
            x: f64,
            y: f64,
        ) -> WinResult<IRawElementProviderFragment> {
            // SAFETY: as above.
            unsafe { self.root.ElementProviderFromPoint(x, y) }
        }
        fn GetFocus(&self) -> WinResult<IRawElementProviderFragment> {
            // SAFETY: as above.
            unsafe { self.root.GetFocus() }
        }
    }

    /// The provider for every non-root node.
    #[implement(IRawElementProviderSimple, IRawElementProviderFragment, Agile = false)]
    pub(crate) struct ChildProvider {
        pub(crate) tree: SharedTree,
        pub(crate) hwnd: HWND,
        pub(crate) index: usize,
    }

    impl IRawElementProviderSimple_Impl for RootProvider_Impl {
        fn ProviderOptions(&self) -> WinResult<ProviderOptions> {
            hits::hit(hits::Method::ProviderOptions);
            Ok(provider_options())
        }
        fn GetPatternProvider(&self, pattern_id: UIA_PATTERN_ID) -> WinResult<IUnknown> {
            hits::hit(hits::Method::GetPatternProvider);
            get_pattern_provider(&self.tree, self.hwnd, self.index, pattern_id)
        }
        fn GetPropertyValue(&self, property_id: UIA_PROPERTY_ID) -> WinResult<VARIANT> {
            hits::hit(hits::Method::GetPropertyValue);
            if let Some(answer) = super::set_property_answer(property_id) {
                return answer;
            }
            Ok(props::get_property_value(
                &self.tree,
                self.hwnd,
                self.index,
                property_id,
            ))
        }
        fn HostRawElementProvider(&self) -> WinResult<IRawElementProviderSimple> {
            hits::hit(hits::Method::HostRawElementProvider);
            props::host_raw_element_provider(self.hwnd, self.index)
        }
    }

    impl IRawElementProviderFragment_Impl for RootProvider_Impl {
        fn Navigate(&self, direction: NavigateDirection) -> WinResult<IRawElementProviderFragment> {
            hits::hit(hits::Method::Navigate);
            props::navigate(&self.tree, self.hwnd, self.index, direction)
        }
        fn GetRuntimeId(&self) -> WinResult<*mut SAFEARRAY> {
            hits::hit(hits::Method::GetRuntimeId);
            props::get_runtime_id(self.index)
        }
        fn BoundingRectangle(&self) -> WinResult<UiaRect> {
            hits::hit(hits::Method::BoundingRectangle);
            Ok(bounding_rectangle())
        }
        fn GetEmbeddedFragmentRoots(&self) -> WinResult<*mut SAFEARRAY> {
            hits::hit(hits::Method::GetEmbeddedFragmentRoots);
            Ok(std::ptr::null_mut())
        }
        fn SetFocus(&self) -> WinResult<()> {
            hits::hit(hits::Method::SetFocus);
            Ok(())
        }
        fn FragmentRoot(&self) -> WinResult<IRawElementProviderFragmentRoot> {
            hits::hit(hits::Method::FragmentRoot);
            super::root_fragment(self.tree.clone(), self.hwnd).cast()
        }
    }

    impl IRawElementProviderFragmentRoot_Impl for RootProvider_Impl {
        fn ElementProviderFromPoint(
            &self,
            _x: f64,
            _y: f64,
        ) -> WinResult<IRawElementProviderFragment> {
            hits::hit(hits::Method::ElementProviderFromPoint);
            // Bounding rectangles are always zero (mockapp never shows real
            // control layout), so point-based hit testing has nothing
            // meaningful to answer.
            Err(Error::empty())
        }
        fn GetFocus(&self) -> WinResult<IRawElementProviderFragment> {
            hits::hit(hits::Method::GetFocus);
            props::get_focus(&self.tree, self.hwnd)
        }
    }

    impl IRawElementProviderAdviseEvents_Impl for CountingRootProvider_Impl {
        fn AdviseEventAdded(
            &self,
            event_id: UIA_EVENT_ID,
            _property_ids: *const SAFEARRAY,
        ) -> WinResult<()> {
            hits::advise(event_id.0, true);
            Ok(())
        }
        fn AdviseEventRemoved(
            &self,
            event_id: UIA_EVENT_ID,
            _property_ids: *const SAFEARRAY,
        ) -> WinResult<()> {
            hits::advise(event_id.0, false);
            Ok(())
        }
    }

    impl IRawElementProviderSimple_Impl for ChildProvider_Impl {
        fn ProviderOptions(&self) -> WinResult<ProviderOptions> {
            hits::hit(hits::Method::ProviderOptions);
            props::alive(&self.tree, self.index)?;
            Ok(provider_options())
        }
        fn GetPatternProvider(&self, pattern_id: UIA_PATTERN_ID) -> WinResult<IUnknown> {
            hits::hit(hits::Method::GetPatternProvider);
            props::alive(&self.tree, self.index)?;
            get_pattern_provider(&self.tree, self.hwnd, self.index, pattern_id)
        }
        fn GetPropertyValue(&self, property_id: UIA_PROPERTY_ID) -> WinResult<VARIANT> {
            hits::hit(hits::Method::GetPropertyValue);
            props::alive(&self.tree, self.index)?;
            if let Some(answer) = super::set_property_answer(property_id) {
                return answer;
            }
            Ok(props::get_property_value(
                &self.tree,
                self.hwnd,
                self.index,
                property_id,
            ))
        }
        fn HostRawElementProvider(&self) -> WinResult<IRawElementProviderSimple> {
            hits::hit(hits::Method::HostRawElementProvider);
            props::alive(&self.tree, self.index)?;
            props::host_raw_element_provider(self.hwnd, self.index)
        }
    }

    impl IRawElementProviderFragment_Impl for ChildProvider_Impl {
        fn Navigate(&self, direction: NavigateDirection) -> WinResult<IRawElementProviderFragment> {
            hits::hit(hits::Method::Navigate);
            props::alive(&self.tree, self.index)?;
            props::navigate(&self.tree, self.hwnd, self.index, direction)
        }
        fn GetRuntimeId(&self) -> WinResult<*mut SAFEARRAY> {
            hits::hit(hits::Method::GetRuntimeId);
            props::alive(&self.tree, self.index)?;
            props::get_runtime_id(self.index)
        }
        fn BoundingRectangle(&self) -> WinResult<UiaRect> {
            hits::hit(hits::Method::BoundingRectangle);
            props::alive(&self.tree, self.index)?;
            let [left, top, width, height] = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .nodes[self.index]
                .location;
            if [left, top, width, height] == [0; 4] {
                return Ok(bounding_rectangle());
            }
            Ok(UiaRect {
                left: f64::from(left),
                top: f64::from(top),
                width: f64::from(width),
                height: f64::from(height),
            })
        }
        fn GetEmbeddedFragmentRoots(&self) -> WinResult<*mut SAFEARRAY> {
            hits::hit(hits::Method::GetEmbeddedFragmentRoots);
            props::alive(&self.tree, self.index)?;
            Ok(std::ptr::null_mut())
        }
        fn SetFocus(&self) -> WinResult<()> {
            hits::hit(hits::Method::SetFocus);
            props::alive(&self.tree, self.index)?;
            Ok(())
        }
        fn FragmentRoot(&self) -> WinResult<IRawElementProviderFragmentRoot> {
            hits::hit(hits::Method::FragmentRoot);
            props::alive(&self.tree, self.index)?;
            super::root_fragment(self.tree.clone(), self.hwnd).cast()
        }
    }

    fn provider_options() -> ProviderOptions {
        ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0)
    }

    /// mockapp *also* answers pattern-availability and pattern-value
    /// properties directly through `GetPropertyValue` (the documented,
    /// optional shortcut UIA offers precisely so simple providers do not
    /// need pattern objects) — but empirically, `IUIAutomationCacheRequest`
    /// building a cache still asks `GetPatternProvider` for the toggle and
    /// expand-collapse patterns before trusting a cached state, so a real
    /// pattern object is required for cached property fetches (which is what
    /// `verbatim-uia`'s shapes always make) to see the current
    /// state at all. A list also answers the `Selection` pattern, for
    /// reading its selected item.
    fn get_pattern_provider(
        tree: &SharedTree,
        hwnd: HWND,
        index: usize,
        pattern_id: UIA_PATTERN_ID,
    ) -> WinResult<IUnknown> {
        let (role, states, has_value, invokable, cell) = {
            let guard = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let node = &guard.nodes[index];
            (
                node.role,
                node.states,
                node.value.is_some(),
                node.default_action.is_some(),
                node.cell,
            )
        };
        if let (true, Some(cell)) = (pattern_id == UIA_GridItemPatternId, cell) {
            let provider: IUnknown = GridItemProvider {
                tree: tree.clone(),
                hwnd,
                cell,
            }
            .into();
            return Ok(provider);
        }
        if pattern_id == UIA_InvokePatternId && invokable {
            let provider: IUnknown = InvokeProvider.into();
            return Ok(provider);
        }
        if pattern_id == UIA_LegacyIAccessiblePatternId && role == verbatim_model::Role::MenuItem {
            return Ok(LegacyIAccessibleProvider::of(tree, index));
        }
        if pattern_id == UIA_TogglePatternId && props::toggle_available(role) {
            let provider: IUnknown = ToggleProvider {
                tree: tree.clone(),
                index,
            }
            .into();
            return Ok(provider);
        }
        if pattern_id == UIA_ExpandCollapsePatternId && props::expand_available(states) {
            let provider: IUnknown = ExpandCollapseProvider {
                tree: tree.clone(),
                index,
            }
            .into();
            return Ok(provider);
        }
        if pattern_id == windows::Win32::UI::Accessibility::UIA_RangeValuePatternId
            && role == verbatim_model::Role::ProgressBar
        {
            let provider: IUnknown = RangeValueProvider {
                tree: tree.clone(),
                index,
            }
            .into();
            return Ok(provider);
        }
        if pattern_id == UIA_ValuePatternId && has_value {
            let provider: IUnknown = ValueProvider {
                tree: tree.clone(),
                index,
            }
            .into();
            return Ok(provider);
        }
        if (pattern_id == UIA_SelectionPatternId || pattern_id == UIA_SelectionPattern2Id)
            && props::selection2_container(role)
        {
            let provider: IUnknown = Selection2Provider {
                tree: tree.clone(),
                hwnd,
                index,
            }
            .into();
            return Ok(provider);
        }
        if pattern_id == UIA_SelectionPatternId && props::selection_container(role) {
            let provider: IUnknown = SelectionProvider {
                tree: tree.clone(),
                hwnd,
                index,
            }
            .into();
            return Ok(provider);
        }
        if (pattern_id == UIA_TextPatternId || pattern_id == UIA_TextPattern2Id)
            && text::has_text(tree, index)
        {
            return Ok(text::provider(tree, hwnd, index));
        }
        if pattern_id == UIA_SelectionItemPatternId && props::selection_available(states) {
            let provider: IUnknown = SelectionItemProvider {
                tree: tree.clone(),
                index,
            }
            .into();
            return Ok(provider);
        }
        Err(Error::empty())
    }

    fn bounding_rectangle() -> UiaRect {
        UiaRect {
            left: 0.0,
            top: 0.0,
            width: 0.0,
            height: 0.0,
        }
    }

    /// The `GridItemPattern` provider for a node whose fixture gives it a
    /// `cell`, one row and column wide.
    #[implement(IGridItemProvider, Agile = false)]
    struct GridItemProvider {
        tree: SharedTree,
        hwnd: HWND,
        cell: crate::tree::GridCell,
    }

    impl IGridItemProvider_Impl for GridItemProvider_Impl {
        fn Row(&self) -> WinResult<i32> {
            Ok(i32::try_from(self.cell.row).unwrap_or(0))
        }
        fn Column(&self) -> WinResult<i32> {
            Ok(i32::try_from(self.cell.column).unwrap_or(0))
        }
        fn RowSpan(&self) -> WinResult<i32> {
            Ok(1)
        }
        fn ColumnSpan(&self) -> WinResult<i32> {
            Ok(1)
        }
        fn ContainingGrid(&self) -> WinResult<IRawElementProviderSimple> {
            hits::hit(hits::Method::ContainingGrid);
            props::child_provider(&self.tree, self.hwnd, self.cell.grid).ok_or_else(Error::empty)
        }
    }

    /// The `InvokePattern` provider for a node whose fixture gives it a
    /// `default_action`, the action UIA's `Invoke` stands for. `Invoke`
    /// does nothing: mockapp's scripted state changes only through its
    /// stdin commands, `Toggle` aside.
    #[implement(IInvokeProvider, Agile = false)]
    struct InvokeProvider;

    impl IInvokeProvider_Impl for InvokeProvider_Impl {
        fn Invoke(&self) -> WinResult<()> {
            hits::hit(hits::Method::Invoke);
            Ok(())
        }
    }

    /// The `LegacyIAccessiblePattern` provider for a menu item node, which
    /// answers only its state, with MSAA's checked bit when the node is
    /// checked, as a Windows Forms menu item says it is checked only there.
    #[implement(ILegacyIAccessibleProvider, Agile = false)]
    struct LegacyIAccessibleProvider {
        tree: SharedTree,
        index: usize,
    }

    impl LegacyIAccessibleProvider {
        /// The provider of node `index` of `tree`.
        fn of(tree: &SharedTree, index: usize) -> IUnknown {
            LegacyIAccessibleProvider {
                tree: tree.clone(),
                index,
            }
            .into()
        }
    }

    impl ILegacyIAccessibleProvider_Impl for LegacyIAccessibleProvider_Impl {
        fn Select(&self, _flags: i32) -> WinResult<()> {
            Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }
        fn DoDefaultAction(&self) -> WinResult<()> {
            Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }
        fn SetValue(&self, _value: &windows::core::PCWSTR) -> WinResult<()> {
            Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }
        fn GetIAccessible(&self) -> WinResult<windows::Win32::UI::Accessibility::IAccessible> {
            Err(Error::from_hresult(windows::Win32::Foundation::E_NOTIMPL))
        }
        fn ChildId(&self) -> WinResult<i32> {
            Ok(0)
        }
        fn Name(&self) -> WinResult<windows::core::BSTR> {
            Ok(windows::core::BSTR::new())
        }
        fn Value(&self) -> WinResult<windows::core::BSTR> {
            Ok(windows::core::BSTR::new())
        }
        fn Description(&self) -> WinResult<windows::core::BSTR> {
            Ok(windows::core::BSTR::new())
        }
        fn Role(&self) -> WinResult<u32> {
            Ok(0)
        }
        fn State(&self) -> WinResult<u32> {
            let checked = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .nodes[self.index]
                .states
                .contains(verbatim_model::State::Checked);
            // MSAA's `STATE_SYSTEM_CHECKED`.
            Ok(if checked { 0x10 } else { 0 })
        }
        fn Help(&self) -> WinResult<windows::core::BSTR> {
            Ok(windows::core::BSTR::new())
        }
        fn KeyboardShortcut(&self) -> WinResult<windows::core::BSTR> {
            Ok(windows::core::BSTR::new())
        }
        fn GetSelection(&self) -> WinResult<*mut SAFEARRAY> {
            Ok(std::ptr::null_mut())
        }
        fn DefaultAction(&self) -> WinResult<windows::core::BSTR> {
            Ok(windows::core::BSTR::new())
        }
    }

    /// The `TogglePattern` provider for a checkbox or radio button node.
    /// `Toggle` turns the node's checked state over, as a click does, so a
    /// read after an activation finds the new state; it raises no event,
    /// since mockapp raises events only for its stdin commands.
    #[implement(IToggleProvider, Agile = false)]
    struct ToggleProvider {
        tree: SharedTree,
        index: usize,
    }

    impl IToggleProvider_Impl for ToggleProvider_Impl {
        fn Toggle(&self) -> WinResult<()> {
            hits::hit(hits::Method::Toggle);
            let mut tree = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let states = &mut tree.nodes[self.index].states;
            if states.contains(verbatim_model::State::Checked) {
                states.remove(verbatim_model::State::Checked);
            } else {
                states.insert(verbatim_model::State::Checked);
            }
            Ok(())
        }
        fn ToggleState(&self) -> WinResult<windows::Win32::UI::Accessibility::ToggleState> {
            hits::hit(hits::Method::ToggleState);
            let states = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .nodes[self.index]
                .states;
            Ok(props::toggle_state_value(states))
        }
    }

    /// The `ExpandCollapsePattern` provider for a node whose fixture states
    /// include `expanded` or `collapsed`. `Expand`/`Collapse` are no-ops,
    /// for the same reason `Invoke` does nothing.
    #[implement(IExpandCollapseProvider, Agile = false)]
    struct ExpandCollapseProvider {
        tree: SharedTree,
        index: usize,
    }

    impl IExpandCollapseProvider_Impl for ExpandCollapseProvider_Impl {
        fn Expand(&self) -> WinResult<()> {
            hits::hit(hits::Method::Expand);
            Ok(())
        }
        fn Collapse(&self) -> WinResult<()> {
            hits::hit(hits::Method::Collapse);
            Ok(())
        }
        fn ExpandCollapseState(
            &self,
        ) -> WinResult<windows::Win32::UI::Accessibility::ExpandCollapseState> {
            hits::hit(hits::Method::ExpandCollapseState);
            let states = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .nodes[self.index]
                .states;
            Ok(props::expand_collapse_state_value(states))
        }
    }

    /// The `ValuePattern` provider for any node whose fixture supplies a
    /// `value`. `SetValue` is a no-op, for the same reason `Invoke` does
    /// nothing.
    /// A progress bar's range value, from 0 to 100, its fixture value being
    /// its position: what a real bar's `RangeValue` pattern reports.
    #[implement(windows::Win32::UI::Accessibility::IRangeValueProvider, Agile = false)]
    struct RangeValueProvider {
        tree: SharedTree,
        index: usize,
    }

    impl windows::Win32::UI::Accessibility::IRangeValueProvider_Impl for RangeValueProvider_Impl {
        fn SetValue(&self, _value: f64) -> WinResult<()> {
            Ok(())
        }
        fn Value(&self) -> WinResult<f64> {
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Ok(guard.nodes[self.index]
                .value
                .as_deref()
                .and_then(|text| text.parse::<f64>().ok())
                .unwrap_or(0.0))
        }
        fn IsReadOnly(&self) -> WinResult<windows_core::BOOL> {
            Ok(true.into())
        }
        fn Maximum(&self) -> WinResult<f64> {
            Ok(100.0)
        }
        fn Minimum(&self) -> WinResult<f64> {
            Ok(0.0)
        }
        fn LargeChange(&self) -> WinResult<f64> {
            Ok(10.0)
        }
        fn SmallChange(&self) -> WinResult<f64> {
            Ok(1.0)
        }
    }

    #[implement(windows::Win32::UI::Accessibility::IValueProvider, Agile = false)]
    struct ValueProvider {
        tree: SharedTree,
        index: usize,
    }

    impl windows::Win32::UI::Accessibility::IValueProvider_Impl for ValueProvider_Impl {
        fn SetValue(&self, _val: &windows_core::PCWSTR) -> WinResult<()> {
            hits::hit(hits::Method::SetValue);
            Ok(())
        }
        fn Value(&self) -> WinResult<windows_core::BSTR> {
            hits::hit(hits::Method::Value);
            let guard = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Ok(guard.nodes[self.index]
                .value
                .as_deref()
                .unwrap_or("")
                .into())
        }
        fn IsReadOnly(&self) -> WinResult<windows_core::BOOL> {
            hits::hit(hits::Method::IsReadOnly);
            let read_only = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .nodes[self.index]
                .states
                .contains(verbatim_model::State::ReadOnly);
            Ok(read_only.into())
        }
    }

    /// The `SelectionItemPattern` provider for a node whose fixture states
    /// include `selectable` or `selected`. The mutating methods are no-ops:
    /// mockapp's scripted selection is the fixture's. Like
    /// toggle and expand-collapse above, a real pattern
    /// object exists because `IUIAutomationCacheRequest`'s cache building
    /// asks `GetPatternProvider` before trusting a cached
    /// `SelectionItemIsSelected` value.
    #[implement(ISelectionItemProvider, Agile = false)]
    struct SelectionItemProvider {
        tree: SharedTree,
        index: usize,
    }

    impl ISelectionItemProvider_Impl for SelectionItemProvider_Impl {
        fn Select(&self) -> WinResult<()> {
            hits::hit(hits::Method::Select);
            Ok(())
        }
        fn AddToSelection(&self) -> WinResult<()> {
            hits::hit(hits::Method::AddToSelection);
            Ok(())
        }
        fn RemoveFromSelection(&self) -> WinResult<()> {
            hits::hit(hits::Method::RemoveFromSelection);
            Ok(())
        }
        fn IsSelected(&self) -> WinResult<windows_core::BOOL> {
            hits::hit(hits::Method::IsSelected);
            let selected = self
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .nodes[self.index]
                .states
                .contains(verbatim_model::State::Selected);
            Ok(selected.into())
        }
        fn SelectionContainer(&self) -> WinResult<IRawElementProviderSimple> {
            hits::hit(hits::Method::SelectionContainer);
            // The containing list is reachable through ordinary navigation;
            // a null container is the UIA contract for "not exposed", same
            // as the other legitimate-null results this module documents.
            Err(Error::empty())
        }
    }

    /// The `SelectionPattern` provider for a list or tab control: its
    /// selection is its children in the `selected` state, as a real list
    /// reports its selected item.
    #[implement(ISelectionProvider, Agile = false)]
    struct SelectionProvider {
        tree: SharedTree,
        hwnd: HWND,
        index: usize,
    }

    impl ISelectionProvider_Impl for SelectionProvider_Impl {
        fn GetSelection(&self) -> WinResult<*mut SAFEARRAY> {
            hits::hit(hits::Method::GetSelection);
            Ok(props::selected_children(&self.tree, self.hwnd, self.index))
        }
        fn CanSelectMultiple(&self) -> WinResult<windows_core::BOOL> {
            hits::hit(hits::Method::CanSelectMultiple);
            Ok(false.into())
        }
        fn IsSelectionRequired(&self) -> WinResult<windows_core::BOOL> {
            hits::hit(hits::Method::IsSelectionRequired);
            Ok(false.into())
        }
    }

    /// The `SelectionPattern` provider for a list, which also serves
    /// `SelectionPattern2`: the first, last, and current selected item (the
    /// current one is the last selected, as a single-selection list has
    /// one) and how many are selected, each a null item or zero when
    /// nothing is.
    #[implement(ISelectionProvider, ISelectionProvider2, Agile = false)]
    struct Selection2Provider {
        tree: SharedTree,
        hwnd: HWND,
        index: usize,
    }

    impl Selection2Provider_Impl {
        /// The provider of the selected child `pick` chooses.
        fn item(
            &self,
            pick: impl FnOnce(Vec<usize>) -> Option<usize>,
        ) -> WinResult<IRawElementProviderSimple> {
            pick(props::selected_indices(&self.tree, self.index))
                .and_then(|child| props::child_provider(&self.tree, self.hwnd, child))
                .ok_or_else(Error::empty)
        }
    }

    impl ISelectionProvider_Impl for Selection2Provider_Impl {
        fn GetSelection(&self) -> WinResult<*mut SAFEARRAY> {
            hits::hit(hits::Method::GetSelection);
            Ok(props::selected_children(&self.tree, self.hwnd, self.index))
        }
        fn CanSelectMultiple(&self) -> WinResult<windows_core::BOOL> {
            hits::hit(hits::Method::CanSelectMultiple);
            Ok(false.into())
        }
        fn IsSelectionRequired(&self) -> WinResult<windows_core::BOOL> {
            hits::hit(hits::Method::IsSelectionRequired);
            Ok(false.into())
        }
    }

    impl ISelectionProvider2_Impl for Selection2Provider_Impl {
        fn FirstSelectedItem(&self) -> WinResult<IRawElementProviderSimple> {
            hits::hit(hits::Method::FirstSelectedItem);
            self.item(|selected| selected.first().copied())
        }
        fn LastSelectedItem(&self) -> WinResult<IRawElementProviderSimple> {
            hits::hit(hits::Method::LastSelectedItem);
            self.item(|selected| selected.last().copied())
        }
        fn CurrentSelectedItem(&self) -> WinResult<IRawElementProviderSimple> {
            hits::hit(hits::Method::CurrentSelectedItem);
            self.item(|selected| selected.last().copied())
        }
        fn ItemCount(&self) -> WinResult<i32> {
            hits::hit(hits::Method::ItemCount);
            Ok(i32::try_from(props::selected_indices(&self.tree, self.index).len()).unwrap_or(0))
        }
    }
}
