//! A window of the test's own, shown, which tells the test each key it is
//! given, and how a test brings a window to the front.

use std::cell::RefCell;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use verbatim_agent::desktop::{foreground_info, set_foreground};
use verbatim_agent::protocol::ForegroundOutcome;
use verbatim_model::WindowHandle;
use verbatim_win32::window::{GuiOf, GuiThread, gui_thread, thread_and_process};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SW_SHOWNA, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_CLOSE, WM_DESTROY, WM_KEYDOWN, WM_KEYUP, WNDCLASSW, WS_CAPTION, WS_EX_TOPMOST,
    WS_OVERLAPPEDWINDOW, WS_POPUP,
};
use windows::core::w;

use super::WAIT;

/// A key message of the window's: the key's virtual-key code, pressed or
/// released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyMoved {
    /// `WM_KEYDOWN`.
    Pressed(usize),
    /// `WM_KEYUP`.
    Released(usize),
}

thread_local! {
    /// Where the window of this thread tells its keys.
    static KEYS: RefCell<Option<mpsc::Sender<KeyMoved>>> = const { RefCell::new(None) };
}

/// A window of this process's on a thread of its own, closed when dropped.
pub struct OwnWindow {
    window: WindowHandle,
    keys: mpsc::Receiver<KeyMoved>,
    thread: Option<JoinHandle<()>>,
}

impl OwnWindow {
    /// Shows the window, not yet its thread's active one, so that Windows
    /// raises its events as it comes to the front (`event_foreground.rs`).
    ///
    /// # Panics
    ///
    /// When it cannot be made.
    pub fn show() -> Self {
        Self::start(WS_OVERLAPPEDWINDOW, None)
    }

    /// Shows a window that `owner` owns and that stays above every other
    /// (`WS_EX_TOPMOST`): of the style a dialog has (`WS_POPUP`), or of a
    /// program's main window.
    ///
    /// # Panics
    ///
    /// When it cannot be made.
    pub fn show_owned(owner: &Self, dialog: bool) -> Self {
        let style = if dialog {
            WS_POPUP | WS_CAPTION
        } else {
            WS_OVERLAPPEDWINDOW
        };
        Self::start(style, Some(owner.window))
    }

    fn start(style: WINDOW_STYLE, owner: Option<WindowHandle>) -> Self {
        let (made, window) = mpsc::channel();
        let (told, keys) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            KEYS.set(Some(told));
            made.send(create(style, owner)).expect("the test waits");
            pump();
        });
        let window = window.recv_timeout(WAIT).expect("the window is made");
        Self {
            window: WindowHandle::new(window).expect("a window"),
            keys,
            thread: Some(thread),
        }
    }

    /// Shows the window and brings it to the front, so that Windows lets this
    /// process bring others there ([`bring_to_front`]).
    ///
    /// # Panics
    ///
    /// When it does not come to the front.
    pub fn show_in_front() -> Self {
        let own = Self::show();
        bring_to_front(own.window);
        own
    }

    /// Its handle.
    pub const fn window(&self) -> WindowHandle {
        self.window
    }

    /// The next `count` keys it is given.
    ///
    /// # Panics
    ///
    /// When fewer come within [`WAIT`].
    pub fn keys(&self, count: usize) -> Vec<KeyMoved> {
        let next = |_| {
            self.keys
                .recv_timeout(WAIT)
                .expect("the window is given a key")
        };
        (0..count).map(next).collect()
    }
}

impl Drop for OwnWindow {
    #[expect(unsafe_code, reason = "PostMessageW takes a raw window handle")]
    fn drop(&mut self) {
        let hwnd = HWND(isize::from(self.window) as *mut core::ffi::c_void);
        // SAFETY: a window of this process's; WM_CLOSE carries no pointer.
        let closed = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if closed.is_ok()
            && let Some(thread) = self.thread.take()
        {
            let ended = thread.join();
            assert!(ended.is_ok() || std::thread::panicking());
        }
    }
}

