//! A window of the test's own, shown, which tells the test each key it is
//! given, and how a test brings a window to the front.

use std::cell::RefCell;
use std::sync::mpsc;
use std::thread::JoinHandle;

use verbatim_agent::desktop::{foreground_info, set_foreground};
use verbatim_agent::protocol::ForegroundOutcome;
use verbatim_model::WindowHandle;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, SW_SHOWNA, SetCursorPos, SetForegroundWindow,
    ShowWindow, WM_CLOSE, WM_DESTROY, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONUP, WNDCLASSW, WS_EX_TOPMOST,
    WS_OVERLAPPEDWINDOW, WindowFromPoint,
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
    /// Where it tells that it was clicked.
    static CLICKS: RefCell<Option<mpsc::Sender<()>>> = const { RefCell::new(None) };
}

/// A window of this process's on a thread of its own, closed when dropped.
pub struct OwnWindow {
    window: WindowHandle,
    keys: mpsc::Receiver<KeyMoved>,
    clicks: mpsc::Receiver<()>,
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
        let (made, window) = mpsc::channel();
        let (told, keys) = mpsc::channel();
        let (clicked, clicks) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            KEYS.set(Some(told));
            CLICKS.set(Some(clicked));
            made.send(create()).expect("the test waits");
            pump();
        });
        let window = window.recv_timeout(WAIT).expect("the window is made");
        Self {
            window: WindowHandle::new(window).expect("a window"),
            keys,
            clicks,
            thread: Some(thread),
        }
    }

    /// Shows the window and brings it to the front by a plain request, or by a
    /// click in it, as a user does, where Windows refuses the request. Windows
    /// then lets this process, whose window is in front, bring others there
    /// ([`bring_to_front`]) (Claude, 2026-12-24).
    ///
    /// # Panics
    ///
    /// When another window is over it, or it does not come to the front.
    pub fn show_in_front() -> Self {
        let own = Self::show();
        if !ask_for_front(own.window) {
            click(own.window);
            own.clicks.recv_timeout(WAIT).unwrap_or_else(|error| {
                panic!("the window is not clicked: {error}; {:?}", foreground_info())
            });
        }
        let front = verbatim_win32::window::foreground_window_handle();
        assert_eq!(
            front,
            Some(isize::from(own.window)),
            "{:?}",
            foreground_info()
        );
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

/// Asks Windows to bring `window` to the front: whether it is there.
#[expect(unsafe_code, reason = "SetForegroundWindow takes a raw window handle")]
fn ask_for_front(window: WindowHandle) -> bool {
    let hwnd = HWND(isize::from(window) as *mut core::ffi::c_void);
    // SAFETY: a window of this process's.
    let accepted = unsafe { SetForegroundWindow(hwnd) }.as_bool();
    accepted && set_foreground(raw_handle(window)) == ForegroundOutcome::InFront
}

/// `window`'s handle as the test agent takes one.
fn raw_handle(window: WindowHandle) -> u64 {
    u64::try_from(isize::from(window)).expect("a window's handle is not negative")
}

/// Clicks the middle of `window`, once sure that it is what is there.
#[expect(unsafe_code, reason = "the pointer and its clicks are raw calls")]
fn click(window: WindowHandle) {
    let hwnd = HWND(isize::from(window) as *mut core::ffi::c_void);
    let mut client = RECT::default();
    // SAFETY: a window of this process's; the rectangle is a local.
    unsafe { GetClientRect(hwnd, &raw mut client) }.expect("the window's place");
    let mut at = POINT {
        x: client.right / 2,
        y: client.bottom / 2,
    };
    // SAFETY: as above, with a point.
    assert!(unsafe { ClientToScreen(hwnd, &raw mut at) }.as_bool());
    // SAFETY: takes any point.
    assert_eq!(
        unsafe { WindowFromPoint(at) },
        hwnd,
        "another window is over it"
    );
    // SAFETY: takes any point.
    unsafe { SetCursorPos(at.x, at.y) }.expect("the pointer moves");
    let input = [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP].map(|flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..MOUSEINPUT::default()
            },
        },
    });
    let size = i32::try_from(size_of::<INPUT>()).expect("a size");
    // SAFETY: initialized inputs, with their size.
    assert_eq!(
        unsafe { SendInput(&input, size) },
        2,
        "Windows takes the click"
    );
}

/// Makes the window on the calling thread; its handle.
#[expect(unsafe_code, reason = "a window's class and creation are raw calls")]
fn create() -> isize {
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        lpszClassName: w!("VerbatimMatrixOwnWindow"),
        ..WNDCLASSW::default()
    };
    // Registered again by each window after the first, which Windows refuses
    // and which changes nothing.
    // SAFETY: a class whose name and procedure live as long as the process.
    let _registered = unsafe { RegisterClassW(&raw const class) };
    // SAFETY: the class is registered; no parent, menu or creation data.
    let made = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            w!("VerbatimMatrixOwnWindow"),
            w!("Verbatim Matrix Own Window"),
            WS_OVERLAPPEDWINDOW,
            40,
            40,
            320,
            200,
            None,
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
    if message == WM_LBUTTONUP {
        CLICKS.with_borrow(|clicks| {
            if let Some(clicks) = clicks {
                // The test may have stopped waiting.
                let _ = clicks.send(());
            }
        });
    }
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
    let outcome = set_foreground(raw_handle(window));
    assert_eq!(
        outcome,
        ForegroundOutcome::InFront,
        "in front: {:?}",
        foreground_info()
    );
}
