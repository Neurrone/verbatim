//! The requests that type and press keys.

use std::io;
use std::sync::atomic::Ordering;
use std::time::Duration;

use verbatim_input::combo::{KeyTransition, ParsedCombo, parse_all, parse_key};
use verbatim_input::harness;
use verbatim_input::keys::KeyName;
use verbatim_win32::keyboard::KeyInput;

use super::NEXT_INPUT;
use crate::keys::send_whole;
use crate::protocol::{KeysTo, ReplyPayload};
use crate::{desktop, typing};

/// Answers [`Request::PressKey`](crate::protocol::Request::PressKey): one key
/// down, numbered for the harness, where `to` is in front, and refused for a key
/// the connection already holds.
pub(super) fn press_key(
    held: &mut Vec<(String, KeyName)>,
    name: &str,
    to: KeysTo,
) -> io::Result<ReplyPayload> {
    require_in_front(to)?;
    key_transition(held, name, false)
}

/// Answers [`Request::ReleaseKey`](crate::protocol::Request::ReleaseKey): one
/// key up, numbered for the harness, and refused for one the connection does not
/// hold.
pub(super) fn release_key(
    held: &mut Vec<(String, KeyName)>,
    name: &str,
) -> io::Result<ReplyPayload> {
    key_transition(held, name, true)
}

fn key_transition(
    held: &mut Vec<(String, KeyName)>,
    name: &str,
    up: bool,
) -> io::Result<ReplyPayload> {
    let number = NEXT_INPUT.fetch_add(1, Ordering::Relaxed);
    transition(held, name, up, |key| {
        inject_transition(key, up, Some(number))
    })?;
    Ok(ReplyPayload::KeysSent { input: number })
}

/// Fails unless `to` is in front now, naming what is.
fn require_in_front(to: KeysTo) -> io::Result<()> {
    let KeysTo::Window(window) = to else {
        return Ok(());
    };
    let front = desktop::foreground_window();
    if desktop::have_one_root_owner(window, front) {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "no key was sent, since window {window:#x} was not in front: {:?} was",
        desktop::foreground_info().foreground
    )))
}

/// Makes one key's transition by `inject`, and keeps in `held` the keys that may be
/// down: one from before its press, and until its release was injected, so that a key
/// whose release failed is released as the connection ends.
fn transition(
    held: &mut Vec<(String, KeyName)>,
    name: &str,
    up: bool,
    inject: impl FnOnce(KeyName) -> io::Result<()>,
) -> io::Result<()> {
    let key =
        parse_key(name).map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
    let position = held.iter().position(|(held_name, _)| held_name == name);
    match (up, position) {
        (false, Some(_)) => {
            return Err(io::Error::other(format!(
                "{name:?} is already held on this connection"
            )));
        }
        (true, None) => {
            return Err(io::Error::other(format!(
                "{name:?} is not held on this connection"
            )));
        }
        (false, None) => held.push((name.to_owned(), key)),
        (true, Some(position)) => {
            inject(key)?;
            held.remove(position);
            return Ok(());
        }
    }
    inject(key)
}

/// Answers [`Request::SendKeys`](crate::protocol::Request::SendKeys), injecting nothing unless every key name
/// parses and `to` is in front, each combination numbered for the harness.
pub(super) fn send_keys(keys: &[String], to: KeysTo) -> io::Result<ReplyPayload> {
    let combos =
        parse_all(keys).map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
    let first = NEXT_INPUT.fetch_add(combos.len() as u64, Ordering::Relaxed);
    require_in_front(to)?;
    inject_numbered(&combos, first).map(|input| ReplyPayload::KeysSent { input })
}

/// Answers [`Request::TypeText`](crate::protocol::Request::TypeText), typing nothing unless every character can
/// be typed and `to` is in front.
pub(super) fn type_text(text: &str, to: KeysTo) -> io::Result<ReplyPayload> {
    require_in_front(to)?;
    let first = NEXT_INPUT.fetch_add(text.chars().count() as u64, Ordering::Relaxed);
    typing::type_text(text, first).map(|input| ReplyPayload::TextTyped { input })
}

/// Answers [`Request::RepeatKey`]: the key's press, `repeats` more presses
/// `delay_us` then `interval_us` apart, and its release `interval_us` after the
/// last, each numbered, paced by [`crate::pace::Pacer`] from the press, and each
/// press only where `to` is in front. The connection holds the key until its
/// release is sent, so that it is released as the connection ends if that
/// failed.
pub(super) fn repeat_key(
    held: &mut Vec<(String, KeyName)>,
    name: &str,
    (delay_us, interval_us): (u64, u64),
    repeats: u32,
    to: KeysTo,
) -> io::Result<ReplyPayload> {
    let key =
        parse_key(name).map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
    let first = NEXT_INPUT.fetch_add(u64::from(repeats) + 2, Ordering::Relaxed);
    let mut pacer = crate::pace::Pacer::new(Duration::from_micros(1))?;
    let due = |index: u32| -> usize {
        let after = if index == 0 {
            0
        } else {
            delay_us.saturating_add(interval_us.saturating_mul(u64::from(index - 1)))
        };
        usize::try_from(after).unwrap_or(usize::MAX)
    };
    let last = first + u64::from(repeats) + 1;
    held_down(
        repeats,
        |index| {
            pacer.wait_for(due(index))?;
            if index <= repeats {
                require_in_front(to)?;
            }
            Ok(())
        },
        |index, up| {
            if index == 0 {
                held.push((name.to_owned(), key));
            }
            inject_transition(key, up, Some(first + u64::from(index)))?;
            if up {
                held.pop();
            }
            Ok(())
        },
    )?;
    Ok(ReplyPayload::KeysSent { input: last })
}

