//! Typing and pressing keys through the agent.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{Frame, ReplyPayload, Request};

use super::{AgentClient, unexpected};

impl AgentClient {
    /// Injects real OS key strokes on the agent's machine, each a plus-joined
    /// combination such as `shift+tab`, each numbered for the harness's
    /// barrier. Returns the last stroke's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a key name is
    /// unknown, in which case nothing was sent.
    pub fn send_keys(&mut self, keys: &[String]) -> io::Result<u64> {
        match self.request(Request::SendKeys {
            keys: keys.to_vec(),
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

    /// Presses `key`, one key such as `control`, down on the agent's machine and
    /// leaves it down until [`AgentClient::release_key`] releases it, or
    /// the connection ends, when the agent releases it. Numbered for the
    /// harness's barrier; returns its number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the key name
    /// is unknown or the key is already held on this connection.
    pub fn press_key(&mut self, key: &str) -> io::Result<u64> {
        match self.request(Request::PressKey {
            key: key.to_owned(),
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

    /// Types `text` on the agent's machine as real key presses, each character mapped
    /// to its key and shift state in the foreground window's keyboard
    /// layout and numbered for the harness's barrier. Returns the last
    /// character's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a character
    /// cannot be typed in that layout, in which case nothing was typed.
    pub fn type_text(&mut self, text: &str) -> io::Result<u64> {
        match self.request(Request::TypeText {
            text: text.to_owned(),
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

    /// Injects `keys` as [`AgentClient::send_keys`] does, one stroke every
    /// `interval_ms` (`Request::SendKeysPaced`), for a measurement
    /// workload's rate of key presses. Returns the last stroke's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a key name is
    /// unknown, in which case nothing was sent.
    pub fn send_keys_paced(&mut self, keys: &[String], interval_ms: u32) -> io::Result<u64> {
        let wait = Duration::from_millis(u64::from(interval_ms) * keys.len() as u64);
        match self.request_waiting(
            Request::SendKeysPaced {
                keys: keys.to_vec(),
                interval_ms,
            },
            wait,
        )? {
            Frame::Reply {
                payload: ReplyPayload::KeysSent { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("SendKeysPaced", &other))
            }
        }
    }

    /// Holds `key` down with auto-repeat (`Request::RepeatKey`): its press,
    /// `repeats` more presses, the first `delay_ms` after it and then
    /// `interval_ms` apart, and its release `interval_ms` after the last.
    /// Returns the release's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the key name
    /// is unknown, in which case nothing was sent.
    pub fn repeat_key(
        &mut self,
        key: &str,
        delay_ms: u32,
        interval_ms: u32,
        repeats: u32,
    ) -> io::Result<u64> {
        let wait = Duration::from_millis(u64::from(delay_ms + interval_ms * repeats));
        match self.request_waiting(
            Request::RepeatKey {
                key: key.to_owned(),
                delay_ms,
                interval_ms,
                repeats,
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

    /// Types `text` as [`AgentClient::type_text`] does, one character
    /// every `interval_ms` (`Request::TypeTextPaced`), for a measurement
    /// workload's typing rate. Returns the last character's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a character
    /// cannot be typed in that layout, in which case nothing was typed.
    pub fn type_text_paced(&mut self, text: &str, interval_ms: u32) -> io::Result<u64> {
        let wait = Duration::from_millis(u64::from(interval_ms) * text.chars().count() as u64);
        match self.request_waiting(
            Request::TypeTextPaced {
                text: text.to_owned(),
                interval_ms,
            },
            wait,
        )? {
            Frame::Reply {
                payload: ReplyPayload::TextTyped { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("TypeTextPaced", &other))
            }
        }
    }
}
