//! Where a caret is in a text, the last line a text shows, and the wait for one.

use std::io;
use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern, UIA_TextPatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{SMTO_ABORTIFHUNG, SendMessageTimeoutW};

use super::facts::ElementFacts;
use super::switcher::present;
use super::watch::ProcessWatch;
use super::{
    FocusHandler, class_name, focus_wake, focused_window, found, through_uia, until_found,
};

/// The screen position of the character on line `line` at `column`, both
/// from zero, of the focused Win32 edit control, as the control gives it:
/// the line's first character's index (`EM_LINEINDEX`), the position of
/// the character `column` past it (`EM_POSFROMCHAR`, packed in its answer
/// as a classic edit control packs it), converted to screen coordinates.
///
/// # Errors
///
/// Returns an error if no window has the focus, it does not answer, or the
/// character is not in its client area.
pub fn edit_character_position(line: u32, column: u32) -> io::Result<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::Controls::{EM_LINEINDEX, EM_POSFROMCHAR};

    let window = focused_window().ok_or_else(|| io::Error::other("no window has the focus"))?;
    let ask = |message: u32, wparam: usize| -> io::Result<usize> {
        let mut answer = 0usize;
        // SAFETY: both messages take plain integers and answer one; nothing
        // points into this process.
        let sent = unsafe {
            SendMessageTimeoutW(
                window,
                message,
                WPARAM(wparam),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                1000,
                Some(&raw mut answer),
            )
        };
        if sent.0 == 0 {
            return Err(io::Error::other(format!(
                "the focused window ({}) did not answer message {message:#x}",
                class_name(window)
            )));
        }
        Ok(answer)
    };
    let start = ask(EM_LINEINDEX, line as usize)?;
    if start.cast_signed() < 0 {
        return Err(io::Error::other(format!(
            "the edit control has no line {line}"
        )));
    }
    let packed = ask(EM_POSFROMCHAR, start + column as usize)?;
    if packed.cast_signed() == -1 {
        return Err(io::Error::other(format!(
            "the character at line {line}, column {column} has no position"
        )));
    }
    // The client coordinates, each a signed 16-bit value in one of the
    // answer's two low words.
    let low = u16::try_from(packed & 0xFFFF).unwrap_or(0);
    let high = u16::try_from((packed >> 16) & 0xFFFF).unwrap_or(0);
    let mut point = POINT {
        x: i32::from(low.cast_signed()),
        y: i32::from(high.cast_signed()),
    };
    // SAFETY: a local conversion of a local point.
    if !unsafe { ClientToScreen(window, &raw mut point) }.as_bool() {
        return Err(io::Error::other(
            "the point could not be converted to the screen",
        ));
    }
    Ok((point.x, point.y))
}

/// The screen position of the character on line `line` at `column`, both
/// from zero, of the focused UI Automation element's text: a range at the
/// text's start moved by `line` lines and then by `column` characters,
/// expanded to its character, and the top left of its first bounding
/// rectangle, each coordinate rounded.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, the focus has no
/// text pattern, the move falls short, or the character has no rectangle.
pub fn uia_character_position(line: u32, column: u32) -> io::Result<(i32, i32)> {
    through_uia("UiaCharacterPosition", || {
        uia_position_through_uia(line, column)
    })
}

