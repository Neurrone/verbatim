//! The focused text, and the last line a text shows.

use std::io;

use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern, UIA_TextPatternId,
};

use super::facts::ElementFacts;
use super::present;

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
