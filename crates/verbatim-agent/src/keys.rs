//! Reading whether a lock key is on, for
//! [`Request::KeyToggled`](crate::protocol::Request::KeyToggled): state a
//! test reads independently of the screen reader before it presses the
//! key, so the announcement it expects is fixed beforehand. And sending key
//! events so that none a key press needs undone is left.

use std::io;

use verbatim_win32::keyboard::{KeyInput, send};
use verbatim_windows_calls::api::Injected;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;

/// Whether the lock key `name` (a key name of the control plane's
/// vocabulary, such as `scrolllock`) is on.
///
/// A thread's view of the keyboard is taken from the system's when the
/// thread first reads it, and changes only with the input it handles
/// after that, so the read is made on a new thread, which has handled
/// none.
///
/// # Errors
///
/// Returns an error if `name` names no key.
pub fn toggled(name: &str) -> io::Result<bool> {
    let key = verbatim_input::keys::vk_from_name(name).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("no key named {name:?}"),
        )
    })?;
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                // SAFETY: takes any virtual-key code.
                let state = unsafe { GetKeyState(i32::from(key.vk)) };
                state & 1 != 0
            })
            .join()
            .map_err(|_| io::Error::other("the key-state thread panicked"))
    })
}

/// Sends `inputs`, in order, with one `SendInput`. Where Windows takes only the
/// first of them, as when another desktop gets the input meanwhile, the keys
/// those left down are released again.
///
/// # Errors
///
/// Windows took fewer than it was given: how many, and whether a key they
/// pressed may still be down.
pub(crate) fn send_whole(inputs: &[KeyInput]) -> io::Result<()> {
    let Injected::Short { taken, of, .. } = send(inputs) else {
        return Ok(());
    };
    let undoing = releases(inputs, usize::try_from(taken).unwrap_or(usize::MAX));
    let left = match send(&undoing) {
        Injected::All(_) => "",
        Injected::Short { .. } => ", and the keys it had pressed could not all be released",
    };
    Err(io::Error::other(format!(
        "SendInput injected {taken} of {of} events{left}"
    )))
}

/// The releases of the keys that the first `taken` of `inputs` leave down, the
/// last pressed first. They carry no number: they are of no key stroke a test
/// sent.
fn releases(inputs: &[KeyInput], taken: usize) -> Vec<KeyInput> {
    let mut down: Vec<KeyInput> = Vec::new();
    for input in inputs.iter().take(taken) {
        down.retain(|key| (key.vk, key.extended) != (input.vk, input.extended));
        if !input.up {
            down.push(KeyInput {
                up: true,
                extra: 0,
                ..*input
            });
        }
    }
    down.reverse();
    down
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Windows took of a press is undone, whichever part of it that was.
    #[test]
    fn the_keys_a_part_of_a_press_left_down_are_released() {
        let key = |vk, up| KeyInput::key(vk, None, up, 7);
        let (control, tab) = (0x11, 0x09);
        let press = [
            key(control, false),
            key(tab, false),
            key(tab, true),
            key(control, true),
        ];
        let undone = |taken| -> Vec<(u16, bool)> {
            let releases = releases(&press, taken);
            releases.iter().map(|key| (key.vk, key.up)).collect()
        };
        assert_eq!(undone(0), []);
        assert_eq!(undone(1), [(control, true)]);
        assert_eq!(undone(2), [(tab, true), (control, true)]);
        assert_eq!(undone(3), [(control, true)]);
        assert_eq!(undone(4), []);
    }
}
