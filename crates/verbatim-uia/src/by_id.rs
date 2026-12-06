//! UI Automation's calls by its own ids, as the rewrite's Windows
//! `Platform` makes them (`books/dev/src/reference/crates/verbatim-reader-windows.md`):
//! the live read of one property by its id, the conditions and the tree
//! walker of one. Its cached reads, and the request that fills them, are
//! the shape module's (`crate::IdRequest`). They apply no rule of the
//! old readers, such as the proxy rule or a shape's gates; the reader's
//! logic judges what they answer.
//!
//! Every method that reaches the application's process counts one call on
//! this thread (`verbatim_win32::calls`), as [`crate::ElementExt`]'s do.

use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationCondition, IUIAutomationElement, IUIAutomationTreeWalker, UIA_PROPERTY_ID,
};

use verbatim_model::CallKind;
use verbatim_win32::calls::count;

use crate::Uia;

impl Uia {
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

/// An element's live read by property id, and its focus.
pub trait ByIdExt {
    /// A property now (`GetCurrentPropertyValueEx`), UI Automation's "not
    /// supported" sentinel in place of its default when `ignore_default`.
    /// Cross-process.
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
