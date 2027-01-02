//! Reading whether a lock key is on, for
//! [`Request::KeyToggled`](crate::protocol::Request::KeyToggled): state a
//! test reads independently of the screen reader before it presses the
//! key, so the announcement it expects is fixed beforehand. And sending key
//! events so that no key a test pressed is left down.

use std::io;

use verbatim_win32::keyboard::{KeyInput, is_down, send, send_all};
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
pub(crate) fn toggled(name: &str) -> io::Result<bool> {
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

/// The keys held with others, by virtual-key code and whether each is an
/// extended key: Shift, Control and Alt of each side, both Windows keys, and the
/// screen readers' own, Insert of each place and Caps Lock.
const MODIFIERS: [(u16, bool); 11] = [
    (0xA0, false),
    (0xA1, true),
    (0xA2, false),
    (0xA3, true),
    (0xA4, false),
    (0xA5, true),
    (0x5B, true),
    (0x5C, true),
    (0x2D, true),
    (0x2D, false),
    (0x14, false),
];

/// The releases of the [`MODIFIERS`] that `is_down` says are down.
fn modifiers_up(is_down: impl Fn(u16) -> bool) -> Vec<KeyInput> {
    let down = MODIFIERS.iter().filter(|(vk, _)| is_down(*vk));
    down.map(|&(vk, extended)| KeyInput::key(vk, Some(extended), true, 0))
        .collect()
}

/// Releases every modifier key that is down, whoever pressed it.
pub fn release_modifiers() {
    if let Err(error) = send_all(&modifiers_up(is_down)) {
        tracing::warn!(%error, "a modifier key may still be down");
    }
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

    /// Only the modifiers that are down are released.
    #[test]
    fn a_modifier_left_down_is_released() {
        let released = |down: &[u16]| -> Vec<(u16, bool)> {
            let releases = modifiers_up(|vk| down.contains(&vk));
            releases.iter().map(|key| (key.vk, key.up)).collect()
        };
        assert_eq!(released(&[]), []);
        assert_eq!(released(&[0x41, 0xA4]), [(0xA4, true)]);
    }
}
