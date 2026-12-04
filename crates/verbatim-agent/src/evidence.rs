//! What a scenario's step waits for in the application itself, read through
//! UI Automation whichever screen reader runs: where the caret is, and
//! which element has the focus (`docs/design/rewrite/scenarios.md`, "How a
//! step ends"). Each is read at once and again at each event that may have
//! changed it.

use std::io;
use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationTextPattern, IUIAutomationTextRange,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TreeScope_Descendants,
    UIA_ControlTypePropertyId, UIA_E_ELEMENTNOTAVAILABLE, UIA_TabItemControlTypeId,
    UIA_TextPatternId,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::core::HRESULT;

use crate::focus::{FocusHandler, focus_wake, found, text_handlers, through_uia, until_found};

fn automation() -> io::Result<IUIAutomation> {
    // SAFETY: initializes COM on this thread; a thread already in another
    // apartment keeps it.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: a plain in-process activation.
    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
        .map_err(io::Error::other)
}

/// Waits up to `timeout` for the caret's offset in the focused element's
/// text, in characters from 0, a line's end as one, to be `want`, and returns
/// the last one read.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, the focus has no
/// text or no caret, or a read fails.
pub fn caret_offset(want: u32, timeout: Duration) -> io::Result<u32> {
    through_uia("CaretOffset", || {
        let automation = automation()?;
        // SAFETY: plain COM calls on live interfaces.
        let focus = unsafe { automation.GetFocusedElement() }.map_err(io::Error::other)?;
        // SAFETY: as above.
        let pattern: IUIAutomationTextPattern = found(
            unsafe { focus.GetCurrentPatternAs(UIA_TextPatternId) },
            "GetCurrentPatternAs for the text pattern",
            || "the focused element has no text pattern".to_owned(),
        )?;
        let (handlers, wakes) = text_handlers(&automation, &focus)?;
        let mut last = None;
        let met = until_found(
            || {
                while wakes.try_recv().is_ok() {}
                let offset = read_caret(&pattern)?;
                last = Some(offset);
                Ok((offset == want).then_some(offset))
            },
            &wakes,
            timeout,
        );
        drop(handlers);
        met?;
        last.ok_or_else(|| io::Error::other("the caret was not read"))
    })
}

fn read_caret(pattern: &IUIAutomationTextPattern) -> io::Result<u32> {
    // SAFETY: plain COM calls on live interfaces, here and below.
    let selection = unsafe { pattern.GetSelection() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let caret: IUIAutomationTextRange = found(
        unsafe { selection.GetElement(0) },
        "the selection's first range",
        || "the focused text has no caret".to_owned(),
    )?;
    // SAFETY: as above.
    let before = unsafe { pattern.DocumentRange() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    unsafe {
        before.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &caret,
            TextPatternRangeEndpoint_Start,
        )
    }
    .map_err(io::Error::other)?;
    // SAFETY: as above.
    let text = unsafe { before.GetText(-1) }.map_err(io::Error::other)?;
    characters(&text.to_string())
}

/// How many characters `text` has, a line's end as one.
fn characters(text: &str) -> io::Result<u32> {
    let count = text.chars().count() - text.matches("\r\n").count();
    u32::try_from(count).map_err(io::Error::other)
}

/// Waits up to `timeout` for the element with the focus to be named `name`,
/// and returns the last name read.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached or a read fails.
pub fn focus_named(name: &str, timeout: Duration) -> io::Result<String> {
    through_uia("FocusNamed", || {
        let automation = automation()?;
        let (sender, wakes) = mpsc::channel();
        let handler = focus_wake::new(sender);
        // SAFETY: plain COM calls on live interfaces, here and below.
        unsafe { automation.AddFocusChangedEventHandler(None, &handler) }
            .map_err(io::Error::other)?;
        let registered = FocusHandler {
            automation: &automation,
            handler,
        };
        let mut last = String::new();
        let met = until_found(
            || {
                while wakes.try_recv().is_ok() {}
                // SAFETY: as above.
                let read = unsafe { automation.GetFocusedElement() }
                    // SAFETY: as above.
                    .and_then(|focus| unsafe { focus.CurrentName() });
                match unless_gone(read)? {
                    Some(read) => last = read.to_string(),
                    None => return Ok(None),
                }
                Ok((last == name).then_some(()))
            },
            &wakes,
            timeout,
        );
        drop(registered);
        met?;
        Ok(last)
    })
}

/// How many tabs the foreground window has.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached or a read fails.
pub fn tab_count() -> io::Result<u32> {
    through_uia("TabCount", || {
        let automation = automation()?;
        // SAFETY: no preconditions.
        let window = unsafe { GetForegroundWindow() };
        // SAFETY: plain COM calls on live interfaces, here and below.
        let root = unsafe { automation.ElementFromHandle(window) }.map_err(io::Error::other)?;
        let kind = VARIANT::from(UIA_TabItemControlTypeId.0);
        // SAFETY: as above.
        let tabs = unsafe { automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &kind) }
            // SAFETY: as above.
            .and_then(|tab| unsafe { root.FindAll(TreeScope_Descendants, &tab) })
            // SAFETY: as above.
            .and_then(|tabs| unsafe { tabs.Length() })
            .map_err(io::Error::other)?;
        u32::try_from(tabs).map_err(io::Error::other)
    })
}

/// What was read, `None` of an element that went while it was read: the
/// focus has moved on, and its next event brings the next read. File Explorer
/// gives the focus for a moment to a placeholder while it loads a folder.
fn unless_gone<T>(read: windows::core::Result<T>) -> io::Result<Option<T>> {
    match read {
        Ok(read) => Ok(Some(read)),
        Err(error) if error.code() == HRESULT(UIA_E_ELEMENTNOTAVAILABLE.cast_signed()) => Ok(None),
        Err(error) => Err(io::Error::other(error)),
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::E_FAIL;

    use super::*;

    #[test]
    fn an_element_that_went_is_waited_past_and_a_failed_read_ends_the_wait() {
        let gone = HRESULT(UIA_E_ELEMENTNOTAVAILABLE.cast_signed());
        assert_eq!(unless_gone(Ok(1)).expect("read"), Some(1));
        assert_eq!(unless_gone::<u32>(Err(gone.into())).expect("gone"), None);
        assert!(unless_gone::<u32>(Err(E_FAIL.into())).is_err());
    }

    #[test]
    fn a_lines_end_is_one_character_however_it_is_written() {
        for text in ["a\r\nb", "a\nb", "a\rb"] {
            assert_eq!(characters(text).expect("counts"), 3, "{text:?}");
        }
    }
}
