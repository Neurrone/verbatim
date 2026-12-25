//! Shared, tree-reading logic used by both [`RootProvider`](super::handler::RootProvider) and
//! [`ChildProvider`]. Kept free of the `#[implement]` macro's generated glue
//! so it reads (and lints) like ordinary code.

use std::mem::ManuallyDrop;

use verbatim_model::{Role, State};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Foundation::{HWND, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{
    SafeArrayCreateVector, SafeArrayDestroy, SafeArrayGetElement, SafeArrayPutElement,
};
use windows::Win32::System::Variant::{
    VARENUM, VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_ARRAY, VT_BOOL, VT_BSTR, VT_I4,
    VT_R8, VT_UNKNOWN,
};
use windows::Win32::UI::Accessibility::{
    AnnotationType_Comment, ExpandCollapseState, ExpandCollapseState_Collapsed,
    ExpandCollapseState_Expanded, IRawElementProviderFragment, IRawElementProviderSimple,
    NavigateDirection, NavigateDirection_FirstChild, NavigateDirection_LastChild,
    NavigateDirection_NextSibling, NavigateDirection_Parent, NavigateDirection_PreviousSibling,
    ToggleState, ToggleState_Indeterminate, ToggleState_On, UIA_AccessKeyPropertyId,
    UIA_AnnotationTypesPropertyId, UIA_AriaPropertiesPropertyId, UIA_AriaRolePropertyId,
    UIA_ClassNamePropertyId, UIA_ControlTypePropertyId, UIA_ControllerForPropertyId,
    UIA_E_ELEMENTNOTAVAILABLE, UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_FrameworkIdPropertyId, UIA_FullDescriptionPropertyId, UIA_GridItemColumnPropertyId,
    UIA_GridItemColumnSpanPropertyId, UIA_GridItemRowPropertyId, UIA_GridItemRowSpanPropertyId,
    UIA_HasKeyboardFocusPropertyId, UIA_HelpTextPropertyId, UIA_IsContentElementPropertyId,
    UIA_IsControlElementPropertyId, UIA_IsEnabledPropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsGridItemPatternAvailablePropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId, UIA_IsTogglePatternAvailablePropertyId,
    UIA_ItemStatusPropertyId, UIA_LandmarkTypePropertyId, UIA_LevelPropertyId,
    UIA_LiveSettingPropertyId, UIA_LocalizedControlTypePropertyId, UIA_NamePropertyId,
    UIA_NativeWindowHandlePropertyId, UIA_PROPERTY_ID, UIA_PositionInSetPropertyId,
    UIA_ProcessIdPropertyId, UIA_SelectionItemIsSelectedPropertyId, UIA_SizeOfSetPropertyId,
    UIA_ToggleToggleStatePropertyId, UIA_ValueValuePropertyId, UiaAppendRuntimeId,
    UiaHostProviderFromHwnd,
};
use windows::core::{BSTR, Interface, Result as WinResult};
use windows_core::Error;

use super::{ChildProvider, role_to_control_type};
use crate::tree::SharedTree;

/// Builds the provider for `index`: the root gets a [`RootProvider`](super::handler::RootProvider),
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

fn r8_variant(value: f64) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_R8,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { dblVal: value },
            }),
        },
    }
}

