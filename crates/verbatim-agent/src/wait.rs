//! Waiting for evidence about the desktop's windows, for
//! [`Request::WaitForWindow`](crate::protocol::Request::WaitForWindow) and
//! everything else in the agent that waits for a window to appear, close,
//! or take the foreground.
//!
//! A wait checks its condition once, then installs out-of-context
//! `WinEvent` hooks for the events that can change it (a top-level window
//! created, destroyed, shown, hidden, renamed, cloaked or uncloaked,
//! minimized or restored, or brought to the foreground) and checks again
//! each time one arrives. Nothing is polled and nothing sleeps: between
//! events the thread blocks in `MsgWaitForMultipleObjectsEx` until a
//! message comes or the wait's time runs out, so no thread timer is
//! needed to bound it.
//!
//! A wait on one control, such as a classic edit's caret
//! ([`until_read`]), hooks only that control's thread, takes every event
//! of it, the caret's among them, and also wakes when a handle it is given,
//! such as the control's process, is signaled.
//!
//! The wait removes and dispatches every message it does not own, so a
//! `WM_QUIT` would not end it; no thread that waits here runs a message
//! loop of its own or is sent one (the agent's waits run on its connection
//! and request threads).

use std::cell::Cell;
use std::io;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WAIT_FAILED, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, MSG, MWMO_INPUTAVAILABLE,
    MsgWaitForMultipleObjectsEx, OBJID_WINDOW, PM_NOREMOVE, PM_REMOVE, PeekMessageW,
    PostThreadMessageW, QS_ALLINPUT, WINEVENT_OUTOFCONTEXT, WM_APP,
};

/// The message an event hook posts to wake the waiting thread.
const WM_CHANGED: u32 = WM_APP + 1;

thread_local! {
    /// Whether a wake-up is already posted and not yet read, so a burst of
    /// events posts one.
    static WAKE_POSTED: Cell<bool> = const { Cell::new(false) };
}

/// The event ranges a wait listens to.
const RANGES: [(u32, u32); 5] = [
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE),
    (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
];

/// Installed hooks, removed on drop.
struct Hooks(Vec<HWINEVENTHOOK>);

impl Drop for Hooks {
    fn drop(&mut self) {
        for hook in &self.0 {
            // SAFETY: each hook was installed by this thread and is removed
            // once.
            let _ = unsafe { UnhookWinEvent(*hook) };
        }
    }
}

/// A window-level event (not one about a child object) wakes the wait.
unsafe extern "system" fn on_window_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || child != i32::try_from(CHILDID_SELF).unwrap_or(0) {
        return;
    }
    wake();
}

/// Any event wakes the wait, whatever object it is about.
unsafe extern "system" fn on_any_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    wake();
}

/// Posts one wake-up to this thread, unless one is already waiting.
fn wake() {
    if WAKE_POSTED.with(|posted| posted.replace(true)) {
        return;
    }
    // SAFETY: no preconditions.
    let thread = unsafe { GetCurrentThreadId() };
    // SAFETY: posts a plain message to this thread's own queue.
    unsafe {
        let _ = PostThreadMessageW(thread, WM_CHANGED, WPARAM(0), LPARAM(0));
    }
}

/// The events a wait listens to.
pub(crate) struct Events<'a> {
    /// The event ranges, each first and last.
    pub(crate) ranges: &'a [(u32, u32)],
    /// The process whose events count, 0 for every one.
    pub(crate) process: u32,
    /// The thread whose events count, 0 for every one.
    pub(crate) thread: u32,
    /// Whether an event about a child object, such as the caret, wakes the
    /// wait, or only one about a window itself.
    pub(crate) any_object: bool,
    /// Handles whose signal wakes the wait too, such as a process that
    /// can end.
    pub(crate) handles: &'a [HANDLE],
}

/// Waits up to `timeout` for `met` to return true, checking it now and
/// again after each window event. Returns whether it held when the wait
/// ended.
pub fn until(mut met: impl FnMut() -> bool, timeout: Duration) -> bool {
    let window_events = Events {
        ranges: &RANGES,
        process: 0,
        thread: 0,
        any_object: false,
        handles: &[],
    };
    matches!(
        until_read(&window_events, || Ok(met().then_some(())), timeout),
        Ok(Some(()))
    )
}

