//! The focused object as MSAA reports it, for
//! [`Request::FocusedElement`](crate::protocol::Request::FocusedElement):
//! state a test reads independently of the screen reader under test, such
//! as which item of the desktop has the focus, to fix what it expects the
//! screen reader to say before it says it. Three requests need facts only
//! UI Automation has and keep it: [`focus_by_automation_id`],
//! [`controlled_items`], and [`name_by_automation_id`]
//! (`books/dev/src/explanation/design/listener-without-connections.md`, section 4.5).

use std::io;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, IDispatch,
};
use windows::Win32::System::Variant::{VARIANT, VT_EMPTY, VT_I4};
use windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, CUIAutomation, IAccessible, IUIAutomation, IUIAutomationElement,
    IUIAutomationFocusChangedEventHandler, IUIAutomationTextPattern, IUIAutomationTreeWalker,
    TreeScope_Children, TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_SizeOfSetPropertyId,
    UIA_TextPatternId, WindowFromAccessibleObject,
};
use windows::Win32::UI::Controls::{LVM_GETITEMCOUNT, LVM_GETNEXTITEM, LVNI_FOCUSED};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, GUITHREADINFO, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
    OBJID_CLIENT, SMTO_ABORTIFHUNG, STATE_SYSTEM_SELECTABLE, STATE_SYSTEM_SELECTED,
    SendMessageTimeoutW,
};
use windows::core::{BSTR, Interface};

use crate::protocol::{FocusedElement, ListPosition, SwitcherItem};

/// How long [`list_view_position`] waits for the list view to answer each
/// of its messages.
const LIST_VIEW_LIMIT_MS: u32 = 1000;

/// Once [`focused_element`] has followed the focus into more windows than
/// this, it stops and reads the window it has reached.
const FOCUS_HOPS: u32 = 4;

/// `result`, a UI Automation lookup, with windows-core's answer for a null
/// result (an empty error, `S_OK`) read as `missing`, and any other error
/// reported with its HRESULT and message as `what` failing, so a failed
/// call is never taken for an element that is not there.
pub(crate) fn found<T>(
    result: windows::core::Result<T>,
    what: &str,
    missing: impl FnOnce() -> String,
) -> io::Result<T> {
    result.map_err(|error| {
        if error.code().0 == 0 {
            io::Error::other(missing())
        } else {
            io::Error::other(format!(
                "{what} failed with {:#010x}: {}",
                error.code().0,
                error.message()
            ))
        }
    })
}

/// Focuses the first element of the foreground window whose UI Automation
/// identifier is `automation_id`, with UI Automation's `SetFocus`, which
/// injects no input, and returns how many children it has.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, there is no
/// foreground window, no such element is found, or it refuses the focus.
pub fn focus_by_automation_id(automation_id: &str) -> io::Result<u32> {
    through_uia("FocusByAutomationId", || focus_through_uia(automation_id))
}

