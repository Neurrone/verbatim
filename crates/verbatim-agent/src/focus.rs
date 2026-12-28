//! What the agent reads of the focus and of the text it is in, for the
//! requests a scenario's steps end on, independently of the screen reader
//! under test. A classic edit control is read by its own messages
//! ([`focused_edit`]), and any other focus through UI Automation.

mod edit;
mod facts;
mod text;
mod watch;

use std::io;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{IUIAutomation, IUIAutomationFocusChangedEventHandler};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_MAX, EVENT_MIN, EVENT_OBJECT_FOCUS, EVENT_SYSTEM_FOREGROUND, GUITHREADINFO,
    GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
};

use crate::desktop::all_top_level_windows;
use crate::wait::{Events, until_read};

pub(crate) use edit::ClassicEdit;
pub(crate) use facts::ElementFacts;
pub(crate) use text::{focused_text_now, last_shown_line, process_of};
pub(crate) use watch::ProcessWatch;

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

/// `result`, a UI Automation read that answers a null element when there
/// is none, as `None` then, and any other error reported with its HRESULT
/// and message as `what` failing.
pub(crate) fn present<T>(result: windows::core::Result<T>, what: &str) -> io::Result<Option<T>> {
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

/// How long one of the agent's UI Automation requests may take before it
/// is logged as slow: UIA's default connection timeout, which these
/// requests' client leaves as it is.
const SLOW_UIA_REQUEST: std::time::Duration = std::time::Duration::from_secs(2);

/// Runs `read`, one of the requests that keep UI Automation, and logs
/// how long it took, at warn when it took [`SLOW_UIA_REQUEST`] or longer,
/// so the scenarios that use them can count the agent's slow answers apart
/// from Verbatim's.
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

/// Waits up to `timeout` for the thread in the foreground to have given a window
/// the focus: one just restored has none for a moment while it is in front, and a
/// Windows Forms one then gives its control the focus.
pub(crate) fn await_focused_window(timeout: Duration) -> io::Result<bool> {
    let events = Events {
        ranges: &[
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS),
        ],
        process: 0,
        thread: 0,
        any_object: true,
        handles: &[],
    };
    let focused = || Ok(gui_thread(0).filter(|info| !info.hwndFocus.is_invalid()));
    Ok(until_read(&events, focused, timeout)?.is_some())
}

/// The window with the keyboard focus of the thread in the foreground,
/// else its active window.
fn focused_window() -> Option<HWND> {
    let info = gui_thread(0)?;
    [info.hwndFocus, info.hwndActive]
        .into_iter()
        .find(|window| !window.is_invalid())
}

/// Waits up to `timeout` for process `pid`, which ran on after a hang, to have
/// taken in that it lost the foreground meanwhile, if it did.
///
/// Until its thread reads that from its queue its window is still the thread's
/// active one, and one brought forward again before then is no change to
/// Windows, which raises no foreground or focus event of it.
///
/// # Errors
///
/// Returns an error if it had not by then.
pub(crate) fn await_lost_foreground(pid: u32, timeout: Duration) -> io::Result<()> {
    let (_, front) = thread_and_process(foreground());
    if front == pid {
        return Ok(());
    }
    let events = Events {
        ranges: &[(EVENT_MIN, EVENT_MAX)],
        process: pid,
        thread: 0,
        any_object: true,
        handles: &[],
    };
    let started = Instant::now();
    let mut reads = 0_u32;
    let taken = until_read(
        &events,
        || {
            reads += 1;
            let active = all_top_level_windows()
                .into_iter()
                .map(thread_and_process)
                .filter(|&(_, process)| process == pid)
                .any(|(thread, _)| {
                    gui_thread(thread).is_some_and(|info| !info.hwndActive.is_invalid())
                });
            Ok((!active).then_some(()))
        },
        timeout,
    )?;
    tracing::info!(
        pid,
        reads,
        elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
        taken = taken.is_some(),
        "waited for a process that ran on to take in that it lost the foreground"
    );
    taken.ok_or_else(|| {
        io::Error::other(format!(
            "process {pid} ran on, and had not taken in after {timeout:?} that it lost the foreground"
        ))
    })
}

fn foreground() -> HWND {
    // SAFETY: no preconditions.
    unsafe { GetForegroundWindow() }
}

/// The thread and the process that own `window`, zeros for one that is gone.
fn thread_and_process(window: HWND) -> (u32, u32) {
    let mut process = 0;
    // SAFETY: tolerates any handle; `process` is an owned local.
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
    (thread, process)
}

/// The windows of `thread`, 0 for the one in the foreground
/// (`GetGUIThreadInfo`, local).
fn gui_thread(thread: u32) -> Option<GUITHREADINFO> {
    let mut info = GUITHREADINFO {
        cbSize: u32::try_from(size_of::<GUITHREADINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `info` is a local with `cbSize` set, which the call fills in.
    unsafe { GetGUIThreadInfo(thread, &raw mut info) }.ok()?;
    Some(info)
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

/// The UI Automation focus-changed handler whose wakes [`until_found`] waits
/// on: each focus event sends one wake, and the waiting thread reads the focus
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
            tracing::warn!(%error, "removing the focus handler failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            Duration::from_secs(10),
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
            Duration::from_secs(10),
        )
        .expect_err("the read's error");
        assert_eq!(
            (error.to_string(), reads),
            ("the read failed".to_owned(), 2)
        );
    }
}
