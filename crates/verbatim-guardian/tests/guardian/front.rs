//! A window of the test's own in front of the machine's desktop, whose short
//! title is what Verbatim reads as it starts: what it would read otherwise is
//! whatever window the machine has there, whose title took 5.3 seconds to say on
//! GitHub's x64 runner (Claude, 2026-12-24).

use std::sync::mpsc::channel;
use std::thread::JoinHandle;

use verbatim_agent::desktop::{foreground_info, set_foreground};
use verbatim_agent::protocol::ForegroundOutcome;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, MSG, PostThreadMessageW,
    WINDOW_EX_STYLE, WM_QUIT, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{Owned, w};

use crate::bound;

/// The window, on a thread of its own that answers its messages, closed when
/// dropped. It is made before the Verbatim that reads it, so that Core finds it in
/// front at its start, and outlives it.
pub struct Front {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
    /// Dropped last, once the window is closed.
    _alone: Alone,
}

/// That no other test has a window in front: a name of the session's that lasts as long
/// as this, or its process, does.
struct Alone(#[expect(dead_code, reason = "it is held for its drop alone")] Owned<HANDLE>);

impl Alone {
    /// # Panics
    ///
    /// Where another test holds it, since each would take the front from the other.
    fn claim() -> Self {
        // SAFETY: a name that outlives the call, and default security.
        let mutex = unsafe { CreateMutexW(None, false, w!("Local\\verbatim-test-front")) }
            .expect("the name of the test in front");
        // SAFETY: no preconditions; the call before it on this thread set it.
        let taken = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        // SAFETY: a handle this owns alone, just made.
        let held = Self(unsafe { Owned::new(mutex) });
        assert!(
            !taken,
            "another test has its window in front, which this one's would take from it: \
             these run one at a time (the group `alone` of .config/nextest.toml)"
        );
        held
    }
}

impl Front {
    /// Shows the window and brings it to the front as the test agent does, which
    /// Windows allows once its own windows are off the desktop: on GitHub's ARM64
    /// runner it refused while its setup or the Start menu was in front, so that
    /// job clears the desktop first (`.github/actions/clear-desktop`; Claude,
    /// 2026-12-24).
    ///
    /// # Panics
    ///
    /// When it does not come to the front, with the step that failed and what is, and
    /// where another test has its own there.
    pub fn new() -> Self {
        let alone = Alone::claim();
        let (tell, told) = channel();
        let thread = std::thread::spawn(move || {
            let window = shown();
            // SAFETY: no preconditions.
            let thread_id = unsafe { GetCurrentThreadId() };
            let handle = u64::try_from(window.0.addr()).expect("a handle");
            tell.send((thread_id, handle)).expect("the test waits");
            answer_messages();
            // SAFETY: the window this thread made.
            unsafe { DestroyWindow(window) }.expect("it closes");
        });
        let (thread_id, window) = told.recv_timeout(bound()).expect("the window is made");
        let front = Self {
            thread_id,
            thread: Some(thread),
            _alone: alone,
        };
        let outcome = set_foreground(window, false);
        assert_eq!(
            outcome,
            ForegroundOutcome::InFront,
            "in front: {:?}",
            foreground_info().foreground
        );
        front
    }
}

impl Drop for Front {
    fn drop(&mut self) {
        // SAFETY: a message with no pointer, to a thread that has made a window
        // and so has a queue.
        let asked = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if asked.is_ok()
            && let Some(thread) = self.thread.take()
        {
            let ended = thread.join();
            assert!(ended.is_ok() || std::thread::panicking());
        }
    }
}

/// Makes the window, shown, on the calling thread.
fn shown() -> HWND {
    // SAFETY: a system class, a title that outlives the call, and no parent, menu
    // or module.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("Test"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            40,
            40,
            320,
            200,
            None,
            None,
            None,
            None,
        )
    }
    .expect("the window")
}

/// Answers the calling thread's messages until it is asked to quit.
fn answer_messages() {
    let mut message = MSG::default();
    // SAFETY: `message` is a local the call writes; no window filter.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: the message just retrieved.
        unsafe { DispatchMessageW(&raw const message) };
    }
}