/// [`uia_character_position`]'s UI Automation calls.
fn uia_position_through_uia(line: u32, column: u32) -> io::Result<(i32, i32)> {
    use windows::Win32::System::Ole::{
        SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetUBound, SafeArrayUnaccessData,
    };
    use windows::Win32::UI::Accessibility::{
        TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character,
        TextUnit_Line,
    };

    // SAFETY: as in `find_in_foreground`.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: as in `find_in_foreground`.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(io::Error::other)?;
    // SAFETY: plain COM calls on live interfaces.
    let focus = unsafe { automation.GetFocusedElement() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let pattern: IUIAutomationTextPattern = found(
        unsafe { focus.GetCurrentPatternAs(UIA_TextPatternId) },
        "GetCurrentPatternAs for the text pattern",
        || "the focused element has no text pattern".to_owned(),
    )?;
    // SAFETY: as above.
    let range = unsafe { pattern.DocumentRange() }.map_err(io::Error::other)?;
    // SAFETY: as above; the range is collapsed to its start.
    unsafe {
        range.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &range,
            TextPatternRangeEndpoint_Start,
        )
    }
    .map_err(io::Error::other)?;
    for (unit, count, what) in [
        (TextUnit_Line, line, "lines"),
        (TextUnit_Character, column, "characters"),
    ] {
        let count = i32::try_from(count).map_err(io::Error::other)?;
        if count == 0 {
            continue;
        }
        // SAFETY: as above.
        let moved = unsafe { range.Move(unit, count) }.map_err(io::Error::other)?;
        if moved != count {
            return Err(io::Error::other(format!(
                "the text moved {moved} of {count} {what}"
            )));
        }
    }
    // SAFETY: as above.
    unsafe { range.ExpandToEnclosingUnit(TextUnit_Character) }.map_err(io::Error::other)?;
    // SAFETY: as above; the array returned is this call's to destroy.
    let array = unsafe { range.GetBoundingRectangles() }.map_err(io::Error::other)?;
    let rectangle = (|| {
        // SAFETY: a live one-dimensional array of doubles.
        let upper = unsafe { SafeArrayGetUBound(array, 1) }.map_err(io::Error::other)?;
        if upper < 1 {
            return Err(io::Error::other("the character has no bounding rectangle"));
        }
        let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY: as above; `data` is a local the call fills.
        unsafe { SafeArrayAccessData(array, &raw mut data) }.map_err(io::Error::other)?;
        // SAFETY: the array holds at least two doubles, accessed until
        // unaccessed below.
        let pair = unsafe { std::slice::from_raw_parts(data.cast::<f64>(), 2) };
        let (left, top) = (pair[0], pair[1]);
        // SAFETY: accessed above.
        unsafe { SafeArrayUnaccessData(array) }.map_err(io::Error::other)?;
        Ok((left, top))
    })();
    // SAFETY: the array is this call's, and no longer accessed.
    let _ = unsafe { SafeArrayDestroy(array) };
    let (left, top) = rectangle?;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a rounded screen coordinate, saturating if out of range"
    )]
    Ok((left.round() as i32, top.round() as i32))
}

/// Waits up to `timeout` for the last line the focused UI Automation
/// element shows, the last line of its visible text ranges with anything
/// but white space on it, to read `line` once its trailing white space is
/// removed: how a terminal is seen to show a prompt after a flood, read
/// from the terminal itself. Reads once now and again after each of the
/// element's text-changed and text-selection-changed events, which a
/// terminal raises as it writes a row and moves its caret
/// ([`until_found`]); the handlers are added before the first read, so a
/// change after it wakes the wait. Returns whether the line was shown, the
/// last line read, and, when it was not shown, the text element's facts.
/// The terminal's process ending ends the wait at once, as an error.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, the focus has no
/// text pattern, or a read or a handler's registration fails.
pub fn wait_for_last_shown_line(
    line: &str,
    timeout: Duration,
) -> io::Result<(bool, String, Option<String>)> {
    through_uia("WaitForLastShownLine", || {
        last_shown_line_through_uia(line, timeout)
    })
}

