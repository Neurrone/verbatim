//! A field that must be there even when its value is none, in what another
//! process sends or in a recorded line: serde reads a missing `Option` field as
//! `None` unless the field names its own reader, so such a field names [`present`].

use serde::{Deserialize, Deserializer};

/// Reads an `Option` field that must be present, `null` being its none.
///
/// # Errors
///
/// The deserializer's error, which a missing field gives before this is
/// called.
pub fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}
