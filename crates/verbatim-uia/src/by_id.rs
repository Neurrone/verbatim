//! UI Automation's calls by its own ids, as the rewrite's Windows
//! `Platform` makes them (`books/dev/src/reference/crates/verbatim-reader-windows.md`):
//! a cache request of the property ids asked, the reads of one property by
//! its id, and the tree walker of a condition. They apply no rule of the
//! old readers, such as the proxy rule or a shape's gates; the reader's
//! logic judges what they answer.
//!
//! Every method that reaches the application's process counts one call on
//! this thread (`verbatim_win32::calls`), as [`crate::ElementExt`]'s do.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationTreeWalker, UIA_PROPERTY_ID,
};

use verbatim_model::CallKind;
use verbatim_win32::calls::{count, count_connection};

use crate::Uia;

impl Uia {
    /// A cache request of `properties`, by UI Automation's ids, for the
    /// element alone and in full mode. Local.
    ///
    /// # Errors
    ///
    /// The COM error when the request cannot be made or an id is not one
    /// UI Automation knows.
    pub fn cache_request(
        &self,
        properties: &[i32],
    ) -> windows::core::Result<IUIAutomationCacheRequest> {
        // SAFETY: a local call on a live client.
        let request = unsafe { self.client().CreateCacheRequest() }?;
        for property in properties {
            // SAFETY: a local call on the request just made; an unknown id
            // fails the call.
            unsafe { request.AddProperty(UIA_PROPERTY_ID(*property)) }?;
        }
        Ok(request)
    }

    /// The element with the keyboard focus, `cache` cached
    /// (`GetFocusedElementBuildCache`). Cross-process, and a new connection
    /// to the focused application.
    ///
    /// # Errors
    ///
    /// The COM error when there is none or the call fails.
    pub fn focused_by(
        &self,
        cache: &IUIAutomationCacheRequest,
    ) -> windows::core::Result<IUIAutomationElement> {
        count(CallKind::Uia)?;
        count_connection();
        // SAFETY: a live client and cache request.
        unsafe { self.client().GetFocusedElementBuildCache(cache) }
    }

    /// A window's element, `cache` cached (`ElementFromHandleBuildCache`).
    /// Cross-process, and a new connection to the window's application.
    ///
    /// # Errors
    ///
    /// The COM error when the window has none or the call fails.
    pub fn window_element_by(
        &self,
        hwnd: isize,
        cache: &IUIAutomationCacheRequest,
    ) -> windows::core::Result<IUIAutomationElement> {
        count(CallKind::Uia)?;
        count_connection();
        // SAFETY: a live client and cache request; an invalid handle fails
        // the call.
        unsafe {
            self.client()
                .ElementFromHandleBuildCache(HWND(hwnd as *mut _), cache)
        }
    }

    /// The condition every element meets: UI Automation's raw view. Local.
    ///
    /// # Errors
    ///
    /// The COM error when it cannot be made.
    pub fn raw_condition(&self) -> windows::core::Result<IUIAutomationCondition> {
        // SAFETY: a local call on a live client.
        unsafe { self.client().RawViewCondition() }
    }

    /// The control view's condition. Local.
    ///
    /// # Errors
    ///
    /// The COM error when it cannot be made.
    pub fn control_condition(&self) -> windows::core::Result<IUIAutomationCondition> {
        // SAFETY: a local call on a live client.
        unsafe { self.client().ControlViewCondition() }
    }

    /// The condition that holds where `condition` does not. Local.
    ///
    /// # Errors
    ///
    /// The COM error when it cannot be made.
    pub fn not_condition(
        &self,
        condition: &IUIAutomationCondition,
    ) -> windows::core::Result<IUIAutomationCondition> {
        // SAFETY: a local call on a live client and condition.
        unsafe { self.client().CreateNotCondition(condition) }
    }

    /// A tree walker over the elements `condition` holds for. Local.
    ///
    /// # Errors
    ///
    /// The COM error when it cannot be made.
    pub fn walker(
        &self,
        condition: &IUIAutomationCondition,
    ) -> windows::core::Result<IUIAutomationTreeWalker> {
        // SAFETY: a local call on a live client and condition.
        unsafe { self.client().CreateTreeWalker(condition) }
    }
}

/// An element's reads by property id, and its focus.
pub trait ByIdExt {
    /// A property as it was cached (`GetCachedPropertyValueEx`), UI
    /// Automation's "not supported" sentinel in place of its default when
    /// `ignore_default`. Local.
    ///
    /// # Errors
    ///
    /// The COM error when the property was not cached.
    fn cached_value(&self, property: i32, ignore_default: bool) -> windows::core::Result<VARIANT>;

    /// A property now (`GetCurrentPropertyValueEx`), as
    /// [`cached_value`](Self::cached_value) reads it. Cross-process.
    ///
    /// # Errors
    ///
    /// The COM error when the provider fails the read.
    fn current_value(&self, property: i32, ignore_default: bool) -> windows::core::Result<VARIANT>;

    /// Gives the element the keyboard focus (`SetFocus`). Cross-process.
    ///
    /// # Errors
    ///
    /// The COM error when the provider fails it.
    fn set_focus(&self) -> windows::core::Result<()>;
}

impl ByIdExt for IUIAutomationElement {
    fn cached_value(&self, property: i32, ignore_default: bool) -> windows::core::Result<VARIANT> {
        // SAFETY: a live element; the id is a plain value.
        unsafe { self.GetCachedPropertyValueEx(UIA_PROPERTY_ID(property), ignore_default) }
    }

    fn current_value(&self, property: i32, ignore_default: bool) -> windows::core::Result<VARIANT> {
        count(CallKind::Uia)?;
        // SAFETY: a live element; the id is a plain value.
        unsafe { self.GetCurrentPropertyValueEx(UIA_PROPERTY_ID(property), ignore_default) }
    }

    fn set_focus(&self) -> windows::core::Result<()> {
        count(CallKind::Uia)?;
        // SAFETY: a live element.
        unsafe { self.SetFocus() }
    }
}
