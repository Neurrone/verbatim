//! The requests that type and press keys.

use std::io;
use std::sync::atomic::Ordering;
use std::time::Duration;

use verbatim_input::keys::KeyName;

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
        verbatim_control::send_keys::inject_transition(key, up, Some(number))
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
    let key = verbatim_control::send_keys::parse_key(name)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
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
    let combos = verbatim_control::send_keys::parse_all(keys)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
    let first = NEXT_INPUT.fetch_add(combos.len() as u64, Ordering::Relaxed);
    verbatim_control::send_keys::inject_numbered(&combos, first)
        .map(|input| ReplyPayload::KeysSent { input })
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
    let key = verbatim_control::send_keys::parse_key(name)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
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
        verbatim_control::send_keys::inject_transition(key, false, Some(number))?;
    }
    pacer.wait_for(due(repeats + 1))?;
    let last = first + u64::from(repeats) + 1;
    verbatim_control::send_keys::inject_transition(key, true, Some(last))?;
    held.pop();
    Ok(ReplyPayload::KeysSent { input: last })
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::transition;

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
