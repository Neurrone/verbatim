//! The requests that type and press keys.

use std::io;
use std::sync::atomic::Ordering;
use std::time::Duration;

use verbatim_input::combo::{KeyTransition, ParsedCombo, parse_all, parse_key};
use verbatim_input::harness;
use verbatim_input::keys::KeyName;
use verbatim_win32::keyboard::{KeyInput, send_all};

use super::NEXT_INPUT;
use crate::protocol::ReplyPayload;
use crate::typing;

/// Answers [`Request::PressKey`](crate::protocol::Request::PressKey) and [`Request::ReleaseKey`]: one key's
/// transition, down or with `up` up, numbered for the harness, refused for
/// a key the connection already holds, or, to release, does not.
pub(super) fn key_transition(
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
/// parses, each combination numbered for the harness.
pub(super) fn send_keys(keys: &[String]) -> io::Result<ReplyPayload> {
    let combos =
        parse_all(keys).map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
    let first = NEXT_INPUT.fetch_add(combos.len() as u64, Ordering::Relaxed);
    inject_numbered(&combos, first).map(|input| ReplyPayload::KeysSent { input })
}

/// Answers [`Request::TypeText`](crate::protocol::Request::TypeText), typing nothing unless every character can
/// be typed.
pub(super) fn type_text(text: &str) -> io::Result<ReplyPayload> {
    let first = NEXT_INPUT.fetch_add(text.chars().count() as u64, Ordering::Relaxed);
    typing::type_text(text, first).map(|input| ReplyPayload::TextTyped { input })
}

/// Answers [`Request::RepeatKey`]: the key's press, `repeats` more presses
/// `delay_us` then `interval_us` apart, and its release `interval_us` after the
/// last, each numbered, paced by [`crate::pace::Pacer`] from the press. The connection holds the key until its release is sent,
/// so a failure part-way releases it as the connection ends.
pub(super) fn repeat_key(
    held: &mut Vec<(String, KeyName)>,
    name: &str,
    (delay_us, interval_us): (u64, u64),
    repeats: u32,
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
    held.push((name.to_owned(), key));
    for index in 0..=repeats {
        pacer.wait_for(due(index))?;
        let number = first + u64::from(index);
        inject_transition(key, false, Some(number))?;
    }
    pacer.wait_for(due(repeats + 1))?;
    let last = first + u64::from(repeats) + 1;
    inject_transition(key, true, Some(last))?;
    held.pop();
    Ok(ReplyPayload::KeysSent { input: last })
}

/// Sends one transition of `key`, down or, with `up`, up, as a stroke
/// of its own: numbered `number` for the end-to-end harness, and marked as
/// the stroke's last event, when a number is given
/// ([`verbatim_input::harness`]), so Verbatim reports it handled once the
/// key's transition has been handed on.
///
/// # Errors
///
/// As [`send_all`].
pub(super) fn inject_transition(key: KeyName, up: bool, number: Option<u64>) -> io::Result<()> {
    let extra = number.map_or(0, |number| harness::encode(number, true));
    send_all(&[key_input(KeyTransition { key, up }, extra)])
}

/// Sends every one of `combos` with one `SendInput`, in order, numbered for the
/// end-to-end harness ([`verbatim_input::harness`]): the first combo is `first`, the next
/// `first + 1`, and so on. Returns the last combo's number, or
/// `first - 1` when `combos` is empty.
///
/// # Errors
///
/// As [`send_all`], and when the numbers would pass `u64`'s range, before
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
    send_all(&numbered(combos, first))?;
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
                .map(move |(position, transition)| {
                    key_input(transition, harness::encode(number, position + 1 == count))
                })
        })
        .collect()
}

/// `transition` as Windows is given it, with `extra` as its extra information.
fn key_input(transition: KeyTransition, extra: u64) -> KeyInput {
    KeyInput {
        vk: transition.key.vk,
        scan: 0,
        extended: transition.key.extended == Some(true),
        unicode: false,
        up: transition.up,
        extra: usize::try_from(extra).unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use verbatim_input::combo::parse_all;
    use verbatim_input::harness::{NumberedKey, decode};

    use super::{numbered, transition};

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