/// A new value as `raise` gives it: a text, a whole number, another number or a
/// Boolean.
pub(super) fn json_variant(value: &serde_json::Value) -> Result<VARIANT, String> {
    if let Some(text) = value.as_str() {
        return Ok(bstr_variant(text));
    }
    if let Some(flag) = value.as_bool() {
        return Ok(bool_variant(flag));
    }
    let whole = value.as_i64().and_then(|whole| i32::try_from(whole).ok());
    whole
        .map(i32_variant)
        .or_else(|| value.as_f64().map(r8_variant))
        .ok_or_else(|| format!("no property has the value {value}"))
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

/// The annotation types of a node with a comment alone.
fn comment_variant() -> VARIANT {
    let comment = AnnotationType_Comment.0;
    // SAFETY: a pointer to a live `i32`, for a `VT_I4` vector.
    let array = unsafe { filled_vector(VT_I4, &[(&raw const comment).cast()]) };
    if array.is_null() {
        return empty_variant();
    }
    // The returned VARIANT owns the array.
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VARENUM(VT_ARRAY.0 | VT_I4.0),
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
    children_array(tree, hwnd, &selected_indices(tree, index))
}

/// The providers of `nodes` as a `VT_UNKNOWN` array, which the caller
/// owns.
pub(super) fn children_array(tree: &SharedTree, hwnd: HWND, nodes: &[usize]) -> *mut SAFEARRAY {
    let providers: Vec<IRawElementProviderSimple> = nodes
        .iter()
        .filter_map(|&child| child_provider(tree, hwnd, child))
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
    } else if id == UIA_FrameworkIdPropertyId.0 {
        node.framework_id
            .as_deref()
            .map_or_else(empty_variant, bstr_variant)
    } else if id == UIA_ItemStatusPropertyId.0 {
        node.item_status
            .as_deref()
            .map_or_else(empty_variant, bstr_variant)
    } else if id == UIA_LocalizedControlTypePropertyId.0 {
        let named = node.web.localized_control_type.as_deref();
        named.map_or_else(empty_variant, bstr_variant)
    } else if id == UIA_AriaRolePropertyId.0 {
        let role = node.web.aria_role.as_deref();
        role.map_or_else(empty_variant, bstr_variant)
    } else if id == UIA_AriaPropertiesPropertyId.0 {
        let properties = node.web.aria_properties.as_deref();
        properties.map_or_else(empty_variant, bstr_variant)
    } else if id == UIA_LandmarkTypePropertyId.0 {
        node.web
            .landmark_type
            .map_or_else(empty_variant, i32_variant)
    } else if id == UIA_LiveSettingPropertyId.0 {
        node.web
            .live_setting
            .map_or_else(empty_variant, i32_variant)
    } else if id == UIA_ControlTypePropertyId.0 {
        // A node of no role gives no control type.
        if node.role == Role::Unknown {
            empty_variant()
        } else {
            i32_variant(role_to_control_type(node.role))
        }
    } else if id == UIA_ValueValuePropertyId.0 {
        let value = node.value.as_deref().filter(|_| !node.range_only);
        value.map_or_else(empty_variant, bstr_variant)
    } else if id == UIA_ProcessIdPropertyId.0 {
        i32_variant(i32::try_from(std::process::id()).unwrap_or(0))
    } else if id == UIA_NativeWindowHandlePropertyId.0 {
        if index == 0 {
            i32_variant(i32::try_from(hwnd.0 as isize).unwrap_or(0))
        } else {
            i32_variant(0)
        }
    } else if id == UIA_IsEnabledPropertyId.0 {
        // Nor does a node of no role say whether it is enabled.
        if node.role == Role::Unknown {
            return empty_variant();
        }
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
    } else if id == UIA_AnnotationTypesPropertyId.0 {
        if node.states.contains(State::HasComment) {
            comment_variant()
        } else {
            empty_variant()
        }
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
    } else if id == UIA_GridItemRowSpanPropertyId.0 {
        node.cell.map_or_else(empty_variant, |cell| {
            i32_variant(i32::try_from(cell.row_span).unwrap_or(0))
        })
    } else if id == UIA_GridItemColumnSpanPropertyId.0 {
        node.cell.map_or_else(empty_variant, |cell| {
            i32_variant(i32::try_from(cell.column_span).unwrap_or(0))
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
    } else if id == UIA_IsControlElementPropertyId.0 && !node.control {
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
pub(super) fn expand_collapse_state_value(states: verbatim_model::StateSet) -> ExpandCollapseState {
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

/// The index of the node `provider` is for, one of mockapp's own, from the
/// runtime id [`get_runtime_id`] makes.
pub(super) fn index_of(provider: &IRawElementProviderSimple) -> WinResult<usize> {
    let fragment: IRawElementProviderFragment = provider.cast()?;
    // SAFETY: a provider of this process; the caller owns what it answers.
    let id = unsafe { fragment.GetRuntimeId() }?;
    if id.is_null() {
        return Ok(0);
    }
    let (at, mut index) = (1_i32, 0_i32);
    // SAFETY: the `VT_I4` vector of two that `get_runtime_id` makes, its
    // second read into an `i32`.
    let read = unsafe { SafeArrayGetElement(id, &raw const at, (&raw mut index).cast()) };
    // SAFETY: the array is owned here and not used again.
    let _ = unsafe { SafeArrayDestroy(id) };
    read?;
    usize::try_from(index).map_err(|_| Error::from(E_INVALIDARG))
}

pub(super) fn get_focus(tree: &SharedTree, hwnd: HWND) -> WinResult<IRawElementProviderFragment> {
    let focused = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .focused;
    focused
        .map(|index| provider_for(tree.clone(), hwnd, index))
        .ok_or_else(Error::empty)
}
