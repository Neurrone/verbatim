//! What a scenario's step waits for in the application itself, read through
//! UI Automation whichever screen reader runs: where the caret is, and
//! which element has the focus. Each is read at once and again at each event that may have
//! changed it ([`Follower`]).

mod follower;

use std::io;
use std::time::{Duration, Instant};

use verbatim_uia::{ById, variant_i32, variant_string};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationTextPattern, IUIAutomationTextRange,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, UIA_E_ELEMENTNOTAVAILABLE,
    UIA_E_TIMEOUT, UIA_NamePropertyId, UIA_NativeWindowHandlePropertyId, UIA_ProcessIdPropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
use windows::core::{BSTR, HRESULT};

pub(crate) use follower::Follower;

use crate::desktop;
use crate::focus::{
    ElementFacts, await_focused_window, focused_edit, found, last_shown_line, through_uia,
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
/// step's input went to a text the reader already reported focused, or brought its
/// window forward, so the focus is taken once the window in front has given it. A focused classic edit control is read by its own
/// messages ([`ClassicEdit`](crate::focus::ClassicEdit)), whichever UI Automation provider serves it;
/// any other focus through UI Automation, where one with no text pattern
/// fails at once, naming the element. Either way the text's process ending
/// during the wait fails it. The two waits share the one `timeout`, so that the
/// answer comes before the client stops reading for it.
///
/// # Errors
///
/// Returns an error if the focus has no text or no caret, its process ended,
/// or a read fails.
pub(crate) fn caret_offset(
    follower: &mut Follower,
    want: u32,
    timeout: Duration,
) -> io::Result<(u32, Option<String>)> {
    // A window that never gives it is read through UI Automation all the same.
    let deadline = Instant::now() + timeout;
    let _ = await_focused_window(timeout)?;
    let left = deadline.saturating_duration_since(Instant::now());
    if let Some(edit) = focused_edit() {
        return edit.caret_offset(want, left);
    }
    through_uia("CaretOffset", || {
        let mut last = None;
        let met = follower.until(left, |follower| {
            let text = follower.text_now()?;
            text.require_running()?;
            let offset = read_caret(&text.pattern)?;
            last = Some(offset);
            Ok((offset == want).then_some(()))
        })?;
        let last = last.ok_or_else(|| io::Error::other("the caret was not read"))?;
        Ok((last, unmet(follower, met)))
    })
}

/// The focused element's facts, of a wait that ended unmet.
fn unmet(follower: &Follower, met: Option<()>) -> Option<String> {
    match met {
        Some(()) => None,
        None => follower
            .focus()
            .map(|focus| ElementFacts::of(focus.element()).to_string()),
    }
}

/// Waits up to `timeout` for the last line the focused element shows to be
/// `line`: the last line with anything on it of its visible ranges, its
/// trailing space aside. Returns whether it was, the last one read, and the
/// element's facts when it was not. A focus with no text is waited past.
///
/// # Errors
///
/// Returns an error if no focus had a text, its process ended, or a read
/// fails.
pub(crate) fn wait_for_last_shown_line(
    follower: &mut Follower,
    line: &str,
    timeout: Duration,
) -> io::Result<(bool, String, Option<String>)> {
    through_uia("WaitForLastShownLine", || {
        let mut last = None;
        let met = follower.until(timeout, |follower| {
            let Some(text) = follower.text()? else {
                return Ok(None);
            };
            text.require_running()?;
            let shown = shown_line(&text.pattern)?;
            let met = (shown == line).then_some(());
            last = Some(shown);
            Ok(met)
        })?;
        let facts = unmet(follower, met);
        match last {
            Some(last) => Ok((met.is_some(), last, facts)),
            None => Err(io::Error::other(format!(
                "the focused element has had no text pattern for {timeout:?}; the last: {}",
                facts.as_deref().unwrap_or("no element was read")
            ))),
        }
    })
}

fn shown_line(pattern: &IUIAutomationTextPattern) -> io::Result<String> {
    // SAFETY: plain COM calls on live interfaces, here and below.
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
    Ok(last_shown_line(&texts))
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
/// not `name`. The name that came with the focus event is taken when it is
/// `name`, so a program that hangs as it gives the focus is asked nothing;
/// any other is read again, since a control may be renamed after its event.
/// One of a process in `still`, which the agent suspended, is waited past: the
/// read would fail only at UI Automation's timeout of 20 seconds.
///
/// # Errors
///
/// Returns an error if a read fails.
pub(crate) fn focus_named(
    follower: &mut Follower,
    name: &str,
    still: &[u32],
    timeout: Duration,
) -> io::Result<(String, Option<String>)> {
    through_uia("FocusNamed", || {
        let mut last = String::new();
        let met = follower.until(timeout, |follower| {
            let Some(focus) = follower.focus() else {
                return Ok(None);
            };
            let cached = |id| focus.cached_or_default(id).ok();
            let cached_name =
                cached(UIA_NamePropertyId.0).map(|name| variant_string(&name).unwrap_or_default());
            if cached_name.is_some_and(|cached| cached == name) {
                name.clone_into(&mut last);
                return Ok(Some(()));
            }
            let process = cached(UIA_ProcessIdPropertyId.0).and_then(|id| variant_i32(&id));
            if process.is_some_and(|process| still.contains(&process.cast_unsigned())) {
                return Ok(None);
            }
            let Some(read) = name_now(focus, follower.least_timeout())? else {
                return Ok(None);
            };
            last = read.to_string();
            Ok((last == name).then_some(()))
        })?;
        Ok((last, unmet(follower, met)))
    })
}

/// Waits up to `timeout` for the switch away from `left` to have ended: another
/// window is in front, and the latest focus event is of a control in it
/// ([`is_control_of`]). A wait for the focus after the switch back
/// ([`focus_named`]) then finds only an event that came since, never the one from
/// before the switch.
///
/// # Errors
///
/// Returns an error if the event handlers are gone.
pub(crate) fn focus_left(
    follower: &mut Follower,
    left: u64,
    timeout: Duration,
) -> io::Result<bool> {
    through_uia("FocusLeft", || {
        let met = follower.until(timeout, |follower| {
            Ok(follower.focus().and_then(|focus| {
                let front = desktop::front_other_than(left)?;
                let process = focus.cached_or_default(UIA_ProcessIdPropertyId.0).ok();
                let process = process.and_then(|id| variant_i32(&id))?.cast_unsigned();
                is_control_of(process, own_window(focus), front).then_some(())
            }))
        })?;
        Ok(met.is_some())
    })
}

/// Whether the focus of `process`, on an element whose own window is `window`,
/// is on a control of the window in `front`, given with its process, and not on
/// that window itself: a window takes the focus first and gives it to
/// a control then, which may have a window of its own or none.
fn is_control_of(process: u32, window: Option<HWND>, (front, owner): (HWND, u32)) -> bool {
    process == owner && window != Some(front)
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

/// The name of `focus` as it is now, and `None` of one that went while it was read;
/// `least` is the shorter of its client's timeouts. A read cut short is logged with
/// what came with the focus's event, which costs no call.
fn name_now(focus: &ById, least: Duration) -> io::Result<Option<BSTR>> {
    let asked = Instant::now();
    // SAFETY: a plain COM call on a live interface.
    let read = unsafe { focus.element().CurrentName() };
    let took = asked.elapsed();
    let window = own_window(focus);
    let cut = read.as_ref().err().and_then(|error| {
        cut_short(error, took, least, || {
            // SAFETY: a plain query of any window handle.
            window.is_some_and(|window| !unsafe { IsWindow(Some(window)) }.as_bool())
        })
    });
    let Some(cut) = cut else {
        return unless_gone(read);
    };
    let cached = |id| focus.cached_or_default(id).ok();
    let name = cached(UIA_NamePropertyId.0).and_then(|name| variant_string(&name));
    let process = cached(UIA_ProcessIdPropertyId.0).and_then(|id| variant_i32(&id));
    match cut {
        CutShort::Early => tracing::info!(
            ?took,
            ?least,
            ?name,
            ?process,
            ?window,
            "the read of the focus's name ended with the timeout code before any timeout had passed"
        ),
        CutShort::WindowWent => tracing::info!(
            ?took,
            ?least,
            ?name,
            ?process,
            ?window,
            "the focus's window went as its name was read"
        ),
    }
    Ok(None)
}

/// What tells that UI Automation's timeout code is of a read cut short.
#[derive(Debug, PartialEq, Eq)]
enum CutShort {
    /// It came before either of the client's timeouts had passed.
    Early,
    /// The element's own window is no more.
    WindowWent,
}

/// What tells that a read that ended with `error` was cut short, if it was: UI
/// Automation answered it with its timeout code though it `took` less than `least`,
/// the shorter of the client's timeouts, or when the element's window `went`. It
/// answers a read that its window's destruction cuts short with this code or with
/// that of an element that went ([`unless_gone`]): as Escape closes Notepad's Open
/// dialog, the read of the dialog's focused control has ended with this one, and so
/// has a read as Enter on an item closes Verbatim's menu, whose items have no window
/// of their own to ask after. Of a window still there, after a whole timeout, it is a
/// failure, as every other code is.
fn cut_short(
    error: &windows::core::Error,
    took: Duration,
    least: Duration,
    went: impl FnOnce() -> bool,
) -> Option<CutShort> {
    if error.code() != HRESULT(UIA_E_TIMEOUT.cast_signed()) {
        None
    } else if took < least {
        Some(CutShort::Early)
    } else {
        went().then_some(CutShort::WindowWent)
    }
}

/// The window that came with `focus`'s event as its own; none of an element with
/// no window of its own.
fn own_window(focus: &ById) -> Option<HWND> {
    let cached = focus.cached_or_default(UIA_NativeWindowHandlePropertyId.0);
    let handle = cached.ok().and_then(|handle| variant_i32(&handle))?;
    // Windows' handles are 32 bits, which UI Automation gives as a number.
    let window = HWND(std::ptr::with_exposed_provenance_mut(
        usize::try_from(handle.cast_unsigned()).unwrap_or_default(),
    ));
    (!window.is_invalid()).then_some(window)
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
    fn a_timeout_is_waited_past_only_when_it_came_early_or_the_window_went() {
        const LEAST: Duration = Duration::from_secs(2);
        let cut = |code: HRESULT, took, went| cut_short(&code.into(), took, LEAST, || went);
        let timeout = HRESULT(UIA_E_TIMEOUT.cast_signed());
        assert_eq!(cut(timeout, LEAST, true), Some(CutShort::WindowWent));
        let early = Duration::from_millis(1_999);
        assert_eq!(cut(timeout, early, false), Some(CutShort::Early));
        assert_eq!(cut(timeout, LEAST, false), None);
        assert_eq!(cut(E_FAIL, Duration::ZERO, true), None);
    }

    /// The taskbar's focus events as GitHub's runner recorded them: a page in
    /// Edge had the focus, then the taskbar, and then its Start button.
    #[test]
    fn a_switch_away_has_ended_once_a_control_of_the_window_in_front_has_the_focus() {
        let window = |handle| HWND(std::ptr::with_exposed_provenance_mut(handle));
        let taskbar = (window(196_738), 1904);
        assert!(!is_control_of(9008, None, taskbar), "the page");
        assert!(
            !is_control_of(1904, Some(taskbar.0), taskbar),
            "the taskbar"
        );
        assert!(is_control_of(1904, None, taskbar), "its Start button");
        let list = Some(window(65_700));
        assert!(
            is_control_of(1904, list, taskbar),
            "a control with a window"
        );
    }

    #[test]
    fn a_lines_end_is_one_character_however_it_is_written() {
        for text in ["a\r\nb", "a\nb", "a\rb"] {
            assert_eq!(characters(text).expect("counts"), 3, "{text:?}");
        }
    }
}
