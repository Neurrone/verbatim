//! Closes Notepad's empty Untitled tabs as tabs, for
//! [`Request::CloseEmptyUntitledTabs`](crate::protocol::Request::CloseEmptyUntitledTabs):
//! Windows 11 Notepad keeps the tabs of a window closed by its handle for
//! its next session, an empty Untitled tab included, so a test's cleanup
//! closes those through each tab's own close button first, read and
//! pressed through UI Automation, which sends no input.

use std::ffi::c_void;
use std::io;
use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCondition, IUIAutomationElement, IUIAutomationInvokePattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTextPattern, TreeScope_Descendants,
    UIA_ButtonControlTypeId, UIA_ControlTypePropertyId, UIA_InvokePatternId,
    UIA_IsTextPatternAvailablePropertyId, UIA_NamePropertyId, UIA_SelectionItemPatternId,
    UIA_TabItemControlTypeId, UIA_TextPatternId,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::BSTR;

use crate::evidence::{automation, unless_gone};
use crate::focus::{FocusHandler, focus_wake, found, through_uia, until_found};

/// The name UI Automation gives a Notepad tab with no file and no unsaved
/// change.
const EMPTY_UNTITLED: &str = "Untitled. Unmodified.";

/// The name of a Notepad tab's close button.
const CLOSE_TAB: &str = "Close Tab";

/// Whether a tab named `name` whose document reads `text` holds nothing
/// to keep: no file, no change, and no text.
fn holds_nothing(name: &str, text: &str) -> bool {
    name == EMPTY_UNTITLED && text.is_empty()
}

/// Closes each tab of the Notepad window `window`, while it is still owned
/// by `pid` and of class `class`, that holds nothing ([`holds_nothing`]),
/// waiting up to `timeout` for each to go, and returns how many it closed.
/// It stops at the first Untitled tab with text. A window that went, or
/// whose last tab closed it, has nothing more to close.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, a read or a press
/// fails, or a tab does not go within `timeout`.
pub fn close_empty_untitled_tabs(
    window: u64,
    pid: u32,
    class: &str,
    timeout: Duration,
) -> io::Result<u32> {
    through_uia("CloseEmptyUntitledTabs", || {
        let handle = HWND(usize::try_from(window).map_err(io::Error::other)? as *mut c_void);
        let mut owner = 0u32;
        // SAFETY: tolerates any handle, writing 0 for an invalid one.
        unsafe { GetWindowThreadProcessId(handle, Some(&raw mut owner)) };
        if owner != pid || crate::desktop::class_name(handle) != class {
            return Ok(0);
        }
        let automation = automation()?;
        let (sender, wakes) = mpsc::channel();
        let handler = focus_wake::new(sender);
        // SAFETY: plain COM calls on live interfaces, here and below.
        unsafe { automation.AddFocusChangedEventHandler(None, &handler) }
            .map_err(io::Error::other)?;
        let _registered = FocusHandler {
            automation: &automation,
            handler,
        };
        // SAFETY: as above.
        let root = unsafe { automation.ElementFromHandle(handle) }.map_err(io::Error::other)?;
        let mut closed = 0;
        while let Some(tab) = unless_gone(first_empty_untitled(&automation, &root))?.flatten() {
            if !holds_nothing(&name(&tab)?, &selected_text(&automation, &root, &tab)?) {
                return Ok(closed);
            }
            press_close(&automation, &tab)?;
            // The tab's close moves the focus to the next tab's document,
            // or, with its last tab, away from the window it closes.
            let gone = until_found(
                || {
                    while wakes.try_recv().is_ok() {}
                    // SAFETY: as above.
                    Ok(unless_gone(unsafe { tab.CurrentName() })?
                        .is_none()
                        .then_some(()))
                },
                &wakes,
                timeout,
            )?;
            if gone.is_none() {
                return Err(io::Error::other(format!(
                    "Notepad's empty Untitled tab did not close within {timeout:?}"
                )));
            }
            closed += 1;
        }
        Ok(closed)
    })
}

