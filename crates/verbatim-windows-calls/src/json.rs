//! A value as the JSON text its own `Serialize` wrote: a call's answer in
//! a recording's `returned` line, and a hand-off's item in its lines
//! (`books/dev/src/explanation/design/recording.md`, "The format").

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// A hand-off's item as the JSON text its own `Serialize` wrote, kept as
/// text so that a [`Utf16`] in it, with its unpaired surrogates, is written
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