/// The last line in `texts`, the text of a terminal's visible ranges in
/// order, with anything but white space on it, its trailing white space
/// and null characters removed; empty when there is none.
fn last_shown_line<S: AsRef<str>>(texts: &[S]) -> String {
    texts
        .iter()
        .flat_map(|text| text.as_ref().lines())
        .map(|row| row.trim_end_matches(|c: char| c.is_whitespace() || c == '\0'))
        .rfind(|row| !row.is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// [`wait_for_last_shown_line`]'s UI Automation calls.
fn last_shown_line_through_uia(
    line: &str,
    timeout: Duration,
) -> io::Result<(bool, String, Option<String>)> {
    // SAFETY: as in `find_in_foreground`.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: as in `find_in_foreground`.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(io::Error::other)?;
    let (focus, pattern) = focused_text(&automation, timeout)?;
    let (sender, wakes) = mpsc::channel();
    let registered = text_handlers(&automation, &focus, &sender)?;
    let watch = ProcessWatch::new(process_of(&focus)?, sender)?;
    let mut last = String::new();
    let shown = until_found(
        || {
            // Every wake waiting is taken by this one read, so a burst of
            // events is answered by one.
            while wakes.try_recv().is_ok() {}
            watch.require_running("the focused text")?;
            // SAFETY: as above.
            let ranges = unsafe { pattern.GetVisibleRanges() }.map_err(io::Error::other)?;
            // SAFETY: as above.
            let count = unsafe { ranges.Length() }.map_err(io::Error::other)?;
            let mut texts = Vec::new();
            for index in 0..count {
                // SAFETY: as above, with an index below the array's length.
                let range = unsafe { ranges.GetElement(index) }.map_err(io::Error::other)?;
                // SAFETY: as above.
                let text = unsafe { range.GetText(-1) }.map_err(io::Error::other)?;
                texts.push(text.to_string());
            }
            last = last_shown_line(&texts);
            Ok((last == line).then_some(()))
        },
        &wakes,
        timeout,
    );
    drop(registered);
    let met = shown?.is_some();
    let element = (!met).then(|| ElementFacts::of(&focus).to_string());
    Ok((met, last, element))
}

/// The process of `element`, as UI Automation reports it.
pub(crate) fn process_of(element: &IUIAutomationElement) -> io::Result<u32> {
    // SAFETY: a plain COM read on a live element.
    let pid = unsafe { element.CurrentProcessId() }.map_err(io::Error::other)?;
    u32::try_from(pid).map_err(io::Error::other)
}

/// The focused element and its text, read once, for a step whose input
/// went to a text the reader already reported focused: a focus without a
/// text pattern then fails at once, naming the element, since waiting
/// cannot give it one.
///
/// # Errors
///
/// Returns an error if the focus cannot be read or has no text pattern.
pub(crate) fn focused_text_now(
    automation: &IUIAutomation,
) -> io::Result<(IUIAutomationElement, IUIAutomationTextPattern)> {
    // SAFETY: plain COM calls on live interfaces, here and below.
    let focus = unsafe { automation.GetFocusedElement() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let pattern = unsafe { focus.GetCurrentPatternAs(UIA_TextPatternId) };
    match present(pattern, "GetCurrentPatternAs for the text pattern")? {
        Some(pattern) => Ok((focus, pattern)),
        None => Err(io::Error::other(format!(
            "the focused element has no text pattern: {}",
            ElementFacts::of(&focus)
        ))),
    }
}

/// Waits up to `timeout` for the focus to be in a text, since a window just
/// brought forward has the focus before its text does, and returns both.
/// A wait that runs out names the element that had the focus last.
fn focused_text(
    automation: &IUIAutomation,
    timeout: Duration,
) -> io::Result<(IUIAutomationElement, IUIAutomationTextPattern)> {
    let (sender, wakes) = mpsc::channel();
    let handler = focus_wake::new(sender);
    // SAFETY: plain COM calls on live interfaces, here and below.
    unsafe { automation.AddFocusChangedEventHandler(None, &handler) }.map_err(io::Error::other)?;
    let _registered = FocusHandler {
        automation,
        handler,
    };
    let mut last = None;
    let text = until_found(
        || {
            // SAFETY: as above.
            let focus = unsafe { automation.GetFocusedElement() }.map_err(io::Error::other)?;
            // SAFETY: as above.
            let pattern = unsafe { focus.GetCurrentPatternAs(UIA_TextPatternId) };
            let pattern = present(pattern, "GetCurrentPatternAs for the text pattern")?;
            if pattern.is_none() {
                last = Some(focus.clone());
            }
            Ok(pattern.map(|pattern| (focus, pattern)))
        },
        &wakes,
        timeout,
    )?;
    text.ok_or_else(|| {
        let facts = last.map_or_else(
            || "no element was read".to_owned(),
            |focus| ElementFacts::of(&focus).to_string(),
        );
        io::Error::other(format!(
            "the focused element has had no text pattern for {timeout:?}; the last: {facts}"
        ))
    })
}

/// Handlers for `element`'s text-changed and text-selection-changed events,
/// until they are dropped, each event sending a wake to `sender`.
pub(crate) fn text_handlers<'a>(
    automation: &'a IUIAutomation,
    element: &'a IUIAutomationElement,
    sender: &mpsc::Sender<()>,
) -> io::Result<Vec<TextHandler<'a>>> {
    use windows::Win32::UI::Accessibility::{
        TreeScope_Subtree, UIA_Text_TextChangedEventId, UIA_Text_TextSelectionChangedEventId,
    };

    let handler = text_wake::new(sender.clone());
    let mut registered = Vec::new();
    for event in [
        UIA_Text_TextChangedEventId,
        UIA_Text_TextSelectionChangedEventId,
    ] {
        // SAFETY: a plain COM call on live interfaces.
        unsafe {
            automation.AddAutomationEventHandler(event, element, TreeScope_Subtree, None, &handler)
        }
        .map_err(io::Error::other)?;
        registered.push(TextHandler {
            automation,
            element,
            event,
            handler: handler.clone(),
        });
    }
    Ok(registered)
}

/// A registered UI Automation event handler, removed on drop.
pub(crate) struct TextHandler<'a> {
    automation: &'a IUIAutomation,
    element: &'a IUIAutomationElement,
    event: windows::Win32::UI::Accessibility::UIA_EVENT_ID,
    handler: windows::Win32::UI::Accessibility::IUIAutomationEventHandler,
}

