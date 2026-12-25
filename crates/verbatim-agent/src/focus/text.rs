//! Where a caret is in a text, and the last line a text shows.

use std::io;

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
use super::{class_name, focused_window, found, through_uia};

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

/// The last line in `texts`, the text of a terminal's visible ranges in
/// order, with anything but white space on it, its trailing white space
/// and null characters removed; empty when there is none.
pub(crate) fn last_shown_line<S: AsRef<str>>(texts: &[S]) -> String {
    texts
        .iter()
        .flat_map(|text| text.as_ref().lines())
        .map(|row| row.trim_end_matches(|c: char| c.is_whitespace() || c == '\0'))
        .rfind(|row| !row.is_empty())
        .unwrap_or_default()
        .to_owned()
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
