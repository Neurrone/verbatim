//! The count's crossing and reset, and the window's raw input.

use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VK_F24,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_RAWINPUT,
    WM_INPUT,
};

use super::*;

/// The count crosses once, at the eleventh transition since the last call,
/// and goes on counting without crossing again; a call starts it again, so
/// the next eleven cross again.
#[test]
fn the_count_crosses_at_eleven_once_and_a_call_resets_it() {
    let mut count = RawCount::default();
    let reports =
        |count: &mut RawCount, times: u32| (0..times).map(|_| count.reported()).collect::<Vec<_>>();
    let first = reports(&mut count, 10);
    assert!(first.iter().all(|counted| *counted == Counted::Counted));
    assert_eq!(count.reported(), Counted::Crossed, "the eleventh");
    assert_eq!(reports(&mut count, 30), vec![Counted::Counted; 30]);

    count.called();
    assert_eq!(reports(&mut count, 10), vec![Counted::Counted; 10]);
    count.called();
    assert_eq!(reports(&mut count, 10), vec![Counted::Counted; 10]);
    assert_eq!(count.reported(), Counted::Crossed, "eleven since the call");
}

/// A raw input that cannot be read is told the first time only.
#[test]
fn an_unread_input_is_told_once() {
    let mut count = RawCount::default();
    assert!(count.unread());
    assert!(!count.unread());
    count.called();
    assert!(!count.unread());
}

/// A key transition, `F24` pressed or released, injected on the desktop.
fn f24(up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_F24,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// A message-only window registered as the hook thread registers it takes
/// `WM_INPUT` for an injected key's two transitions, with no window of its
/// own in front, which Microsoft's pages do not say
/// (`docs/design/containment.md`, section 4). F24, which no application
/// here binds, goes to the window in front.
#[test]
#[ignore = "injects a key on the desktop"]
fn a_message_only_window_takes_the_keyboards_raw_input() {
    let window = RawInputWindow::register().expect("the window registers");
    let inputs = [f24(false), f24(true)];
    // SAFETY: two complete keyboard inputs of their own size.
    let sent = unsafe { SendInput(&inputs, i32::try_from(size_of::<INPUT>()).unwrap()) };
    assert_eq!(sent, 2);
    let mut keyboard = 0;
    let deadline = Instant::now() + Duration::from_secs(2);
    while keyboard < 2 && Instant::now() < deadline {
        let mut msg = MSG::default();
        // SAFETY: an owned message buffer, for this thread's messages.
        if unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_INPUT && msg.hwnd == window.window {
                assert_eq!(read(msg.lParam).expect("its header"), RawInput::Keyboard);
                keyboard += 1;
            }
            // SAFETY: the message just taken.
            unsafe { DispatchMessageW(&raw const msg) };
        } else {
            let left = deadline.saturating_duration_since(Instant::now());
            let left = u32::try_from(left.as_millis()).unwrap();
            // SAFETY: waits on no handle, for this thread's raw input.
            let _ = unsafe { MsgWaitForMultipleObjects(None, false, left, QS_RAWINPUT) };
        }
    }
    assert_eq!(keyboard, 2, "a WM_INPUT for each transition");
}

/// Ports that keep the virtual-key code of each transition the hook
/// decided, and carry out no effect on speech.
struct Decided(std::sync::Arc<std::sync::Mutex<Vec<u16>>>);

impl crate::ports::Outlet for Decided {
    fn speech(&mut self, _: verbatim_input::KeySpeechEffect, _: verbatim_model::KeySeq) {}

    fn decided(
        &mut self,
        _: verbatim_model::KeySeq,
        _: u64,
        (event, _): (verbatim_input::KeyEvent, verbatim_input::KeySource),
        _: &verbatim_input::Decision,
    ) {
        self.0.lock().unwrap().push(event.vk);
    }

    fn report(&mut self, _: crate::KeyReport) {}

    fn takes_typing(&self) -> bool {
        false
    }
}

