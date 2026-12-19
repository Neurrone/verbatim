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
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationTextPattern, IUIAutomationTextRange,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, UIA_E_ELEMENTNOTAVAILABLE,
};
use windows::core::HRESULT;

use crate::focus::{
    ElementFacts, FocusHandler, ProcessWatch, focus_wake, focused_edit, focused_text_now, found,
    process_of, text_handlers, through_uia, until_found,
};

pub(crate) fn automation() -> io::Result<IUIAutomation> {
    // SAFETY: initializes COM on this thread; a thread already in another
    // apartment keeps it.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: a plain in-process activation.
    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
        .map_err(io::Error::other)
}

/// Waits up to `timeout` for the caret's offset in the focused element's
/// text, in characters from 0, a line's end as one, to be `want`, and returns
/// the last one read, with the text's facts when it was not `want`. The
/// step's input went to a text the reader already reported focused, so the
/// focus is read once. A focused classic edit control is read by its own
/// messages ([`ClassicEdit`](crate::focus::ClassicEdit)), whichever UI Automation provider serves it;
/// any other focus through UI Automation, where one with no text pattern
/// fails at once, naming the element. Either way the text's process ending
/// during the wait fails it.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, the focus has no
/// text or no caret, its process ended, or a read fails.
pub fn caret_offset(want: u32, timeout: Duration) -> io::Result<(u32, Option<String>)> {
    if let Some(edit) = focused_edit() {
        return edit.caret_offset(want, timeout);
    }
    through_uia("CaretOffset", || {
        let automation = automation()?;
        let (focus, pattern) = focused_text_now(&automation)?;
        let (sender, wakes) = mpsc::channel();
        let handlers = text_handlers(&automation, &focus, &sender)?;
        let watch = ProcessWatch::new(process_of(&focus)?, sender)?;
        let mut last = None;
        let met = until_found(
            || {
                while wakes.try_recv().is_ok() {}
                watch.require_running("the focused text")?;
                let offset = read_caret(&pattern)?;
                last = Some(offset);
                Ok((offset == want).then_some(offset))
            },
            &wakes,
            timeout,
        );
        drop(handlers);
        let met = met?.is_some();
        let last = last.ok_or_else(|| io::Error::other("the caret was not read"))?;
        Ok((last, (!met).then(|| ElementFacts::of(&focus).to_string())))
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
pub(crate) fn characters(text: &str) -> io::Result<u32> {
    let count = text.chars().count() - text.matches("\r\n").count();
    u32::try_from(count).map_err(io::Error::other)
}

/// Waits up to `timeout` for the element with the focus to be named `name`,
/// and returns the last name read, with that element's facts when it was
/// not `name`.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached or a read fails.
pub fn focus_named(name: &str, timeout: Duration) -> io::Result<(String, Option<String>)> {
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
        let mut element = None;
        let met = until_found(
            || {
                while wakes.try_recv().is_ok() {}
                // SAFETY: as above.
                let Some(focus) = unless_gone(unsafe { automation.GetFocusedElement() })? else {
                    return Ok(None);
                };
                // SAFETY: as above.
                match unless_gone(unsafe { focus.CurrentName() })? {
                    Some(read) => last = read.to_string(),
                    None => return Ok(None),
                }
                let found = last == name;
                element = Some(focus);
                Ok(found.then_some(()))
            },
            &wakes,
            timeout,
        );
        drop(registered);
        let met = met?.is_some();
        let facts = element
            .filter(|_| !met)
            .map(|focus| ElementFacts::of(&focus).to_string());
        Ok((last, facts))
    })
}

/// What was read, `None` of an element that went while it was read: the
/// focus has moved on, and its next event brings the next read. File Explorer
/// gives the focus for a moment to a placeholder while it loads a folder.
pub(crate) fn unless_gone<T>(read: windows::core::Result<T>) -> io::Result<Option<T>> {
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
