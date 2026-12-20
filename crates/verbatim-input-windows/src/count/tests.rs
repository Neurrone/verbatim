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