/// [`focus_by_automation_id`]'s UI Automation calls.
fn focus_through_uia(automation_id: &str) -> io::Result<u32> {
    let (automation, element) = find_in_foreground(automation_id)?;
    // SAFETY: plain COM calls on live interfaces.
    unsafe { element.SetFocus() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let any = unsafe { automation.CreateTrueCondition() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let children =
        unsafe { element.FindAll(TreeScope_Children, &any) }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let count = unsafe { children.Length() }.map_err(io::Error::other)?;
    u32::try_from(count).map_err(io::Error::other)
}

/// Of the first element the focused element's UI Automation
/// `ControllerFor` relation names, the size of the set its first child
/// reports (its `SizeOfSet` property, the count a screen reader says "of
/// N" from) and the names of its first `names` children.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, nothing has the
/// focus, the focused element controls nothing, or the controlled
/// element's first child reports no set size.
pub fn controlled_items(names: u32) -> io::Result<(u32, Vec<String>)> {
    through_uia("ControlledItems", || controlled_through_uia(names))
}

/// The first element of the foreground window whose UI Automation
/// identifier is `automation_id`, with the UI Automation client that found
/// it.
fn find_in_foreground(automation_id: &str) -> io::Result<(IUIAutomation, IUIAutomationElement)> {
    // SAFETY: as in `focused_element`.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: as in `focused_element`.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(io::Error::other)?;
    // SAFETY: no preconditions.
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return Err(io::Error::other("there is no foreground window"));
    }
    // SAFETY: plain COM calls on live interfaces.
    let root = unsafe { automation.ElementFromHandle(window) }.map_err(io::Error::other)?;
    let value = VARIANT::from(BSTR::from(automation_id));
    // SAFETY: as above.
    let condition =
        unsafe { automation.CreatePropertyCondition(UIA_AutomationIdPropertyId, &value) }
            .map_err(io::Error::other)?;
    // SAFETY: as above.
    let element = found(
        unsafe { root.FindFirst(TreeScope_Descendants, &condition) },
        &format!("FindFirst for the identifier {automation_id:?}"),
        || format!("no element of the foreground window has the identifier {automation_id:?}"),
    )?;
    Ok((automation, element))
}

/// [`controlled_items`]' UI Automation calls.
fn controlled_through_uia(names: u32) -> io::Result<(u32, Vec<String>)> {
    // SAFETY: as in `focused_element`.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: as in `focused_element`.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(io::Error::other)?;
    // SAFETY: plain COM calls on live interfaces.
    let focus = unsafe { automation.GetFocusedElement() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let controlled = unsafe { focus.CurrentControllerFor() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let length = unsafe { controlled.Length() }.map_err(io::Error::other)?;
    if length == 0 {
        return Err(io::Error::other("the focused element controls nothing"));
    }
    // SAFETY: as above, with an index inside the array.
    let list = unsafe { controlled.GetElement(0) }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let any = unsafe { automation.CreateTrueCondition() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let children = unsafe { list.FindAll(TreeScope_Children, &any) }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let realized = unsafe { children.Length() }.map_err(io::Error::other)?;
    if realized == 0 {
        return Err(io::Error::other("the controlled element has no children"));
    }
    // SAFETY: as above, with an index inside the array.
    let first = unsafe { children.GetElement(0) }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let size = unsafe { first.GetCurrentPropertyValue(UIA_SizeOfSetPropertyId) }
        .map_err(io::Error::other)?;
    let count = i32::try_from(&size)
        .ok()
        .and_then(|size| u32::try_from(size).ok())
        .filter(|&size| size > 0)
        .ok_or_else(|| {
            io::Error::other("the controlled element's first child reports no set size")
        })?;
    let shown = realized.min(i32::try_from(names).map_err(io::Error::other)?);
    let mut read = Vec::new();
    for index in 0..shown {
        // SAFETY: as above, with an index inside the array.
        let child = unsafe { children.GetElement(index) }.map_err(io::Error::other)?;
        // SAFETY: as above.
        let name = unsafe { child.CurrentName() }.map_err(io::Error::other)?;
        read.push(name.to_string());
    }
    Ok((count, read))
}

/// The name of the first element of the foreground window whose UI
/// Automation identifier is `automation_id`, read without focusing it.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, there is no
/// foreground window, or no such element is found.
pub fn name_by_automation_id(automation_id: &str) -> io::Result<String> {
    through_uia("NameByAutomationId", || {
        let (_, element) = find_in_foreground(automation_id)?;
        // SAFETY: a plain COM call on a live interface.
        let name = unsafe { element.CurrentName() }.map_err(io::Error::other)?;
        Ok(name.to_string())
    })
}

/// How long one of the agent's UI Automation requests may take before it
/// is logged as slow: UIA's default connection timeout, which these
/// requests' client leaves as it is.
const SLOW_UIA_REQUEST: std::time::Duration = std::time::Duration::from_secs(2);

/// Runs `read`, one of the requests that keep UI Automation, and logs
/// how long it took, at warn when it took [`SLOW_UIA_REQUEST`] or longer,
/// so the scenarios that use them can count the agent's slow answers apart
/// from Verbatim's (`books/dev/src/explanation/design/listener-without-connections.md`, section
/// 4.5).
pub(crate) fn through_uia<T>(request: &str, read: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let started = std::time::Instant::now();
    let answer = read();
    let elapsed_ms = started.elapsed().as_millis();
    if started.elapsed() >= SLOW_UIA_REQUEST {
        tracing::warn!(
            request,
            elapsed_ms,
            ok = answer.is_ok(),
            "a slow UI Automation request"
        );
    } else {
        tracing::info!(
            request,
            elapsed_ms,
            ok = answer.is_ok(),
            "a UI Automation request"
        );
    }
    answer
}

/// The focused object's name, its position in its list when it is an item
/// of a Win32 list view, and whether it is selected, when it can be, read
/// through MSAA (`books/dev/src/explanation/design/listener-without-connections.md`, decision
/// 10): the window with the keyboard focus of the thread in the foreground,
/// its client object (`AccessibleObjectFromWindow`), and the child its
/// `accFocus` names, followed into the window of an object it names. The desktop's list, which every scenario reads at its
/// start, is a comctl32 list view with no UIA provider, so MSAA reads it
/// as Verbatim does, and no UIA connection is made into File Explorer.
///
/// # Errors
///
/// Returns an error if no window has the keyboard focus, or its accessible
/// object, the focused object's name, or its state cannot be read: a
/// failed read is never taken for an empty name or no state.
pub fn focused_element() -> io::Result<FocusedElement> {
    // SAFETY: initializes COM for this connection's thread, which the
    // marshaling of a cross-process `IAccessible` needs; a thread already
    // initialized in the same mode is fine.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut window = focused_window().ok_or_else(|| io::Error::other("no window has the focus"))?;
    // The focus window's client, and the object its `accFocus` names. A
    // focus window's client can name a child object in a window of its own
    // as its focus, as the desktop's `SHELLDLL_DefView` names its list
    // while the keyboard focus is still on it, just after a dialog closes:
    // that window is then read the same way, a few windows deep at most.
    let mut hops = 0;
    let mut hop_limit = false;
    let (object, child, focus) = loop {
        let client = client_of(window)?;
        // SAFETY: a plain cross-process call on a live object.
        let object = match focus_answer(unsafe { client.accFocus() })? {
            FocusAnswer::Child(child) => break (client, child, "a child"),
            FocusAnswer::Client => break (client, CHILDID_SELF.cast_signed(), "the client"),
            FocusAnswer::Object(object) => object,
        };
        let mut inner = HWND::default();
        // SAFETY: `object` is a live accessible object; `inner` is a local
        // the call fills.
        let found = unsafe { WindowFromAccessibleObject(&object, Some(&raw mut inner)) };
        hops += 1;
        if found.is_err() || inner.is_invalid() || inner == window {
            break (object, CHILDID_SELF.cast_signed(), "an object");
        }
        // The object is in `inner`, which its position is read from too.
        window = inner;
        if hops > FOCUS_HOPS {
            hop_limit = true;
            break (object, CHILDID_SELF.cast_signed(), "an object");
        }
    };
    let child = VARIANT::from(child);
    // SAFETY: as above.
    let name = unsafe { object.get_accName(&child) }
        .map(|name| name.to_string())
        .map_err(|error| {
            io::Error::other(format!(
                "the focused object's name could not be read (get_accName, in a window of class {:?}): {error}",
                class_name(window)
            ))
        })?;
    // SAFETY: as above.
    let state = unsafe { object.get_accState(&child) }.map_err(|error| {
        io::Error::other(format!(
            "the focused object's state could not be read (get_accState, in a window of class {:?}): {error}",
            class_name(window)
        ))
    })?;
    let state = i32::try_from(&state)
        .ok()
        .and_then(|state| u32::try_from(state).ok())
        .ok_or_else(|| {
            io::Error::other(format!(
                "the focused object's state (get_accState) is not a number: {state:?}"
            ))
        })?;
    let selected =
        (state & STATE_SYSTEM_SELECTABLE != 0).then_some(state & STATE_SYSTEM_SELECTED != 0);
    let position = list_view_position(window, hop_limit);
    tracing::info!(
        window = window.0 as isize,
        class = class_name(window),
        focus,
        name,
        ?position,
        ?selected,
        "the focused object, read through MSAA"
    );
    Ok(FocusedElement {
        name,
        position,
        selected,
    })
}

/// What a client's `accFocus` names as the focus.
enum FocusAnswer {
    /// A child of the client, by its id.
    Child(i32),
    /// An object of its own, which may be in a window of its own.
    Object(IAccessible),
    /// The client itself, answered as no value (`VT_EMPTY`).
    Client,
}

/// The client's `accFocus` answer `focus` as what it names.
///
/// # Errors
///
/// Returns an error if the call failed, or its answer is neither a child's
/// id, an accessible object, nor no value: a failed read is never taken
/// for the client itself.
fn focus_answer(focus: windows::core::Result<VARIANT>) -> io::Result<FocusAnswer> {
    let focus = focus.map_err(|error| {
        io::Error::other(format!(
            "the focus window's client did not answer accFocus: {error}"
        ))
    })?;
    if focus.vt() == VT_EMPTY {
        return Ok(FocusAnswer::Client);
    }
    if focus.vt() == VT_I4 {
        return i32::try_from(&focus)
            .map(FocusAnswer::Child)
            .map_err(io::Error::other);
    }
    IDispatch::try_from(&focus)
        .and_then(|dispatch| dispatch.cast::<IAccessible>())
        .map(FocusAnswer::Object)
        .map_err(|error| {
            io::Error::other(format!(
                "accFocus answered no child, object or empty value ({:?}): {error}",
                focus.vt()
            ))
        })
}

/// `window`'s client object (`AccessibleObjectFromWindow`).
fn client_of(window: HWND) -> io::Result<IAccessible> {
    let mut client: Option<IAccessible> = None;
    // SAFETY: `client` is a local the call fills with the window's client
    // object; the interface id matches its type.
    unsafe {
        AccessibleObjectFromWindow(
            window,
            OBJID_CLIENT.0.cast_unsigned(),
            &IAccessible::IID,
            (&raw mut client).cast(),
        )
    }
    .map_err(io::Error::other)?;
    client.ok_or_else(|| io::Error::other("the focus window has no client"))
}

/// `window`'s class name, empty when it cannot be read. Local.
fn class_name(window: HWND) -> String {
    let mut class = [0u16; 64];
    // SAFETY: `class` is a local buffer of the length passed.
    let length = unsafe { GetClassNameW(window, &mut class) };
    usize::try_from(length).map_or_else(
        |_| String::new(),
        |length| String::from_utf16_lossy(&class[..length]),
    )
}

/// The window with the keyboard focus of the thread in the foreground,
/// else its active window (`GetGUIThreadInfo`, local).
fn focused_window() -> Option<HWND> {
    let mut info = GUITHREADINFO {
        cbSize: u32::try_from(size_of::<GUITHREADINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `info` is a local with `cbSize` set, which the call fills in.
    unsafe { GetGUIThreadInfo(0, &raw mut info) }.ok()?;
    [info.hwndFocus, info.hwndActive]
        .into_iter()
        .find(|window| !window.is_invalid())
}

/// The focused item's position in the list view `window`, counting from
/// one, and how many items it has, from the list view's own messages
/// (`LVM_GETNEXTITEM` for the focused item, `LVM_GETITEMCOUNT`), or why
/// there is none: `window` is not a list view (`hop_limit` saying the
/// focus was followed as far as the agent follows it), has no focused
/// item, or does not answer within [`LIST_VIEW_LIMIT_MS`].
fn list_view_position(window: HWND, hop_limit: bool) -> ListPosition {
    let class = class_name(window);
    if class != "SysListView32" {
        return ListPosition::NotListView { class, hop_limit };
    }
    let ask = |message: u32, name: &str, wparam: usize, lparam: isize| {
        let mut answer = 0usize;
        // SAFETY: the list view's messages take plain integers and answer
        // one; nothing points into this process.
        let sent = unsafe {
            SendMessageTimeoutW(
                window,
                message,
                WPARAM(wparam),
                LPARAM(lparam),
                SMTO_ABORTIFHUNG,
                LIST_VIEW_LIMIT_MS,
                Some(&raw mut answer),
            )
        };
        if sent.0 == 0 {
            Err(ListPosition::NotAnswering {
                message: name.to_owned(),
                limit_ms: u64::from(LIST_VIEW_LIMIT_MS),
                error: windows::core::Error::from_thread().message(),
            })
        } else {
            Ok(answer.cast_signed())
        }
    };
    let read = || -> Result<ListPosition, ListPosition> {
        let flags = isize::try_from(LVNI_FOCUSED).unwrap_or_default();
        let focused = ask(LVM_GETNEXTITEM, "LVM_GETNEXTITEM", usize::MAX, flags)?;
        let Some(index) = i32::try_from(focused).ok().filter(|index| *index >= 0) else {
            return Ok(ListPosition::NoFocusedItem);
        };
        let count = ask(LVM_GETITEMCOUNT, "LVM_GETITEMCOUNT", 0, 0)?;
        Ok(ListPosition::At {
            position: index + 1,
            count: i32::try_from(count).unwrap_or(i32::MAX),
        })
    };
    read().unwrap_or_else(|failure| failure)
}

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

    // SAFETY: as in `focused_element`.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: as in `focused_element`.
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
/// change after it wakes the wait. Returns whether the line was shown and
/// the last line read.
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, the focus has no
/// text pattern, or a read or a handler's registration fails.
pub fn wait_for_last_shown_line(line: &str, timeout: Duration) -> io::Result<(bool, String)> {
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
fn last_shown_line_through_uia(line: &str, timeout: Duration) -> io::Result<(bool, String)> {
    // SAFETY: as in `focused_element`.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: as in `focused_element`.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(io::Error::other)?;
    let (focus, pattern) = focused_text(&automation, timeout)?;
    let (registered, wakes) = text_handlers(&automation, &focus)?;
    let mut last = String::new();
    let shown = until_found(
        || {
            // Every wake waiting is taken by this one read, so a burst of
            // events is answered by one.
            while wakes.try_recv().is_ok() {}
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
    Ok((shown?.is_some(), last))
}

/// Waits up to `timeout` for the focus to be in a text, since a window just
/// brought forward has the focus before its text does, and returns both.
pub(crate) fn focused_text(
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
    let text = until_found(
        || {
            // SAFETY: as above.
            let focus = unsafe { automation.GetFocusedElement() }.map_err(io::Error::other)?;
            // SAFETY: as above.
            let pattern = unsafe { focus.GetCurrentPatternAs(UIA_TextPatternId) };
            let pattern = present(pattern, "GetCurrentPatternAs for the text pattern")?;
            Ok(pattern.map(|pattern| (focus, pattern)))
        },
        &wakes,
        timeout,
    )?;
    text.ok_or_else(|| {
        io::Error::other(format!(
            "the focused element has had no text pattern for {timeout:?}"
        ))
    })
}

/// Handlers for `element`'s text-changed and text-selection-changed events,
/// until they are dropped, and the wake each event sends.
pub(crate) fn text_handlers<'a>(
    automation: &'a IUIAutomation,
    element: &'a IUIAutomationElement,
) -> io::Result<(Vec<TextHandler<'a>>, mpsc::Receiver<()>)> {
    use windows::Win32::UI::Accessibility::{
        TreeScope_Subtree, UIA_Text_TextChangedEventId, UIA_Text_TextSelectionChangedEventId,
    };

    let (sender, wakes) = mpsc::channel();
    let handler = text_wake::new(sender);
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
    Ok((registered, wakes))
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

/// Every item of the Alt+Tab switcher's list, read through UI Automation
/// while the switcher is open, in the list's order: its name, its grid row
/// and column, each from one, its position in the list, from one, and the
/// list's size. The switcher's window is in front before its list exists,
/// so the read first waits up to `timeout`, on UI Automation's focus
/// events ([`until_found`]), for the keyboard focus to be an item of the
/// list, an element whose raw-view parent has the automation id
/// `SwitchItemListControl`: the focus Verbatim says the item from. The
/// items, that parent's children, are then read one property at a time:
/// the agent is the harness's own reader, apart from Verbatim's shapes
/// (`books/dev/src/explanation/design/uia-shapes.md`).
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, no item of the
/// switcher's list has the focus within `timeout`, or an item reports no
/// row, column or position.
pub fn switcher_items(timeout: Duration) -> io::Result<Vec<SwitcherItem>> {
    through_uia("SwitcherItems", || switcher_items_through_uia(timeout))
}

/// Waits up to `timeout` for `read` to find what it looks for: reads once
/// now and again after each wake on `wakes`, and returns what it found, or
/// `None` once `timeout` has passed with no wake that found it. The waker
/// is installed before the call, so a change before the first read is
/// seen by that read and one after it wakes the wait. An error from `read`
/// ends the wait with that error.
pub(crate) fn until_found<T>(
    mut read: impl FnMut() -> io::Result<Option<T>>,
    wakes: &mpsc::Receiver<()>,
    timeout: Duration,
) -> io::Result<Option<T>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(found) = read()? {
            return Ok(Some(found));
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match wakes.recv_timeout(left) {
            Ok(()) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("the focus event handler is gone"));
            }
        }
    }
}

/// The UI Automation focus-changed handler [`switcher_items`] waits on:
/// each focus event sends one wake, and the waiting thread reads the focus
/// itself, so no element crosses threads.
pub(crate) mod focus_wake {
    // The `implement` macro's expansion.
    #![allow(clippy::inline_always, clippy::ref_as_ptr)]

    use std::sync::mpsc::Sender;

    use windows::Win32::UI::Accessibility::{
        IUIAutomationElement, IUIAutomationFocusChangedEventHandler,
        IUIAutomationFocusChangedEventHandler_Impl,
    };

    /// A handler that sends a wake to `sender` at each focus event.
    pub(crate) fn new(sender: Sender<()>) -> IUIAutomationFocusChangedEventHandler {
        Waking { sender }.into()
    }

    #[windows_core::implement(IUIAutomationFocusChangedEventHandler)]
    struct Waking {
        sender: Sender<()>,
    }

    impl IUIAutomationFocusChangedEventHandler_Impl for Waking_Impl {
        fn HandleFocusChangedEvent(
            &self,
            _sender: windows_core::Ref<IUIAutomationElement>,
        ) -> windows_core::Result<()> {
            // The receiver is dropped only after the handler is removed,
            // so a failed send is an event already past the wait.
            let _ = self.sender.send(());
            Ok(())
        }
    }
}

/// A registered focus-changed handler, removed on drop.
pub(crate) struct FocusHandler<'a> {
    pub(crate) automation: &'a IUIAutomation,
    pub(crate) handler: IUIAutomationFocusChangedEventHandler,
}

impl Drop for FocusHandler<'_> {
    fn drop(&mut self) {
        // SAFETY: a plain COM call removing the handler this value added.
        if let Err(error) = unsafe {
            self.automation
                .RemoveFocusChangedEventHandler(&self.handler)
        } {
            tracing::warn!(%error, "removing the switcher's focus handler failed");
        }
    }
}

/// `result`, a UI Automation read that answers a null element when there
/// is none, as `None` then, and any other error reported with its HRESULT
/// and message as `what` failing.
fn present<T>(result: windows::core::Result<T>, what: &str) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code().0 == 0 => Ok(None),
        Err(error) => Err(io::Error::other(format!(
            "{what} failed with {:#010x}: {}",
            error.code().0,
            error.message()
        ))),
    }
}

/// The switcher's list, when the item with the keyboard focus has it as
/// its raw-view parent, found by its automation id
/// `SwitchItemListControl`; otherwise `None`, with `seen` set to what has
/// the focus, for the error if the wait runs out.
fn focused_switcher_list(
    automation: &IUIAutomation,
    walker: &IUIAutomationTreeWalker,
    seen: &mut String,
) -> io::Result<Option<IUIAutomationElement>> {
    // SAFETY: plain COM calls on live interfaces.
    let Some(focus) = present(
        unsafe { automation.GetFocusedElement() },
        "GetFocusedElement",
    )?
    else {
        "nothing".clone_into(seen);
        return Ok(None);
    };
    // SAFETY: as above.
    let name = unsafe { focus.CurrentName() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let parent = unsafe { walker.GetParentElement(&focus) };
    let Some(parent) = present(parent, "GetParentElement of the focus")? else {
        *seen = format!("{name:?}, with no parent");
        return Ok(None);
    };
    // SAFETY: as above.
    let parent_id = unsafe { parent.CurrentAutomationId() }.map_err(io::Error::other)?;
    if parent_id == "SwitchItemListControl" {
        return Ok(Some(parent));
    }
    *seen = format!("{name:?}, whose parent's automation id is {parent_id:?}");
    Ok(None)
}

/// The most elements [`switcher_raw_view`] describes.
const RAW_VIEW_ELEMENTS: usize = 200;

/// The switcher's window, class `XamlExplorerHostIslandWindow`, and every
/// element under it in the raw view, up to [`RAW_VIEW_ELEMENTS`], one per
/// line, indented by depth, with its control type, name, automation id,
/// class and whether it has the keyboard focus; or why it could not be
/// read. For [`switcher_items`]'s failure, so the failure shows where the
/// list is when no item of it has the focus.
fn switcher_raw_view(automation: &IUIAutomation, walker: &IUIAutomationTreeWalker) -> String {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::w;

    /// Appends `element`'s line and its descendants' to `lines`.
    fn describe(
        walker: &IUIAutomationTreeWalker,
        element: &IUIAutomationElement,
        depth: usize,
        lines: &mut Vec<String>,
    ) {
        /// A property's value, or the error that kept it from being read.
        fn shown<T: std::fmt::Debug>(read: windows::core::Result<T>) -> String {
            read.map_or_else(
                |error| format!("unread ({error})"),
                |value| format!("{value:?}"),
            )
        }
        if lines.len() >= RAW_VIEW_ELEMENTS {
            return;
        }
        // SAFETY: plain COM calls on a live interface, each below.
        let kind = shown(unsafe { element.CurrentControlType() }.map(|kind| kind.0));
        // SAFETY: as above.
        let name = shown(unsafe { element.CurrentName() });
        // SAFETY: as above.
        let id = shown(unsafe { element.CurrentAutomationId() });
        // SAFETY: as above.
        let class = shown(unsafe { element.CurrentClassName() });
        // SAFETY: as above.
        let focused =
            shown(unsafe { element.CurrentHasKeyboardFocus() }.map(windows::core::BOOL::as_bool));
        lines.push(format!(
            "{}type {kind} name {name} id {id} class {class} focused {focused}",
            "  ".repeat(depth)
        ));
        // SAFETY: as above.
        let mut child = unsafe { walker.GetFirstChildElement(element) }.ok();
        while let Some(current) = child {
            if lines.len() >= RAW_VIEW_ELEMENTS {
                return;
            }
            describe(walker, &current, depth + 1, lines);
            // SAFETY: as above.
            child = unsafe { walker.GetNextSiblingElement(&current) }.ok();
        }
    }

    // SAFETY: a class name, no title; answers an error when no top-level
    // window has the class.
    let Ok(window) = (unsafe { FindWindowW(w!("XamlExplorerHostIslandWindow"), None) }) else {
        return "no window of class XamlExplorerHostIslandWindow".to_owned();
    };
    // SAFETY: plain COM call on a live interface.
    let root = match unsafe { automation.ElementFromHandle(window) } {
        Ok(root) => root,
        Err(error) => return format!("its element not read: {error}"),
    };
    let mut lines = Vec::new();
    describe(walker, &root, 0, &mut lines);
    format!("\n{}", lines.join("\n"))
}

/// [`switcher_items`]'s UI Automation calls.
fn switcher_items_through_uia(timeout: Duration) -> io::Result<Vec<SwitcherItem>> {
    use windows::Win32::UI::Accessibility::{
        UIA_GridItemColumnPropertyId, UIA_GridItemRowPropertyId,
        UIA_IsGridItemPatternAvailablePropertyId, UIA_PositionInSetPropertyId,
    };

    // SAFETY: as in `focused_element`.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: as in `focused_element`.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(io::Error::other)?;
    // SAFETY: plain COM calls on live interfaces.
    let walker = unsafe { automation.RawViewWalker() }.map_err(io::Error::other)?;
    let (sender, wakes) = mpsc::channel();
    let handler = focus_wake::new(sender);
    // SAFETY: as above.
    unsafe { automation.AddFocusChangedEventHandler(None, &handler) }.map_err(io::Error::other)?;
    let registered = FocusHandler {
        automation: &automation,
        handler,
    };
    let mut seen = String::new();
    let list = until_found(
        || focused_switcher_list(&automation, &walker, &mut seen),
        &wakes,
        timeout,
    );
    drop(registered);
    let Some(list) = list? else {
        return Err(io::Error::other(format!(
            "no item of the switcher's list of running applications had the focus within \
             {timeout:?}; the focus was {seen}; the switcher's raw view: {}",
            switcher_raw_view(&automation, &walker)
        )));
    };
    // SAFETY: as above.
    let every = unsafe { automation.CreateTrueCondition() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let found = unsafe { list.FindAll(TreeScope_Children, &every) }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let length = unsafe { found.Length() }.map_err(io::Error::other)?;
    let mut items = Vec::new();
    for index in 0..length {
        // SAFETY: as above, with an index below the array's length.
        let item = unsafe { found.GetElement(index) }.map_err(io::Error::other)?;
        let number = |property| -> io::Result<i32> {
            // SAFETY: as above.
            let value =
                unsafe { item.GetCurrentPropertyValue(property) }.map_err(io::Error::other)?;
            i32::try_from(&value).map_err(io::Error::other)
        };
        // SAFETY: as above.
        let name = unsafe { item.CurrentName() }.map_err(io::Error::other)?;
        let name = name.to_string();
        // SAFETY: as above.
        let grid =
            unsafe { item.GetCurrentPropertyValue(UIA_IsGridItemPatternAvailablePropertyId) }
                .map_err(io::Error::other)?;
        if !bool::try_from(&grid).unwrap_or(false) {
            return Err(io::Error::other(format!(
                "the switcher's item {name:?} has no grid position"
            )));
        }
        let from_one = |value: i32| {
            u32::try_from(value + 1).map_err(|_| {
                io::Error::other(format!("the switcher's item {name:?} has no grid position"))
            })
        };
        let counted = |value: i32| {
            u32::try_from(value)
                .ok()
                .filter(|&value| value > 0)
                .ok_or_else(|| {
                    io::Error::other(format!(
                        "the switcher's item {name:?} reports no position in its list"
                    ))
                })
        };
        items.push(SwitcherItem {
            row: from_one(number(UIA_GridItemRowPropertyId)?)?,
            column: from_one(number(UIA_GridItemColumnPropertyId)?)?,
            position: counted(number(UIA_PositionInSetPropertyId)?)?,
            set_size: counted(number(UIA_SizeOfSetPropertyId)?)?,
            name,
        });
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A failed `accFocus` is an error, never the client itself, which
    /// only an empty answer names.
    #[test]
    fn a_failed_acc_focus_is_an_error() {
        let failed = focus_answer(Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_FAIL,
        )));
        assert!(failed.is_err());
        assert!(matches!(
            focus_answer(Ok(VARIANT::default())),
            Ok(FocusAnswer::Client)
        ));
        assert!(matches!(
            focus_answer(Ok(VARIANT::from(3_i32))),
            Ok(FocusAnswer::Child(3))
        ));
    }

    #[test]
    fn a_focus_with_no_text_is_waited_past_and_a_failed_read_is_not() {
        let none = windows::core::Error::empty();
        assert_eq!(present::<u32>(Err(none), "a read").expect("read"), None);
        let failed = windows::Win32::Foundation::E_FAIL.into();
        assert!(present::<u32>(Err(failed), "a read").is_err());
    }

    #[test]
    fn a_wait_whose_first_read_finds_needs_no_wake() {
        let (_sender, wakes) = mpsc::channel();
        let mut reads = 0;
        let found = until_found(
            || {
                reads += 1;
                Ok(Some("the list"))
            },
            &wakes,
            Duration::ZERO,
        )
        .expect("the wait");
        assert_eq!((found, reads), (Some("the list"), 1));
    }

    #[test]
    fn a_wait_reads_again_at_each_wake_until_one_finds() {
        let (sender, wakes) = mpsc::channel();
        for _ in 0..3 {
            sender.send(()).expect("a wake");
        }
        let mut reads = 0;
        let found = until_found(
            || {
                reads += 1;
                Ok((reads == 3).then_some("the list"))
            },
            &wakes,
            Duration::from_secs(30),
        )
        .expect("the wait");
        assert_eq!((found, reads), (Some("the list"), 3));
        assert_eq!(wakes.try_recv(), Ok(()), "the third wake is left unread");
    }

    #[test]
    fn a_wait_with_no_wake_that_finds_ends_at_its_timeout() {
        let (sender, wakes) = mpsc::channel();
        sender.send(()).expect("a wake");
        let mut reads = 0;
        let found = until_found(
            || {
                reads += 1;
                Ok(None::<&str>)
            },
            &wakes,
            Duration::from_millis(1),
        )
        .expect("the wait");
        assert_eq!((found, reads), (None, 2));
    }

    #[test]
    fn a_failed_read_ends_the_wait_with_its_error() {
        let (sender, wakes) = mpsc::channel();
        sender.send(()).expect("a wake");
        let mut reads = 0;
        let error = until_found(
            || {
                reads += 1;
                if reads == 2 {
                    Err(io::Error::other("the read failed"))
                } else {
                    Ok(None::<&str>)
                }
            },
            &wakes,
            Duration::from_secs(30),
        )
        .expect_err("the read's error");
        assert_eq!(
            (error.to_string(), reads),
            ("the read failed".to_owned(), 2)
        );
    }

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