/// Waits up to `timeout` for `read` to find what it looks for, reading
/// once now, once the hooks for `events` are in, and again after each of
/// them and each signal of their handles; returns what it found, or `None`
/// once `timeout` has passed. An error from `read` ends the wait with that
/// error, and so does a handle's signal after which `read` finds nothing,
/// since a signaled handle stays signaled and would wake the wait at once
/// each time.
///
/// # Errors
///
/// Returns `read`'s error, or one for a handle signaled with nothing found.
pub(crate) fn until_read<T>(
    events: &Events<'_>,
    mut read: impl FnMut() -> io::Result<Option<T>>,
    timeout: Duration,
) -> io::Result<Option<T>> {
    if let Some(found) = read()? {
        return Ok(Some(found));
    }
    // Creates this thread's message queue, so the hooks' posts land.
    let mut msg = MSG::default();
    // SAFETY: `msg` is an owned buffer; nothing is removed from the queue.
    unsafe {
        let _ = PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE);
    }
    let procedure = if events.any_object {
        on_any_event
    } else {
        on_window_event
    };
    let hooks = Hooks(
        events
            .ranges
            .iter()
            .filter_map(|&(first, last)| {
                // SAFETY: `procedure` has the hook procedure's signature and
                // lives for the process; out of context, it runs on this
                // thread while it reads messages.
                let hook = unsafe {
                    SetWinEventHook(
                        first,
                        last,
                        None,
                        Some(procedure),
                        events.process,
                        events.thread,
                        WINEVENT_OUTOFCONTEXT,
                    )
                };
                (!hook.is_invalid()).then_some(hook)
            })
            .collect(),
    );
    let found = wait_with(events.handles, &mut read, timeout, &mut msg);
    drop(hooks);
    // A wake-up posted after the last read is left for the next wait to
    // read, which treats it as a reason to check.
    WAKE_POSTED.with(|posted| posted.set(false));
    found
}

/// [`until_read`]'s wait once its hooks are in.
fn wait_with<T>(
    handles: &[HANDLE],
    read: &mut impl FnMut() -> io::Result<Option<T>>,
    timeout: Duration,
    msg: &mut MSG,
) -> io::Result<Option<T>> {
    // Read again now the hooks are in: a change between the first read
    // and the hooks would otherwise go unseen.
    if let Some(found) = read()? {
        return Ok(Some(found));
    }
    let deadline = Instant::now() + timeout;
    let signaled = WAIT_OBJECT_0.0..WAIT_OBJECT_0.0 + u32::try_from(handles.len()).unwrap_or(0);
    loop {
        // Every message waiting is read first: the hooks' events are
        // delivered as they are.
        // SAFETY: `msg` is an owned buffer; no window filter.
        while unsafe { PeekMessageW(msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_CHANGED {
                WAKE_POSTED.with(|posted| posted.set(false));
                if let Some(found) = read()? {
                    return Ok(Some(found));
                }
            } else {
                // SAFETY: a message this thread read; dispatching it runs
                // nothing of this module's but the event procedure.
                unsafe {
                    DispatchMessageW(msg);
                }
            }
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return read();
        }
        let milliseconds = u32::try_from(left.as_millis()).unwrap_or(u32::MAX).max(1);
        // SAFETY: `handles` are open for this call; returns when one is
        // signaled, a message is in the queue or the time is up, and a
        // message already there counts.
        let woke = unsafe {
            MsgWaitForMultipleObjectsEx(
                (!handles.is_empty()).then_some(handles),
                milliseconds,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if signaled.contains(&woke.0) {
            return match read()? {
                Some(found) => Ok(Some(found)),
                None => Err(io::Error::other(
                    "a handle the wait watches was signaled, and the read found nothing",
                )),
            };
        }
        // A failed wait would return at once each time, so the wait ends
        // with what holds now rather than spinning until its deadline.
        if woke == WAIT_FAILED {
            tracing::warn!(
                error = %windows::core::Error::from_thread(),
                "waiting for a window event failed"
            );
            return read();
        }
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE;

    use super::*;
    use crate::test_window::TestWindow;

    #[test]
    fn a_condition_that_holds_at_once_needs_no_event() {
        let mut checks = 0;
        assert!(until(
            || {
                checks += 1;
                true
            },
            Duration::from_millis(1)
        ));
        assert_eq!(checks, 1);
    }

    /// A window made once the hooks are in, never shown, brings another check
    /// before the time runs out.
    #[test]
    fn a_window_event_brings_another_check() {
        let limit = Duration::from_secs(10);
        let started = Instant::now();
        let mut checks = 0;
        let mut made = None;
        let held = until(
            || {
                checks += 1;
                if checks == 2 {
                    made = Some(TestWindow::new(WINDOW_EX_STYLE::default()));
                }
                checks > 2
            },
            limit,
        );
        assert!(held);
        assert!(started.elapsed() < limit, "no event woke it");
    }

    #[test]
    fn a_condition_that_never_holds_ends_with_the_timeout() {
        let mut checks = 0;
        assert!(!until(
            || {
                checks += 1;
                false
            },
            Duration::from_millis(50)
        ));
        assert!(
            checks >= 3,
            "checked first, after the hooks, and at the end"
        );
    }

    /// A signaled handle wakes the wait at once; with nothing found
    /// after it, the wait fails rather than wake again until its time.
    #[test]
    fn a_signaled_handle_with_nothing_found_fails_the_wait_at_once() {
        use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

        use windows::Win32::System::Threading::CreateEventW;

        // SAFETY: an unnamed manual-reset event, already set; owned below.
        let set = unsafe { CreateEventW(None, true, true, None) }.expect("an event");
        // SAFETY: a handle just created, owned here alone.
        let set = unsafe { OwnedHandle::from_raw_handle(set.0) };
        let events = Events {
            ranges: &[],
            process: 0,
            thread: 0,
            any_object: true,
            handles: &[HANDLE(set.as_raw_handle())],
        };
        let started = Instant::now();
        let found = until_read(&events, || Ok(None::<()>), Duration::from_secs(10));
        assert!(found.is_err(), "{found:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
