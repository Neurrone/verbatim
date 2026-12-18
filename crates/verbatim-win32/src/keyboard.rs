//! The keyboard as Core's stroke sender reaches it: whether Windows has a
//! key down, and keyboard inputs sent with one `SendInput`, which Windows
//! never interleaves with other input.

use verbatim_windows_calls::api::Injected;
use windows::Win32::Foundation::{GetLastError, SetLastError, WIN32_ERROR};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY,
};

/// One keyboard input to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyInput {
    /// The virtual-key code, 0 for a character typed as Unicode.
    pub vk: u16,
    /// The hardware scan code, or a Unicode character's UTF-16 unit.
    pub scan: u16,
    /// Whether it is an extended key.
    pub extended: bool,
    /// Whether it is a character typed as Unicode.
    pub unicode: bool,
    /// A release, or else a press.
    pub up: bool,
    /// Its `dwExtraInfo`.
    pub extra: usize,
}

/// Whether Windows has `vk` down now, as `GetAsyncKeyState` reads it.
#[must_use]
pub fn is_down(vk: u16) -> bool {
    // SAFETY: GetAsyncKeyState takes any virtual-key code.
    let state = unsafe { GetAsyncKeyState(i32::from(vk)) };
    state < 0
}

/// Sends `inputs`, in order, with one `SendInput`, and nothing when there
/// are none; how many Windows took.
#[must_use]
pub fn send(inputs: &[KeyInput]) -> Injected {
    let of = u32::try_from(inputs.len()).unwrap_or(u32::MAX);
    if inputs.is_empty() {
        return Injected::All(0);
    }
    let inputs: Vec<INPUT> = inputs.iter().map(|input| input_of(*input)).collect();
    let size = i32::try_from(size_of::<INPUT>()).unwrap_or(i32::MAX);
    // SAFETY: clears this thread's last error, so that the one read after
    // a short send is the send's, not an older call's.
    unsafe { SetLastError(WIN32_ERROR(0)) };
    // SAFETY: `inputs` is a slice of initialized INPUT values whose size is
    // passed as the API requires.
    let taken = unsafe { SendInput(&inputs, size) };
    // SAFETY: GetLastError reads this thread's last error.
    let code = unsafe { GetLastError() };
    if taken == of {
        return Injected::All(of);
    }
    Injected::Short {
        taken,
        of,
        code: i32::from_ne_bytes(code.0.to_ne_bytes()),
    }
}

/// `input` as Windows takes it.
fn input_of(input: KeyInput) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if input.unicode {
        flags |= KEYEVENTF_UNICODE;
    }
    if input.extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if input.up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(input.vk),
                wScan: input.scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: input.extra,
            },
        },
    }
}
