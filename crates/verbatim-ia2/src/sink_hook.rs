//! `WinEvent` hooks one per call, each delivering to its own sink,
//! and the thread whose message loop they arrive on.
//!
//! Each hook is set out of context on the calling thread, so its events
//! arrive through that thread's message loop, never during another call.
//! The hook procedure has no context of its own, so the calling thread
//! keeps each hook's sink by the hook's handle ([`SINKS`]). A hook decides
//! nothing: what it was set for is its sink's, and the filter runs there. Another
//! thread has the loop's thread do its own work between two events by a posted
//! thread message ([`HookThread::wake`]).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    TranslateMessage, WINEVENT_OUTOFCONTEXT, WM_APP, WM_QUIT,
};

use windows::Win32::System::SystemInformation::GetTickCount;

use verbatim_log::{self as log, Category};
use verbatim_process::panics::catching;
use verbatim_process::scheduling::{ThreadPriority, prioritize_role};
use verbatim_win32::window::handle_value;
use verbatim_windows_calls::api::{MsaaCallback, WinEventSink};

/// The `WinEvent` thread's priority: it only moves each event on, for
/// microseconds per wake. The event recorder's `WinEvent` thread runs at it
/// too.
pub const EVENT_THREAD_PRIORITY: ThreadPriority = ThreadPriority::Highest;

/// The thread message that wakes the loop for its thread's own work.
const WAKE: u32 = WM_APP;

/// The clock `WinEvent`s are stamped with: milliseconds since the system
/// started, `GetTickCount`, which advances in ticks of about 15.6
/// milliseconds and wraps after 49.7 days.
#[must_use]
pub fn event_clock() -> u32 {
    // SAFETY: GetTickCount has no preconditions.
    unsafe { GetTickCount() }
}

thread_local! {
    /// This thread's hooks' sinks, by each hook's handle: the one record
    /// the hook procedure reads, as Windows gives it no context of its own.
    static SINKS: RefCell<BTreeMap<usize, Rc<WinEventSink>>> = const { RefCell::new(BTreeMap::new()) };
}

/// A hook set on this thread; dropping it removes the hook and its sink.
#[derive(Debug)]
pub struct Hook {
    hook: HWINEVENTHOOK,
    /// The hook and its sink are the setting thread's ([`SINKS`]).
    _thread_bound: std::marker::PhantomData<*const ()>,
}

/// Hooks `event` alone out of context, scoped to `process`, 0 for every
/// process, on the calling thread, delivering each to `sink`: none when
/// Windows refused it, which says no more.
#[must_use]
pub fn set(event: u32, process: u32, sink: WinEventSink) -> Option<Hook> {
    // SAFETY: a null module and the out-of-context flag are the documented
    // combination for a hook whose procedure is in this process;
    // `sink_proc` has the required signature.
    let hook = unsafe {
        SetWinEventHook(
            event,
            event,
            None,
            Some(sink_proc),
            process,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if hook.0.is_null() {
        return None;
    }
    // No event arrives before this: an out-of-context hook's events wait
    // for this thread's message loop.
    SINKS.with(|sinks| sinks.borrow_mut().insert(hook.0.addr(), Rc::new(sink)));
    Some(Hook {
        hook,
        _thread_bound: std::marker::PhantomData,
    })
}

impl Drop for Hook {
    fn drop(&mut self) {
        // Taken out first, so the sink is dropped with no borrow held.
        let sink = SINKS.with(|sinks| sinks.borrow_mut().remove(&self.hook.0.addr()));
        // SAFETY: the handle came from a successful `SetWinEventHook` on
        // this thread and is removed once.
        unsafe {
            let _ = UnhookWinEvent(self.hook);
        }
        drop(sink);
    }
}

unsafe extern "system" fn sink_proc(
    hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    thread: u32,
    time: u32,
) {
    // Cloned out, so the sink may set or remove hooks.
    let Some(sink) = SINKS.with(|sinks| sinks.borrow().get(&hook.0.addr()).cloned()) else {
        return;
    };
    // A panic must not unwind into Windows, which aborts: it is caught per
    // event, which is dropped
    // (`books/dev/src/explanation/design/containment.md`, "A panic in a
    // reader").
    let delivered = catching("the WinEvent procedure", || {
        sink.deliver(MsaaCallback::WinEvent {
            event,
            window: handle_value(hwnd),
            object: id_object,
            child: id_child,
            thread,
            time,
        });
    });
    if let Err(panicked) = delivered {
        log::defect!(
            Category::Events,
            event,
            message = panicked.message(),
            "a WinEvent's sink panicked; the event is dropped"
        );
    }
}

/// A thread that runs a message loop for the hooks its start sets, at the
/// event thread's priority; dropping it ends the loop, and the thread drops
/// what its start made, removing its hooks there.
#[derive(Debug)]
pub struct HookThread {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

impl HookThread {
    /// Starts the thread, named `name`, which runs `start` and keeps what it
    /// made while its loop runs, running `woken` over it for each
    /// [`wake`](Self::wake), between two events: a hook's sink runs only as the loop
    /// asks for its next message.
    ///
    /// The loop ends as this is dropped alone. Were Windows to fail to give it a
    /// message, the thread would panic outside any catch, which ends the process: a
    /// quiet end would leave nothing heard and nobody told.
    ///
    /// # Errors
    ///
    /// `start`'s error, or why the thread could not start.
    pub fn spawn<S: 'static>(
        name: &str,
        start: impl FnOnce() -> Result<S, String> + Send + 'static,
        woken: impl Fn(&mut S) + Send + 'static,
    ) -> Result<Self, String> {
        let (started_tx, started) = mpsc::channel();
        let join = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                prioritize_role("WinEvent", EVENT_THREAD_PRIORITY);
                // Makes this thread's message queue before its id is
                // reported, so the `WM_QUIT` that `Drop` posts always has a
                // queue to land in.
                let mut message = MSG::default();
                // SAFETY: `message` is owned here; the call only peeks.
                let _ = unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_NOREMOVE) };
                // SAFETY: always sound.
                let thread_id = unsafe { GetCurrentThreadId() };
                let mut made = match start() {
                    Ok(made) => made,
                    Err(error) => {
                        let _ = started_tx.send(Err(error));
                        return;
                    }
                };
                let _ = started_tx.send(Ok(thread_id));
                loop {
                    // SAFETY: a standard message loop over an owned message.
                    let result = unsafe { GetMessageW(&raw mut message, None, 0, 0) };
                    if !goes_on(result.0) {
                        break;
                    }
                    if message.hwnd.is_invalid() && message.message == WAKE {
                        woken(&mut made);
                        continue;
                    }
                    // SAFETY: translating an owned message.
                    let _ = unsafe { TranslateMessage(&raw const message) };
                    // SAFETY: dispatching an owned message.
                    unsafe { DispatchMessageW(&raw const message) };
                }
                drop(made);
            })
            .map_err(|error| format!("the hook thread could not start: {error}"))?;
        match started.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                join: Some(join),
            }),
            Ok(Err(error)) => {
                let _ = join.join();
                Err(error)
            }
            Err(mpsc::RecvError) => {
                let ended = join.join();
                Err(format!("the hook thread ended as it started: {ended:?}"))
            }
        }
    }
}