/// Presses a key by `inject`, `repeats` times more, and releases it, each event
/// by its index and with whether it is the release, once `may_go` has let it.
/// Where that stops it, or a press fails, the key is released at once if it went
/// down.
fn held_down(
    repeats: u32,
    mut may_go: impl FnMut(u32) -> io::Result<()>,
    mut inject: impl FnMut(u32, bool) -> io::Result<()>,
) -> io::Result<()> {
    let release = repeats + 1;
    for index in 0..release {
        if let Err(stopped) = may_go(index).and_then(|()| inject(index, false)) {
            if index > 0 {
                inject(release, true)?;
            }
            return Err(stopped);
        }
    }
    let waited = may_go(release);
    inject(release, true)?;
    waited
}

/// Sends one transition of `key`, down or, with `up`, up, as a stroke
/// of its own: numbered `number` for the end-to-end harness, and marked as
/// the stroke's last event, when a number is given
/// ([`verbatim_input::harness`]), so Verbatim reports it handled once the
/// key's transition has been handed on.
///
/// # Errors
///
/// As [`send_whole`].
pub(super) fn inject_transition(key: KeyName, up: bool, number: Option<u64>) -> io::Result<()> {
    let extra = number.map_or(0, |number| numbered_as(number, true));
    send_whole(&[KeyInput::key(key.vk, key.extended, up, extra)])
}

/// Sends every one of `combos` with one `SendInput`, in order, numbered for the
/// end-to-end harness ([`verbatim_input::harness`]): the first combo is `first`, the next
/// `first + 1`, and so on. Returns the last combo's number, or
/// `first - 1` when `combos` is empty.
///
/// # Errors
///
/// As [`send_whole`], and when the numbers would pass `u64`'s range, before
/// anything is sent.
fn inject_numbered(combos: &[ParsedCombo], first: u64) -> io::Result<u64> {
    let last = u64::try_from(combos.len())
        .ok()
        .and_then(|count| first.checked_add(count))
        .and_then(|next| next.checked_sub(1))
        .ok_or_else(|| {
            io::Error::other(format!(
                "{} combos cannot be numbered from {first}",
                combos.len()
            ))
        })?;
    send_whole(&numbered(combos, first))?;
    Ok(last)
}

/// The key events of `combos`, each carrying its combo's number, counted from
/// `first`, and each combo's last marked as the last.
fn numbered(combos: &[ParsedCombo], first: u64) -> Vec<KeyInput> {
    combos
        .iter()
        .zip(first..)
        .flat_map(|(combo, number)| {
            let transitions = combo.transitions();
            let count = transitions.len();
            transitions
                .into_iter()
                .enumerate()
                .map(move |(position, KeyTransition { key, up })| {
                    let extra = numbered_as(number, position + 1 == count);
                    KeyInput::key(key.vk, key.extended, up, extra)
                })
        })
        .collect()
}

/// The extra information of a key event of stroke `number`, its last with `last`.
fn numbered_as(number: u64, last: bool) -> usize {
    usize::try_from(harness::encode(number, last)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::io;

    use verbatim_input::combo::parse_all;
    use verbatim_input::harness::{NumberedKey, decode};

    use super::{held_down, numbered, transition};

    /// Each combination's events carry its own number, and only the last of each
    /// is marked as the last, its modifier's release where it has one.
    #[test]
    fn only_a_combinations_last_event_is_marked_as_its_last() {
        let combos = parse_all(&["shift+tab".to_owned(), "enter".to_owned()]).expect("two combos");
        let marks: Vec<(u64, bool)> = numbered(&combos, 7)
            .iter()
            .map(|input| {
                let extra = u64::try_from(input.extra).expect("64 bits");
                let NumberedKey { number, last } = decode(extra).expect("a number");
                (number, last)
            })
            .collect();
        assert_eq!(
            marks,
            [
                (7, false),
                (7, false),
                (7, false),
                (7, true),
                (8, false),
                (8, true)
            ]
        );
    }

    /// A held key stops, released, before the repeat at which its window is no
    /// longer in front, and is not pressed at all where that is the first.
    #[test]
    fn a_held_key_is_released_once_another_window_is_in_front() {
        let sent = |goes: u32| {
            let mut sent = Vec::new();
            let look = |index| {
                if index < goes {
                    Ok(())
                } else {
                    Err(io::Error::other("another window"))
                }
            };
            let held = held_down(2, look, |index, up| {
                sent.push((index, up));
                Ok(())
            });
            (held.is_ok(), sent)
        };
        assert_eq!(sent(0), (false, vec![]));
        assert_eq!(sent(2), (false, vec![(0, false), (1, false), (3, true)]));
        let whole = vec![(0, false), (1, false), (2, false), (3, true)];
        assert_eq!(sent(4), (true, whole));
    }

    /// A key whose release was not injected is held still, for the connection's end to
    /// release, and one whose release was is not.
    #[test]
    fn a_key_is_held_until_its_release_is_injected() {
        let mut held = Vec::new();
        transition(&mut held, "alt", false, |_| Ok(())).expect("pressed");
        let failed = transition(&mut held, "alt", true, |_| Err(io::Error::other("no")));
        assert!(failed.is_err());
        assert_eq!(held.len(), 1);
        transition(&mut held, "alt", true, |_| Ok(())).expect("released");
        assert_eq!(held, []);
    }
}
