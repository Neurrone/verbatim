//! Closes Notepad's empty Untitled tabs as tabs, for
//! [`Request::CloseEmptyUntitledTabs`](crate::protocol::Request::CloseEmptyUntitledTabs):
//! Windows 11 Notepad keeps the tabs of a window closed by its handle for
//! its next session, an empty Untitled tab included, so a test's cleanup
//! closes those through each tab's own close button first, read and
//! pressed through UI Automation, which sends no input. Each tab has its
//! own document element, and the window shows only the selected tab's.

use std::ffi::c_void;
use std::io;
use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCondition, IUIAutomationElement, IUIAutomationInvokePattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTextPattern, TreeScope_Descendants,
    UIA_ButtonControlTypeId, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId,
    UIA_InvokePatternId, UIA_NamePropertyId, UIA_SelectionItemPatternId, UIA_TabItemControlTypeId,
    UIA_TextPatternId,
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

/// One read of a Notepad window while it is to show a tab: whether the tab
/// is selected, whether the document shown is one that was shown for
/// another tab, and the document's text.
#[derive(Debug)]
struct TabRead {
    selected: bool,
    shown_before: bool,
    text: String,
}

/// The text of the tab `read` was made for, when the read shows it: the tab
/// selected, and its own document shown, not one shown for another tab
/// before, which a read made before Notepad has switched documents finds.
fn tab_text(read: TabRead) -> Option<String> {
    (read.selected && !read.shown_before).then_some(read.text)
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
/// fails, the window does not show a tab within `timeout`, which leaves
/// the tab open, or a tab does not go within `timeout`.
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
        // The documents shown for other tabs: the one shown before a tab
        // was selected, and each closed tab's.
        let mut others = Vec::new();
        while let Some(tab) = unless_gone(first_empty_untitled(&automation, &root))?.flatten() {
            let (document, text) =
                selected_text(&automation, &root, &tab, &mut others, &wakes, timeout)?;
            if !holds_nothing(&name(&tab)?, &text) {
                return Ok(closed);
            }
            others.push(document);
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

/// Selects `tab`, unless it is selected already, and waits up to `timeout`,
/// on focus events, for the window to show its document ([`tab_text`]),
/// then returns that document and its whole text. The document shown
/// before the selection is added to `others`.
fn selected_text(
    automation: &IUIAutomation,
    root: &IUIAutomationElement,
    tab: &IUIAutomationElement,
    others: &mut Vec<IUIAutomationElement>,
    wakes: &mpsc::Receiver<()>,
    timeout: Duration,
) -> io::Result<(IUIAutomationElement, String)> {
    // SAFETY: plain COM calls on live interfaces, here and below.
    let selection: IUIAutomationSelectionItemPattern =
        unsafe { tab.GetCurrentPatternAs(UIA_SelectionItemPatternId) }.map_err(io::Error::other)?;
    let selected = || -> io::Result<bool> {
        // SAFETY: as above.
        Ok(unsafe { selection.CurrentIsSelected() }
            .map_err(io::Error::other)?
            .as_bool())
    };
    if !selected()? {
        others.push(shown_document(automation, root)?);
        // SAFETY: as above.
        unsafe { selection.Select() }.map_err(io::Error::other)?;
    }
    let mut shown = None;
    let text = until_found(
        || {
            while wakes.try_recv().is_ok() {}
            let document = shown_document(automation, root)?;
            let mut shown_before = false;
            for other in others.iter() {
                // SAFETY: as above.
                shown_before |= unsafe { automation.CompareElements(other, &document) }
                    .map_err(io::Error::other)?
                    .as_bool();
            }
            let read = TabRead {
                selected: selected()?,
                shown_before,
                text: document_text(&document)?,
            };
            shown = Some(document);
            Ok(tab_text(read))
        },
        wakes,
        timeout,
    )?;
    match (shown, text) {
        (Some(document), Some(text)) => Ok((document, text)),
        _ => Err(io::Error::other(format!(
            "Notepad did not show the document of its empty Untitled tab within {timeout:?}, so the tab is left open"
        ))),
    }
}

/// The document the window shows.
fn shown_document(
    automation: &IUIAutomation,
    root: &IUIAutomationElement,
) -> io::Result<IUIAutomationElement> {
    let documents = condition(
        automation,
        UIA_ControlTypePropertyId,
        &VARIANT::from(UIA_DocumentControlTypeId.0),
    )
    .map_err(io::Error::other)?;
    found(
        // SAFETY: a plain COM call on live interfaces.
        unsafe { root.FindFirst(TreeScope_Descendants, &documents) },
        "FindFirst for Notepad's document",
        || "Notepad's window shows no document".to_owned(),
    )
}

/// The whole text of `document`.
fn document_text(document: &IUIAutomationElement) -> io::Result<String> {
    // SAFETY: plain COM calls on live interfaces, here and below.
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
    /// The client the tabs are closed with gives up on a Notepad that hangs, so
    /// that the request ends and its connection with it.
    #[test]
    fn a_notepad_that_hangs_is_given_up_on() {
        let client = automation().expect("UI Automation's client");
        // SAFETY: a plain read of the client's setting, in milliseconds.
        let limit = unsafe { client.ConnectionTimeout() }.expect("it has a limit");
        assert!((1..=10_000).contains(&limit), "{limit} ms");
    }

    use super::*;

    #[test]
    fn a_tab_is_judged_only_once_its_own_document_is_shown() {
        // Reads made as events arrive after an empty tab's document was
        // shown and the owner's tab, holding text, was selected.
        let reads = [
            TabRead {
                selected: false,
                shown_before: true,
                text: String::new(),
            },
            TabRead {
                selected: true,
                shown_before: true,
                text: String::new(),
            },
            TabRead {
                selected: true,
                shown_before: false,
                text: "the owner's text".to_owned(),
            },
        ];
        assert_eq!(
            reads.into_iter().find_map(tab_text).as_deref(),
            Some("the owner's text")
        );
        // Evidence that never comes leaves no text to judge, so the tab is
        // not closed.
        let stale = TabRead {
            selected: true,
            shown_before: true,
            text: String::new(),
        };
        assert_eq!(tab_text(stale), None);
    }

    #[test]
    fn only_an_unmodified_untitled_tab_with_no_text_holds_nothing() {
        assert!(holds_nothing("Untitled. Unmodified.", ""));
        assert!(!holds_nothing("Untitled. Unmodified.", "a"));
        assert!(!holds_nothing("Untitled. Modified.", ""));
        assert!(!holds_nothing("notes.txt. Unmodified.", ""));
    }
}