impl HookThread {
    /// Has the thread run its `woken` between two events, once its queue holds none:
    /// events that keep coming faster than they are heard go first.
    ///
    /// # Errors
    ///
    /// Windows' own, as it refused the message: the thread has ended, or its queue is
    /// full, so it does no more work.
    pub fn wake(&self) -> windows::core::Result<()> {
        // SAFETY: a message with no pointers, posted to a thread by its id.
        unsafe { PostThreadMessageW(self.thread_id, WAKE, WPARAM(0), LPARAM(0)) }
    }
}

/// Whether the loop goes on after `GetMessageW` gave `result`: not after `WM_QUIT`, 0.
///
/// # Panics
///
/// At its failure, -1.
fn goes_on(result: i32) -> bool {
    assert!(result >= 0, "the WinEvent hooks' loop was given no message");
    result != 0
}

impl Drop for HookThread {
    fn drop(&mut self) {
        // SAFETY: posting to a thread whose queue exists until it ends; a
        // failure means it has ended already.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use windows::Win32::Foundation::ERROR_INVALID_THREAD_ID;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Accessibility::NotifyWinEvent;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, EVENT_AIA_START, HWND_MESSAGE, WINDOW_EX_STYLE,
        WINDOW_STYLE,
    };
    use windows::core::w;

    use verbatim_model::objects::objid;

    use super::*;

    /// An event id no other test raises, in the range set aside for events
    /// defined outside Windows.
    const EVENT: u32 = EVENT_AIA_START + 0x05B2;

    /// A message-only window the hook thread raises its events on, which a
    /// `WinEvent` needs to be delivered; destroyed with the hook.
    struct Window(HWND);

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: made on this thread, destroyed once.
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    /// Such a window, made on this thread.
    fn message_only() -> Result<Window, String> {
        // SAFETY: a message-only window of a system class, with no
        // parameter that points anywhere, on this thread.
        let made = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!(""),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .map_err(|error| error.to_string())?;
        Ok(Window(made))
    }

