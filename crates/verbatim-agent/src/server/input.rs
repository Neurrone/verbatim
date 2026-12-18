//! The requests that type and press keys.

use std::io;
use std::sync::atomic::Ordering;
use std::time::Duration;

use verbatim_input::keys::KeyName;

use super::{NEXT_INPUT, error_frame};
use crate::protocol::{Frame, ReplyPayload};
use crate::typing;

/// Answers [`Request::PressKey`](crate::protocol::Request::PressKey) and [`Request::ReleaseKey`]: one key's
/// transition, down or with `up` up, numbered for the harness, refused for
/// a key the connection already holds, or, to release, does not.
pub(super) fn key_transition(
    held: &mut Vec<(String, KeyName)>,
    id: u64,
    name: &str,
    up: bool,
) -> Frame {
    let key = match verbatim_control::send_keys::parse_key(name) {
        Ok(key) => key,
        Err(message) => {
            return error_frame(id, &io::Error::new(io::ErrorKind::InvalidInput, message));
        }
    };
    let position = held.iter().position(|(held_name, _)| held_name == name);
    match (up, position) {
        (false, Some(_)) => {
            return error_frame(
                id,
                &io::Error::other(format!("{name:?} is already held on this connection")),
            );
        }
        (true, None) => {
            return error_frame(
                id,
                &io::Error::other(format!("{name:?} is not held on this connection")),
            );
        }
        (false, None) => held.push((name.to_owned(), key)),
        (true, Some(position)) => {
            held.remove(position);
        }
    }
    let number = NEXT_INPUT.fetch_add(1, Ordering::Relaxed);
    match verbatim_control::send_keys::inject_transition(key, up, Some(number)) {
        Ok(()) => Frame::Reply {
            to: id,
            payload: ReplyPayload::KeysSent { input: number },
        },
        Err(error) => error_frame(id, &error),
    }
}

/// Answers [`Request::SendKeys`](crate::protocol::Request::SendKeys), injecting nothing unless every key name
/// parses, each combination numbered for the harness.
pub(super) fn send_keys(id: u64, keys: &[String]) -> Frame {
    match verbatim_control::send_keys::parse_all(keys)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))
        .and_then(|combos| {
            let first = NEXT_INPUT.fetch_add(combos.len() as u64, Ordering::Relaxed);
            verbatim_control::send_keys::inject_numbered(&combos, first)
        }) {
        Ok(input) => Frame::Reply {
            to: id,
            payload: ReplyPayload::KeysSent { input },
        },
        Err(error) => error_frame(id, &error),
    }
}

/// Answers [`Request::TypeText`](crate::protocol::Request::TypeText), typing nothing unless every character can
/// be typed.
pub(super) fn type_text(id: u64, text: &str) -> Frame {
    let first = NEXT_INPUT.fetch_add(text.chars().count() as u64, Ordering::Relaxed);
    match typing::type_text(text, first) {
        Ok(input) => Frame::Reply {
            to: id,
            payload: ReplyPayload::TextTyped { input },
        },
        Err(error) => error_frame(id, &error),
    }
}

/// Answers [`Request::SendKeysPaced`]: every name is parsed first, then
/// each stroke is injected on its own, numbered as [`send_keys`] numbers
/// it, paced by [`crate::pace::Pacer`] `interval_us` apart.
pub(super) fn send_keys_paced(id: u64, keys: &[String], interval_us: u64) -> Frame {
    let sent = verbatim_control::send_keys::parse_all(keys)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))
        .and_then(|combos| {
            let first = NEXT_INPUT.fetch_add(combos.len() as u64, Ordering::Relaxed);
            let mut pacer = crate::pace::Pacer::new(Duration::from_micros(interval_us))?;
            let mut last = first.saturating_sub(1);
            for (index, combo) in combos.iter().enumerate() {
                pacer.wait_for(index)?;
                last = verbatim_control::send_keys::inject_numbered(
                    std::slice::from_ref(combo),
                    first + index as u64,
                )?;
            }
            Ok(last)
        });
    match sent {
        Ok(input) => Frame::Reply {
            to: id,
            payload: ReplyPayload::KeysSent { input },
        },
        Err(error) => error_frame(id, &error),
    }
}

/// Answers [`Request::RepeatKey`]: the key's press, `repeats` more presses
/// `delay_us` then `interval_us` apart, and its release `interval_us` after the
/// last, each numbered, paced by [`crate::pace::Pacer`] from the press. The connection holds the key until its release is sent,
/// so a failure part-way releases it as the connection ends.
pub(super) fn repeat_key(
    held: &mut Vec<(String, KeyName)>,
    id: u64,
    name: &str,
    (delay_us, interval_us): (u64, u64),
    repeats: u32,
) -> Frame {
    let sent = verbatim_control::send_keys::parse_key(name)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))
        .and_then(|key| {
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
                verbatim_control::send_keys::inject_transition(
                    key,
                    false,
                    Some(first + u64::from(index)),
                )?;
            }
            pacer.wait_for(due(repeats + 1))?;
            let last = first + u64::from(repeats) + 1;
            verbatim_control::send_keys::inject_transition(key, true, Some(last))?;
            held.pop();
            Ok(last)
        });
    match sent {
        Ok(input) => Frame::Reply {
            to: id,
            payload: ReplyPayload::KeysSent { input },
        },
        Err(error) => error_frame(id, &error),
    }
}

/// Answers [`Request::TypeTextPaced`]: every character is checked first,
/// then each is typed on its own, numbered as [`type_text`] numbers it,
/// paced by [`crate::pace::Pacer`] `interval_us` apart.
pub(super) fn type_text_paced(id: u64, text: &str, interval_us: u64) -> Frame {
    let first = NEXT_INPUT.fetch_add(text.chars().count() as u64, Ordering::Relaxed);
    match typing::type_text_paced(text, first, Duration::from_micros(interval_us)) {
        Ok(input) => Frame::Reply {
            to: id,
            payload: ReplyPayload::TextTyped { input },
        },
        Err(error) => error_frame(id, &error),
    }
}
