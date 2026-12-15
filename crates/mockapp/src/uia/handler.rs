//! The `#[implement]`-generated COM objects live in their own module so the
//! module-level allow covers the macro's generated glue, matching the
//! pattern `verbatim-uia`'s `focus` and `events` modules use.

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
    UIA_LegacyIAccessiblePatternId, UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_SelectionItemPatternId,
    UIA_SelectionPattern2Id, UIA_SelectionPatternId, UIA_TextPattern2Id, UIA_TextPatternId,
    UIA_TogglePatternId, UIA_ValuePatternId, UiaRect,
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
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> WinResult<IRawElementProviderFragment> {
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
    fn ElementProviderFromPoint(&self, _x: f64, _y: f64) -> WinResult<IRawElementProviderFragment> {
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
