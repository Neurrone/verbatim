//! Safe wrappers over the UIA client interfaces: an element's live reads,
//! the tree walker's steps, and the pattern methods the crate calls, each
//! method holding one documented `unsafe` call. An element's cached reads
//! are not here: [`crate::ById`] makes every one.
//!
//! The `windows` crate marks every COM method `unsafe` because its bindings
//! are generated, not because these calls have preconditions the caller
//! must uphold. An interface value such as `IUIAutomationElement` is a
//! counted reference to a live COM object, which the `windows` crate keeps
//! alive for as long as the value exists, so calling one of its methods
//! with plain values or other such interface values cannot be unsound: a
//! dead provider, an unsupported property, or a missing cache entry comes
//! back as a failed `HRESULT`, which these wrappers return as an error or
//! as `None`. What remains `unsafe` in the crate is genuinely low-level:
//! `VARIANT` and `SAFEARRAY` handling in `com.rs`, the event handler
//! registrations, the provider probe's window messages, and apartment
//! setup.
//!
//! Every method that reaches the application's process counts one call
//! on this thread (`verbatim_win32::calls`).

use windows::Win32::UI::Accessibility::{
    IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationElementArray, IUIAutomationTextRange, IUIAutomationTreeWalker, TreeScope,
    UIA_PATTERN_ID,
};
use windows::core::Interface;

use verbatim_windows_calls::counts::CallKind;

use crate::com::Called as _;
use verbatim_win32::calls::count;
use verbatim_windows_calls::failure::Call;

/// Safe live reads and calls on a UIA element ([`IUIAutomationElement`]),
/// each a cross-process call to the application's provider, counted once.
/// The element's cache is read by the ids it was filled with alone
/// ([`crate::ById`]).
pub trait ElementExt {
    /// A copy of the element with its cache refilled by `cache`, which also
    /// proves the element still answers. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error if the element is gone or the provider fails.
    fn build_updated_cache(&self, cache: &IUIAutomationCacheRequest) -> Call<IUIAutomationElement>;

    /// The element's control pattern `pattern` as the interface `T`, fetched
    /// live: `Ok(None)` when the element does not support it. The only
    /// live pattern fetch, so that no caller reads a failed fetch as a
    /// missing pattern. Cross-process.
    ///
    /// # Errors
    ///
    /// How the fetch failed: the provider timed out, the element is gone,
    /// or another failure.
    fn current_pattern<T: Interface>(&self, pattern: UIA_PATTERN_ID) -> Call<Option<T>>;

    /// The first element within `scope` of this one that matches
    /// `condition`, `Ok(None)` when none does. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error if the search fails for a reason other than finding
    /// nothing.
    fn find_first(
        &self,
        scope: TreeScope,
        condition: &IUIAutomationCondition,
    ) -> Call<Option<IUIAutomationElement>>;

    /// [`find_first`](Self::find_first), the match built with `cache`.
    /// Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error if the search fails for a reason other than finding
    /// nothing.
    fn find_first_build_cache(
        &self,
        scope: TreeScope,
        condition: &IUIAutomationCondition,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>>;
}

impl ElementExt for IUIAutomationElement {
    fn build_updated_cache(&self, cache: &IUIAutomationCacheRequest) -> Call<IUIAutomationElement> {
        count(CallKind::Uia);
        // SAFETY: `self` and `cache` are live COM objects (see the module
        // comment); a gone element fails the call.
        unsafe { self.BuildUpdatedCache(cache) }.called()
    }

    fn current_pattern<T: Interface>(&self, pattern: UIA_PATTERN_ID) -> Call<Option<T>> {
        count(CallKind::Uia);
        // SAFETY: `self` is a live element; the pattern object is queried
        // for `T`'s own interface id, so the returned value is a `T`.
        let fetched = unsafe { self.GetCurrentPatternAs::<T>(pattern) };
        // A pattern the element does not support is answered with a null
        // pointer.
        fetched.found()
    }

    fn find_first(
        &self,
        scope: TreeScope,
        condition: &IUIAutomationCondition,
    ) -> Call<Option<IUIAutomationElement>> {
        count(CallKind::Uia);
        // SAFETY: `self` and `condition` are live COM objects (see the
        // module comment); `scope` is a plain value.
        unsafe { self.FindFirst(scope, condition) }.found()
    }

