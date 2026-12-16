//! The checks NVDA makes on a window that has a UIA provider before using
//! that provider (`nvda/source/UIAHandler/utils.py`, reference only): whether
//! a console's provider is the complete one of current Windows. The
//! arbitrator decides which check a window needs and answers the other,
//! whether a list view comes from Windows Forms, from its class name; these
//! read the console's answer.
//!
//! Each answer is `None` when the application did not answer in time, so the
//! caller can ask again rather than keep a verdict a busy application
//! forced, and `Some(false)` for any other failure, as NVDA treats one.

use std::cell::RefCell;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationTextPattern, TreeScope_Children, UIA_AutomationIdPropertyId,
    UIA_FontNameAttributeId, UIA_TextPatternId,
};
use windows::core::BSTR;

use crate::client::Uia;
use crate::element::ElementExt;
use crate::shape::{Cached, ListenerEvent, TextAreaPattern};
use crate::text::{TextPatternExt, TextRangeExt};
use verbatim_windows_calls::failure::{Api, AppFailure, Call, CallError, GoneBy, failure};
use verbatim_windows_calls::gone::UIA_E_ELEMENTNOTAVAILABLE;

thread_local! {
    /// This thread's client, built on first use; `None` again after a failed
    /// build so the next call retries.
    static CLIENT: RefCell<Option<Uia>> = const { RefCell::new(None) };
}

/// Drops this thread's client, if one was built (see
/// [`crate::release_thread_state`]).
pub(crate) fn release_thread_client() {
    let client = CLIENT.with(|cell| cell.borrow_mut().take());
    drop(client);
}

/// Runs `read` with this thread's client, mapping a timeout to `None` and any
/// other failure to `Some(false)`.
fn with_client(read: impl FnOnce(&Uia) -> Call<bool>) -> Option<bool> {
    CLIENT.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Uia::new().ok();
        }
        let uia = slot.as_ref()?;
        answer(read(uia))
    })
}

/// A check's answer: `None` for a timeout or a call not made,
/// `Some(false)` for any other failure.
fn answer(read: Call<bool>) -> Option<bool> {
    match read {
        Ok(answer) => Some(answer),
        Err(CallError::Failed(AppFailure::TimedOut) | CallError::Refused | CallError::Defect) => {
            None
        }
        Err(
            CallError::Gone(_) | CallError::Failed(AppFailure::Unreadable | AppFailure::Code(_)),
        ) => Some(false),
    }
}

/// The automation id of a console's text area, which is not localized.
pub const CONSOLE_TEXT_AREA: &str = "Text Area";

/// Whether the console window `hwnd` has the complete provider of current
/// Windows, which NVDA uses: its text area reports one visible range, and
/// that range reports its font, as a console with formatted text does.
/// Older consoles' providers are incomplete, and NVDA reads them through
/// MSAA. Cross-process, and a connection to the window; an outpost's worker
/// only, on its own application's window.
#[must_use]
pub fn console_reports_formatting(hwnd: isize) -> Option<bool> {
    with_client(|uia| {
        // Nothing of the window's element is read: it is only searched
        // under.
        let window = uia.window_live(hwnd)?;
        reports_formatting(&text_area_under(uia, window.element())?)
    })
}