/// Takes this thread's messages for `duration`, dispatching each, or until
/// `done` holds.
fn pump_until(duration: Duration, done: impl Fn() -> bool) {
    let deadline = Instant::now() + duration;
    while !done() && Instant::now() < deadline {
        let mut msg = MSG::default();
        // SAFETY: an owned message buffer, for this thread's messages.
        if unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: the message just taken.
            unsafe { DispatchMessageW(&raw const msg) };
        } else {
            // SAFETY: waits on no handle, for any input of this thread.
            let _ = unsafe {
                MsgWaitForMultipleObjects(
                    None,
                    false,
                    10,
                    windows::Win32::UI::WindowsAndMessaging::QS_ALLINPUT,
                )
            };
        }
    }
}

/// The real hook thread, its raw input registered, is still called for a
/// key while a window of its own process is in front, as Core's popup menu
/// and dialogs are: measured, Windows calls no low-level keyboard hook of a
/// process with the keyboard's raw input registered while a window of that
/// process is in front (`verbatim_menu_exit`; `docs/design/containment.md`,
/// section 4). The window is taken to the front with a Control tap first,
/// as Core's popup menu is (`verbatim-gui`'s `raise`), then F24, which no
/// application here binds, is pressed and released.
#[test]
#[ignore = "injects keys and takes the foreground on the desktop"]
fn a_window_of_the_hooks_process_in_front_still_has_its_keys_hooked() {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, SetForegroundWindow,
        WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };
    use windows::core::w;

    let keys = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let hook = crate::InputHook::start(
        verbatim_input::state::DecisionConfig::default(),
        verbatim_input::GestureMap::new([]),
        (
            crate::KeyPorts::of(Decided(std::sync::Arc::clone(&keys))),
            crate::ForegroundView::new().1,
            verbatim_process::guardian::page::StampWriter::private().1,
        ),
        || std::process::abort(),
    )
    .expect("the hook starts");

    // SAFETY: takes no pointer; this process's module.
    let module = unsafe { GetModuleHandleW(None) }.unwrap();
    let class = w!("VerbatimHookedInFront");
    let description = WNDCLASSEXW {
        cbSize: CLASS_SIZE,
        lpfnWndProc: Some(count_window),
        hInstance: module.into(),
        lpszClassName: class,
        ..WNDCLASSEXW::default()
    };
    // SAFETY: `description` is complete.
    let _ = unsafe { RegisterClassExW(&raw const description) };
    // SAFETY: a top-level window of the class above, of no menu and no
    // creation data.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Verbatim hook test"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100,
            100,
            300,
            200,
            None,
            None,
            Some(module.into()),
            None,
        )
    }
    .unwrap();
    let control = |up| {
        let mut input = f24(up);
        input.Anonymous.ki.wVk = VK_CONTROL;
        input
    };
    let size = i32::try_from(size_of::<INPUT>()).unwrap();
    // SAFETY: two complete keyboard inputs of their own size.
    unsafe { SendInput(&[control(false), control(true)], size) };
    pump_until(Duration::from_millis(100), || false);
    // SAFETY: this thread's own window.
    let taken = unsafe { SetForegroundWindow(window) }.as_bool();
    pump_until(Duration::from_millis(200), || false);
    // SAFETY: a local read with no preconditions.
    let front = unsafe { GetForegroundWindow() };
    assert!(taken && front == window, "the test's window is in front");

    let before = keys.lock().unwrap().len();
    // SAFETY: two complete keyboard inputs of their own size.
    let sent = unsafe { SendInput(&[f24(false), f24(true)], size) };
    assert_eq!(sent, 2);
    let f24s = || {
        keys.lock().unwrap()[before..]
            .iter()
            .filter(|vk| **vk == VK_F24.0)
            .count()
    };
    pump_until(Duration::from_secs(2), || f24s() == 2);
    let hooked = f24s();
    // SAFETY: this thread's own window.
    unsafe {
        let _ = DestroyWindow(window);
    }
    drop(hook);
    assert_eq!(hooked, 2, "the hook decided both of F24's transitions");
}
