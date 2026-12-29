//! A value as the JSON text its own `Serialize` wrote: a call's answer in
//! a recording's `returned` line, and a hand-off's item in its lines; and a
//! message to another process, as its frame's body.

use std::io;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// A hand-off's item as the JSON text its own `Serialize` wrote, kept as
/// text so that a [`Utf16`](crate::utf16::Utf16) in it, with its unpaired surrogates, is written
/// and read back as it was, which a `serde_json::Value` refuses.
///
/// `serde_json` writes a float that is not finite as `null`, so an item's
/// type holds a float that can be NaN or infinite as [`F64Bits`](crate::raw::F64Bits).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Json(Box<RawValue>);

impl Json {
    /// `item`, written by its own `Serialize`.
    ///
    /// # Errors
    ///
    /// Its `Serialize` failed, such as a map whose keys are not strings.
    pub fn of<T: Serialize + ?Sized>(item: &T) -> Result<Self, serde_json::Error> {
        serde_json::value::to_raw_value(item).map(Self)
    }

    /// The JSON text `bytes`, such as a pipe message's frame body, checked
    /// as JSON but kept as it is.
    ///
    /// # Errors
    ///
    /// The bytes are not JSON.
    pub fn parse(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(bytes).map(Self)
    }

    /// The text.
    #[must_use]
    pub fn text(&self) -> &str {
        self.0.get()
    }
}

impl PartialEq for Json {
    fn eq(&self, other: &Self) -> bool {
        self.text() == other.text()
    }
}

/// The largest body of a message to another process: a terminal's output can
/// be megabytes; anything larger is a fault.
pub const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;

/// A message as the JSON its pipe's frame holds. The body that the live side
/// and the replay share makes it, so that one that cannot be made fails
/// alike in both, and no line need say so.
#[derive(Clone, Debug)]
pub struct Body(Vec<u8>);

impl Body {
    /// `message`, written by its own `Serialize`.
    ///
    /// # Errors
    ///
    /// Its `Serialize` failed, or it is larger than [`MAX_BODY_BYTES`].
    pub fn of<M: Serialize + ?Sized>(message: &M) -> io::Result<Self> {
        let body = serde_json::to_vec(message).map_err(io::Error::other)?;
        if body.len() > MAX_BODY_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "a message of {} bytes is larger than the {MAX_BODY_BYTES} a frame may take",
                    body.len()
                ),
            ));
        }
        Ok(Self(body))
    }

    /// Its bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}