/// The window's first tab named [`EMPTY_UNTITLED`], if any.
fn first_empty_untitled(
    automation: &IUIAutomation,
    root: &IUIAutomationElement,
) -> windows::core::Result<Option<IUIAutomationElement>> {
    let tabs = condition(
        automation,
        UIA_ControlTypePropertyId,
        &VARIANT::from(UIA_TabItemControlTypeId.0),
    )?;
    let untitled = condition(
        automation,
        UIA_NamePropertyId,
        &VARIANT::from(BSTR::from(EMPTY_UNTITLED)),
    )?;
    // SAFETY: plain COM calls on live interfaces, here and below.
    let both = unsafe { automation.CreateAndCondition(&tabs, &untitled) }?;
    // SAFETY: as above.
    let found = unsafe { root.FindAll(TreeScope_Descendants, &both) }?;
    // SAFETY: as above.
    if unsafe { found.Length() }? == 0 {
        return Ok(None);
    }
    // SAFETY: as above.
    unsafe { found.GetElement(0) }.map(Some)
}

fn condition(
    automation: &IUIAutomation,
    property: windows::Win32::UI::Accessibility::UIA_PROPERTY_ID,
    value: &VARIANT,
) -> windows::core::Result<IUIAutomationCondition> {
    // SAFETY: a plain COM call on a live interface.
    unsafe { automation.CreatePropertyCondition(property, value) }
}

fn name(element: &IUIAutomationElement) -> io::Result<String> {
    // SAFETY: a plain COM call on a live interface.
    Ok(unsafe { element.CurrentName() }
        .map_err(io::Error::other)?
        .to_string())
}

/// Selects `tab`, and reads the whole text of the window's document, which
/// shows the selected tab's. A read made before Notepad shows the selected
/// tab reads the tab shown before, which closes nothing unless that tab was
/// empty too.
fn selected_text(
    automation: &IUIAutomation,
    root: &IUIAutomationElement,
    tab: &IUIAutomationElement,
) -> io::Result<String> {
    // SAFETY: plain COM calls on live interfaces, here and below.
    let selection: IUIAutomationSelectionItemPattern =
        unsafe { tab.GetCurrentPatternAs(UIA_SelectionItemPatternId) }.map_err(io::Error::other)?;
    // SAFETY: as above.
    unsafe { selection.Select() }.map_err(io::Error::other)?;
    let has_text = condition(
        automation,
        UIA_IsTextPatternAvailablePropertyId,
        &VARIANT::from(true),
    )
    .map_err(io::Error::other)?;
    let document = found(
        // SAFETY: as above.
        unsafe { root.FindFirst(TreeScope_Descendants, &has_text) },
        "FindFirst for Notepad's document",
        || "Notepad's window has no element with text".to_owned(),
    )?;
    // SAFETY: as above.
    let pattern: IUIAutomationTextPattern =
        unsafe { document.GetCurrentPatternAs(UIA_TextPatternId) }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let range = unsafe { pattern.DocumentRange() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    Ok(unsafe { range.GetText(-1) }
        .map_err(io::Error::other)?
        .to_string())
}

/// Presses `tab`'s own close button.
fn press_close(automation: &IUIAutomation, tab: &IUIAutomationElement) -> io::Result<()> {
    let buttons = condition(
        automation,
        UIA_ControlTypePropertyId,
        &VARIANT::from(UIA_ButtonControlTypeId.0),
    )
    .map_err(io::Error::other)?;
    let close = condition(
        automation,
        UIA_NamePropertyId,
        &VARIANT::from(BSTR::from(CLOSE_TAB)),
    )
    .map_err(io::Error::other)?;
    // SAFETY: plain COM calls on live interfaces, here and below.
    let both =
        unsafe { automation.CreateAndCondition(&buttons, &close) }.map_err(io::Error::other)?;
    let button = found(
        // SAFETY: as above.
        unsafe { tab.FindFirst(TreeScope_Descendants, &both) },
        "FindFirst for the tab's close button",
        || format!("Notepad's empty Untitled tab has no {CLOSE_TAB:?} button"),
    )?;
    // SAFETY: as above.
    let invoke: IUIAutomationInvokePattern =
        unsafe { button.GetCurrentPatternAs(UIA_InvokePatternId) }.map_err(io::Error::other)?;
    // SAFETY: as above.
    unsafe { invoke.Invoke() }.map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unmodified_untitled_tab_with_no_text_holds_nothing() {
        assert!(holds_nothing("Untitled. Unmodified.", ""));
        assert!(!holds_nothing("Untitled. Unmodified.", "a"));
        assert!(!holds_nothing("Untitled. Modified.", ""));
        assert!(!holds_nothing("notes.txt. Unmodified.", ""));
    }
}