/// [`console_reports_formatting`] from an element of the console the caller
/// already holds, with no connection to its window
/// (`books/dev/src/explanation/design/listener-without-connections.md`, section 3, step 5): the
/// focus listener's check, from an event's sender, `sender`. The sender is
/// the console's text area, when `automation_id`, its cached automation id,
/// is "Text Area", whose Text pattern its cache holds; else the console
/// window's element, under which the text area is found. Cross-process
/// calls on held elements: two from the text area, four from the window's
/// element, `out_of_time` asked before each, and the check given no
/// answer once it says the caller's time is up. A sender gone before the
/// check (`UIA_E_ELEMENTNOTAVAILABLE`) gets no answer, as a timeout does,
/// rather than excluding a console window that is still there.
#[must_use]
pub fn held_console_reports_formatting(
    uia: &Uia,
    sender: &Cached<ListenerEvent>,
    automation_id: Option<&str>,
    out_of_time: &dyn Fn() -> bool,
) -> Option<bool> {
    // `Ok(None)`: the caller's time ran out before the check finished.
    let read = (|| -> Call<Option<bool>> {
        let pattern = if automation_id == Some(CONSOLE_TEXT_AREA) {
            // A text area without the pattern has no complete provider.
            match sender.narrow::<TextAreaPattern>().read().text {
                Some(pattern) => pattern,
                None => return Ok(Some(false)),
            }
        } else {
            if out_of_time() {
                return Ok(None);
            }
            let text_area = text_area_under(uia, sender.live().element())?;
            if out_of_time() {
                return Ok(None);
            }
            // A text area without the pattern has no complete provider; a
            // failed fetch is judged below as every failed call is.
            match text_area.current_pattern::<IUIAutomationTextPattern>(UIA_TextPatternId)? {
                Some(pattern) => pattern,
                None => return Ok(Some(false)),
            }
        };
        if out_of_time() {
            return Ok(None);
        }
        let ranges = pattern.visible_ranges()?;
        let [range] = ranges.as_slice() else {
            return Ok(Some(false));
        };
        if out_of_time() {
            return Ok(None);
        }
        let font = range.attribute(UIA_FontNameAttributeId)?;
        Ok(Some(font.vt() == VT_BSTR))
    })();
    match read {
        Ok(None) => None,
        Err(CallError::Gone(GoneBy::Answer(code))) if code.get() == UIA_E_ELEMENTNOTAVAILABLE => {
            None
        }
        Ok(Some(answer)) => Some(answer),
        Err(error) => answer(Err(error)),
    }
}

/// The console's text area: the child of `window`, the console window's
/// element, whose automation id is "Text Area". One call.
fn text_area_under(uia: &Uia, window: &IUIAutomationElement) -> Call<IUIAutomationElement> {
    let id = VARIANT::from(BSTR::from(CONSOLE_TEXT_AREA));
    let condition = uia.property_condition(UIA_AutomationIdPropertyId, &id)?;
    // No match: `FindFirst` answers a null element.
    window
        .find_first(TreeScope_Children, &condition)?
        .ok_or_else(|| failure(Api::Uia, E_FAIL.0))
}

/// Whether the console's text area `text_area` reports one visible range,
/// and that range its font: its text pattern, its visible ranges and the
/// first range's font, three calls. A text area without the pattern has no
/// complete provider.
fn reports_formatting(text_area: &IUIAutomationElement) -> Call<bool> {
    match text_area.current_pattern::<IUIAutomationTextPattern>(UIA_TextPatternId)? {
        Some(pattern) => formatting_of(&pattern),
        None => Ok(false),
    }
}

/// [`reports_formatting`] from the text area's Text pattern `pattern`: its
/// visible ranges and the first range's font, two calls.
fn formatting_of(pattern: &IUIAutomationTextPattern) -> Call<bool> {
    let ranges = pattern.visible_ranges()?;
    let [range] = ranges.as_slice() else {
        return Ok(false);
    };
    let font = range.attribute(UIA_FontNameAttributeId)?;
    Ok(font.vt() == VT_BSTR)
}

#[cfg(test)]
mod tests {
    use verbatim_windows_calls::failure::{Api, CallError, failure};
    use windows::Win32::Foundation::{E_ABORT, E_FAIL};
    use windows::Win32::UI::Accessibility::UIA_E_TIMEOUT;

    use super::answer;

    /// A check that timed out says nothing; any other failure is a no.
    #[test]
    fn a_checks_timeout_is_no_answer_and_another_failure_is_a_no() {
        assert_eq!(answer(Ok(true)), Some(true));
        assert_eq!(answer(Ok(false)), Some(false));
        let failed = |code| Err(failure(Api::Uia, code));
        assert_eq!(answer(failed(UIA_E_TIMEOUT.cast_signed())), None);
        assert_eq!(answer(failed(E_FAIL.0)), Some(false));
        assert_eq!(answer(failed(E_ABORT.0)), Some(false));
        assert_eq!(answer(Err(CallError::Refused)), None);
    }
}