impl Drop for TextHandler<'_> {
    fn drop(&mut self) {
        // SAFETY: a plain COM call removing the handler this value added.
        if let Err(error) = unsafe {
            self.automation
                .RemoveAutomationEventHandler(self.event, self.element, &self.handler)
        } {
            tracing::warn!(%error, "removing a terminal text handler failed");
        }
    }
}

/// The UI Automation event handler [`wait_for_last_shown_line`] waits on:
/// each event sends one wake, and the waiting thread reads the text
/// itself, so no element crosses threads.
mod text_wake {
    // The `implement` macro's expansion.
    #![allow(clippy::inline_always, clippy::ref_as_ptr)]

    use std::sync::mpsc::Sender;

    use windows::Win32::UI::Accessibility::{
        IUIAutomationElement, IUIAutomationEventHandler, IUIAutomationEventHandler_Impl,
        UIA_EVENT_ID,
    };

    /// A handler that sends a wake to `sender` at each event.
    pub(super) fn new(sender: Sender<()>) -> IUIAutomationEventHandler {
        Waking { sender }.into()
    }

    #[windows_core::implement(IUIAutomationEventHandler)]
    struct Waking {
        sender: Sender<()>,
    }

    impl IUIAutomationEventHandler_Impl for Waking_Impl {
        fn HandleAutomationEvent(
            &self,
            _sender: windows_core::Ref<IUIAutomationElement>,
            _event: UIA_EVENT_ID,
        ) -> windows_core::Result<()> {
            // The receiver is dropped only after the handlers are removed,
            // so a failed send is an event already past the wait.
            let _ = self.sender.send(());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_shown_line_skips_blank_rows_and_trailing_space() {
        let texts = ["flood line 200 one\r\nready> \r\n", "      \r\n\0\0\0", ""];
        assert_eq!(last_shown_line(&texts), "ready>");
    }

    #[test]
    fn the_last_shown_line_reads_rows_from_ranges_of_one_row_each() {
        let texts = ["ready> .\\long.ps1   ", "flood line 1 one   "];
        assert_eq!(last_shown_line(&texts), "flood line 1 one");
    }

    #[test]
    fn a_text_with_nothing_shown_has_no_last_line() {
        assert_eq!(last_shown_line(&["  \r\n", ""]), "");
    }
}