    fn find_first_build_cache(
        &self,
        scope: TreeScope,
        condition: &IUIAutomationCondition,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>> {
        count(CallKind::Uia);
        // SAFETY: as in `find_first`.
        unsafe { self.FindFirstBuildCache(scope, condition, cache) }.found()
    }
}

/// The elements in `range`'s text, with no cache
/// (`IUIAutomationTextRange::GetChildren`). Cross-process.
/// `GetChildrenBuildCache` is not used: seen on Windows 11 build 26300, it
/// throws a C++ exception when a child has gone, which no Rust caller can
/// catch.
///
/// # Errors
///
/// The call's error when the provider fails, as one does whose text still lists
/// an element that has gone.
pub fn children_in_range(range: &IUIAutomationTextRange) -> Call<Vec<IUIAutomationElement>> {
    count(CallKind::Uia);
    // SAFETY: a live range.
    let children = unsafe { range.GetChildren() }.found()?;
    children.map_or_else(|| Ok(Vec::new()), |children| elements_read(&children))
}

/// The elements of a UIA element array, in order, each read with its
/// failure kept: the array's length, then each element.
/// Local.
///
/// # Errors
///
/// The first read that failed.
pub fn elements_read(array: &IUIAutomationElementArray) -> Call<Vec<IUIAutomationElement>> {
    // SAFETY: `array` is a live element array (see the module comment).
    let length = unsafe { array.Length() }.called()?;
    (0..length)
        // SAFETY: `array` is live, and every index is within its length.
        .map(|index| unsafe { array.GetElement(index) }.called())
        .collect()
}

/// Safe steps of a UIA tree walker ([`IUIAutomationTreeWalker`]), each one
/// cross-process call that returns the element reached, built with the
/// given cache. A step that reaches nothing (a root's parent, a last
/// child's next sibling) is `None`.
pub trait WalkerExt {
    /// `element`'s parent.
    ///
    /// # Errors
    ///
    /// The step's failure.
    fn parent(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>>;

    /// `element`'s next sibling.
    ///
    /// # Errors
    ///
    /// The step's failure.
    fn next_sibling(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>>;

    /// `element`'s previous sibling.
    ///
    /// # Errors
    ///
    /// The step's failure.
    fn previous_sibling(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>>;

    /// `element`'s first child.
    ///
    /// # Errors
    ///
    /// The step's failure.
    fn first_child(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>>;

    /// `element`'s last child.
    ///
    /// # Errors
    ///
    /// The step's failure.
    fn last_child(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>>;

    /// `element` itself if the walker's condition matches it, else its
    /// nearest ancestor that matches (`NormalizeElementBuildCache`).
    ///
    /// # Errors
    ///
    /// The step's failure.
    fn normalize(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>>;
}

impl WalkerExt for IUIAutomationTreeWalker {
    fn parent(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>> {
        count(CallKind::Uia);
        // SAFETY: the walker, `element`, and `cache` are live COM objects
        // (see the module comment).
        unsafe { self.GetParentElementBuildCache(element, cache) }.found()
    }

    fn next_sibling(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>> {
        count(CallKind::Uia);
        // SAFETY: as in `parent`.
        unsafe { self.GetNextSiblingElementBuildCache(element, cache) }.found()
    }

    fn previous_sibling(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>> {
        count(CallKind::Uia);
        // SAFETY: as in `parent`.
        unsafe { self.GetPreviousSiblingElementBuildCache(element, cache) }.found()
    }

    fn first_child(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>> {
        count(CallKind::Uia);
        // SAFETY: as in `parent`.
        unsafe { self.GetFirstChildElementBuildCache(element, cache) }.found()
    }

    fn last_child(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>> {
        count(CallKind::Uia);
        // SAFETY: as in `parent`.
        unsafe { self.GetLastChildElementBuildCache(element, cache) }.found()
    }

    fn normalize(
        &self,
        element: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<Option<IUIAutomationElement>> {
        count(CallKind::Uia);
        // SAFETY: as in `parent`.
        unsafe { self.NormalizeElementBuildCache(element, cache) }.found()
    }
}