    /// A hook set on the hook thread delivers each event raised to it to
    /// its sink on that thread, with the event's own arguments; one scoped
    /// to another process hears nothing.
    #[test]
    fn a_hook_delivers_each_event_to_its_own_sink() {
        let (heard_tx, heard) = mpsc::channel();
        let (theirs_tx, heard_of_theirs) = mpsc::channel();
        let (window_tx, window) = mpsc::channel();
        let thread = HookThread::spawn(
            "sink-hook-test",
            move || {
                let made = message_only()?;
                // SAFETY: always sound.
                let process = unsafe { GetCurrentProcessId() };
                let ours = set(
                    EVENT,
                    process,
                    WinEventSink::new(std::sync::Arc::default(), move |callback, _| {
                        let _ = heard_tx.send(callback);
                        Ok(())
                    }),
                )
                .ok_or("the hook was refused")?;
                // Another process's events only: never this test's.
                let theirs = set(
                    EVENT,
                    process.wrapping_add(4),
                    WinEventSink::new(std::sync::Arc::default(), move |callback, _| {
                        let _ = theirs_tx.send(callback);
                        Ok(())
                    }),
                )
                .ok_or("the second hook was refused")?;
                let _ = window_tx.send(handle_value(made.0));
                Ok((ours, theirs, made))
            },
            |_| {},
        )
        .unwrap();
        let hwnd = window.recv().unwrap();
        for raised in [7, 8] {
            // SAFETY: raising an event only names the window.
            unsafe {
                NotifyWinEvent(
                    EVENT,
                    verbatim_win32::window::hwnd(hwnd),
                    objid::CLIENT,
                    raised,
                );
            };
            let callback = heard.recv_timeout(Duration::from_secs(10)).unwrap();
            let MsaaCallback::WinEvent {
                event,
                window,
                object,
                child,
                ..
            } = callback;
            assert_eq!(
                (event, window, object, child),
                (EVENT, hwnd, objid::CLIENT, raised)
            );
        }
        // The second event was heard, so the first has been delivered to every hook.
        assert!(matches!(
            heard_of_theirs.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        drop(thread);
        // The thread ended, removing its hooks: its sink is gone.
        assert!(heard.recv().is_err());
    }

    /// A posted wake runs the thread's work between two events: after one raised before
    /// it, whose sink has returned, and before one raised after.
    #[test]
    fn a_wake_runs_between_two_events() {
        const WAKING: u32 = EVENT + 2;
        let (did, does) = mpsc::channel();
        let (window_tx, window) = mpsc::channel();
        let woke = did.clone();
        let start = move || {
            let made = message_only()?;
            // SAFETY: always sound.
            let process = unsafe { GetCurrentProcessId() };
            let sink = WinEventSink::new(std::sync::Arc::default(), move |callback, _| {
                let MsaaCallback::WinEvent { child, .. } = callback;
                let _ = did.send(Some(child));
                Ok(())
            });
            let hook = set(WAKING, process, sink).ok_or("the hook was refused")?;
            let _ = window_tx.send(handle_value(made.0));
            Ok((hook, made))
        };
        let woken = move |_: &mut _| {
            let _ = woke.send(None);
        };
        let thread = HookThread::spawn("sink-hook-wake-test", start, woken).unwrap();
        let hwnd = window.recv().unwrap();
        for child in [1, 2] {
            // SAFETY: raising an event only names the window.
            unsafe {
                NotifyWinEvent(
                    WAKING,
                    verbatim_win32::window::hwnd(hwnd),
                    objid::CLIENT,
                    child,
                );
            };
            let next = || does.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(next(), Some(child));
            assert_eq!(thread.wake(), Ok(()));
            assert_eq!(next(), None);
        }
    }

    /// A wake that Windows refuses says why: here that no thread has the id.
    #[test]
    fn a_refused_wake_keeps_windows_error() {
        let gone = HookThread {
            thread_id: 0,
            join: None,
        };
        assert_eq!(gone.wake(), Err(ERROR_INVALID_THREAD_ID.into()));
    }

    /// The loop goes on but for its quit, and never ends quietly for want of a message.
    #[test]
    #[should_panic(expected = "was given no message")]
    fn a_loop_given_no_message_panics() {
        assert!(goes_on(1));
        assert!(!goes_on(0));
        goes_on(-1);
    }

    /// An event whose sink panics is dropped, caught in the procedure, and
    /// the next event on the same hook is delivered.
    #[test]
    fn a_sinks_panic_drops_its_event_and_the_next_is_heard() {
        const PANICKING: u32 = EVENT + 1;
        let (heard_tx, heard) = mpsc::channel();
        let (window_tx, window) = mpsc::channel();
        let thread = HookThread::spawn(
            "sink-hook-panic-test",
            move || {
                let made = message_only()?;
                // SAFETY: always sound.
                let process = unsafe { GetCurrentProcessId() };
                let first = std::cell::Cell::new(true);
                let hook = set(
                    PANICKING,
                    process,
                    WinEventSink::new(std::sync::Arc::default(), move |callback, _| {
                        assert!(!first.replace(false), "a sink's panic, on purpose");
                        let _ = heard_tx.send(callback);
                        Ok(())
                    }),
                )
                .ok_or("the hook was refused")?;
                let _ = window_tx.send(handle_value(made.0));
                Ok((hook, made))
            },
            |_| {},
        )
        .unwrap();
        let hwnd = window.recv().unwrap();
        for child in [1, 2] {
            // SAFETY: raising an event only names the window.
            unsafe {
                NotifyWinEvent(
                    PANICKING,
                    verbatim_win32::window::hwnd(hwnd),
                    objid::CLIENT,
                    child,
                );
            };
        }
        let callback = heard.recv_timeout(Duration::from_secs(10)).unwrap();
        let MsaaCallback::WinEvent { child, .. } = callback;
        assert_eq!(child, 2, "the second event, after the first's panic");
        drop(thread);
        assert!(heard.recv().is_err());
    }
}
