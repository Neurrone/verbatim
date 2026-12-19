//! The focused object as MSAA reports it, for
//! [`Request::FocusedElement`](crate::protocol::Request::FocusedElement):
//! state a test reads independently of the screen reader under test, such
//! as which item of the desktop has the focus, to fix what it expects the
//! screen reader to say before it says it. Three requests need facts only
//! UI Automation has and keep it: [`focus_by_automation_id`],
//! [`controlled_items`], and [`name_by_automation_id`]
//! (`books/dev/src/explanation/design/listener-without-connections.md`, section 4.5).

mod edit;
mod facts;
mod switcher;
mod text;
mod watch;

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
    IUIAutomationFocusChangedEventHandler, TreeScope_Children, TreeScope_Descendants,
    UIA_AutomationIdPropertyId, UIA_SizeOfSetPropertyId, WindowFromAccessibleObject,
};
use windows::Win32::UI::Controls::{LVM_GETITEMCOUNT, LVM_GETNEXTITEM, LVNI_FOCUSED};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, GUITHREADINFO, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
    OBJID_CLIENT, SMTO_ABORTIFHUNG, STATE_SYSTEM_SELECTABLE, STATE_SYSTEM_SELECTED,
    SendMessageTimeoutW,
};
use windows::core::{BSTR, Interface};

use crate::protocol::{FocusedElement, ListPosition};
pub(crate) use edit::ClassicEdit;
pub(crate) use facts::ElementFacts;
pub use switcher::switcher_items;
pub use text::{edit_character_position, uia_character_position, wait_for_last_shown_line};
pub(crate) use text::{focused_text_now, process_of, text_handlers};
pub(crate) use watch::ProcessWatch;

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
    let elapsed = started.elapsed();
    let elapsed_ms = tracing::field::display(verbatim_model::Tenths::of(elapsed));
    if elapsed >= SLOW_UIA_REQUEST {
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

/// The focused window, when it is a classic edit control.
pub(crate) fn focused_edit() -> Option<ClassicEdit> {
    focused_window().and_then(ClassicEdit::of)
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
                limit_us: u64::from(LIST_VIEW_LIMIT_MS) * 1_000,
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

#[cfg(test)]
mod tests {
    use super::switcher::present;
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
}
