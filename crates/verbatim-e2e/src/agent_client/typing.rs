//! Typing and pressing keys through the agent.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{Frame, KeysTo, ReplyPayload, Request};

use super::{AgentClient, micros, unexpected};

impl AgentClient {
    /// Injects real OS key strokes on the agent's machine, where `to` is in
    /// front, each a plus-joined
    /// combination such as `shift+tab`, each numbered for the harness's
    /// barrier. Returns the last stroke's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a key name is
    /// unknown or another window is in front, in which case nothing was sent.
    pub fn send_keys(&mut self, keys: &[String], to: KeysTo) -> io::Result<u64> {
        match self.request(Request::SendKeys {
            keys: keys.to_vec(),
            to,
        })? {
            Frame::Reply {
                payload: ReplyPayload::KeysSent { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("SendKeys", &other))
            }
        }
    }

    /// Presses `key`, one key such as `control`, down on the agent's machine,
    /// where `to` is in front, and
    /// leaves it down until [`AgentClient::release_key`] releases it, or
    /// the connection ends, when the agent releases it. Numbered for the
    /// harness's barrier; returns its number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the key name
    /// is unknown, the key is already held on this connection or another
    /// window is in front.
    pub fn press_key(&mut self, key: &str, to: KeysTo) -> io::Result<u64> {
        match self.request(Request::PressKey {
            key: key.to_owned(),
            to,
        })? {
            Frame::Reply {
                payload: ReplyPayload::KeysSent { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("PressKey", &other))
            }
        }
    }

    /// Releases `key`, which [`AgentClient::press_key`] pressed on this
    /// connection. Numbered for the harness's barrier; returns its number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the key is not
    /// held on this connection.
    pub fn release_key(&mut self, key: &str) -> io::Result<u64> {
        match self.request(Request::ReleaseKey {
            key: key.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::KeysSent { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ReleaseKey", &other))
            }
        }
    }

    /// Asks whether `text` can be typed whole in the foreground window's keyboard
    /// layout, and types nothing.
    ///
    /// # Errors
    ///
    /// Returns an error naming the first character that cannot be, or if the request
    /// fails.
    pub fn can_type(&mut self, text: &str) -> io::Result<()> {
        match self.request(Request::CanType {
            text: text.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::Done,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CanType", &other))
            }
        }
    }

    /// Types `text` on the agent's machine, where `to` is in front, as real key
    /// presses, each character mapped
    /// to its key and shift state in the foreground window's keyboard
    /// layout and numbered for the harness's barrier. Returns the last
    /// character's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a character
    /// cannot be typed in that layout or another window is in front, in which
    /// case nothing was typed.
    pub fn type_text(&mut self, text: &str, to: KeysTo) -> io::Result<u64> {
        match self.request(Request::TypeText {
            text: text.to_owned(),
            to,
        })? {
            Frame::Reply {
                payload: ReplyPayload::TextTyped { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("TypeText", &other))
            }
        }
    }

    /// Holds `key` down with auto-repeat (`Request::RepeatKey`): its press,
    /// `repeats` more presses, the first `delay` after it and then
    /// `interval` apart, and its release `interval` after the last, each press
    /// only where `to` is in front.
    /// Returns the release's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the key name
    /// is unknown, in which case nothing was sent, or when another window came
    /// to the front, in which case the key is up again.
    pub fn repeat_key(
        &mut self,
        key: &str,
        delay: Duration,
        interval: Duration,
        repeats: u32,
        to: KeysTo,
    ) -> io::Result<u64> {
        let wait = delay.saturating_add(interval.saturating_mul(repeats));
        match self.request_waiting(
            Request::RepeatKey {
                key: key.to_owned(),
                delay_us: micros(delay),
                interval_us: micros(interval),
                repeats,
                to,
            },
            wait,
        )? {
            Frame::Reply {
                payload: ReplyPayload::KeysSent { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("RepeatKey", &other))
            }
        }
    }
}