/// Makes the window of `style` on the calling thread, topmost where `owner` owns it; its
/// handle.
#[expect(unsafe_code, reason = "a window's class and creation are raw calls")]
fn create(style: WINDOW_STYLE, owner: Option<WindowHandle>) -> isize {
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        lpszClassName: w!("VerbatimMatrixOwnWindow"),
        ..WNDCLASSW::default()
    };
    // Registered again by each window after the first, which Windows refuses
    // and which changes nothing.
    // SAFETY: a class whose name and procedure live as long as the process.
    let _registered = unsafe { RegisterClassW(&raw const class) };
    // SAFETY: the class is registered; no menu or creation data; an owner is a window of
    // this process's, which outlives this one.
    let made = unsafe {
        CreateWindowExW(
            owner.map_or(WINDOW_EX_STYLE::default(), |_| WS_EX_TOPMOST),
            w!("VerbatimMatrixOwnWindow"),
            w!("Verbatim Matrix Own Window"),
            style,
            40,
            40,
            320,
            200,
            owner.map(|owner| HWND(isize::from(owner) as *mut core::ffi::c_void)),
            None,
            None,
            None,
        )
    };
    let window = made.expect("the window");
    // SAFETY: the window just made; the answer is whether it was visible.
    let _was_visible = unsafe { ShowWindow(window, SW_SHOWNA) };
    window.0 as isize
}

/// Runs the calling thread's message loop until its window is destroyed.
#[expect(unsafe_code, reason = "a message loop is raw calls")]
fn pump() {
    let mut message = MSG::default();
    // SAFETY: `message` is a local the call writes; no window filter.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.as_bool() {
        // SAFETY: the message just retrieved.
        unsafe { DispatchMessageW(&raw const message) };
    }
}

#[expect(unsafe_code, reason = "a window procedure is an extern function")]
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let key = match message {
        WM_KEYDOWN => Some(KeyMoved::Pressed(wparam.0)),
        WM_KEYUP => Some(KeyMoved::Released(wparam.0)),
        WM_DESTROY => {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            None
        }
        _ => None,
    };
    if let Some(key) = key {
        KEYS.with_borrow(|keys| {
            if let Some(keys) = keys {
                // The test may have stopped waiting.
                let _ = keys.send(key);
            }
        });
    }
    // SAFETY: this window's own message, passed on unchanged.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Brings `window` to the front, as the test agent does for the end-to-end
/// suite.
///
/// # Panics
///
/// When it does not come, with the step that failed.
pub fn bring_to_front(window: WindowHandle) {
    let handle = u64::try_from(isize::from(window)).expect("a window's handle is not negative");
    let outcome = set_foreground(handle, false);
    assert_eq!(
        outcome,
        ForegroundOutcome::InFront,
        "in front: {:?}",
        foreground_info()
    );
}

/// Waits until `window`'s thread has it as its active window: the thread has
/// begun to handle being brought to the front, which Windows tells it after
/// `window` is in front already, so what it is posted next comes after all it
/// does about that.
///
/// # Panics
///
/// When it does not within [`WAIT`].
pub fn until_active(window: WindowHandle) {
    let own = isize::from(window);
    until(window, |thread| thread.active == Some(own));
}

/// Waits until no window of `window`'s thread has its keyboard focus: the thread
/// has handled another program's window coming to the front.
///
/// # Panics
///
/// As [`until_active`].
pub fn until_unfocused(window: WindowHandle) {
    until(window, |thread| thread.focus.is_none());
}

/// Waits until `is` says so of the windows of `window`'s thread.
#[expect(
    clippy::disallowed_methods,
    reason = "Windows tells only the thread itself of its activation"
)]
fn until(window: WindowHandle, is: impl Fn(GuiThread) -> bool) {
    let (thread, _) = thread_and_process(isize::from(window)).expect("the window has a thread");
    let started = Instant::now();
    loop {
        let now = gui_thread(GuiOf::Thread(thread)).expect("the thread has windows");
        if is(now) {
            return;
        }
        assert!(started.elapsed() < WAIT, "still {now:?} after {WAIT:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
