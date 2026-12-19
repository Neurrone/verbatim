//! An object's recording id and the thread number in it
//! (`books/dev/src/explanation/design/recording.md`, "What is recorded, and where"), and the parse of a
//! recording's names they share with the recording's other ids.

use std::fmt;
use std::num::NonZeroU32;
use std::str::FromStr;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

/// A process's own number for one of its threads, given in the order its
/// threads first record, counted from 1; never Windows' thread id, which
/// Windows reuses (section 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ThreadNo(pub NonZeroU32);

/// An object's recording id, `o<thread>.<n>`: given by the thread that
/// received the object from a call, from its own counter, so no id is
/// shared between threads (section 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId {
    /// The thread that received it.
    pub thread: ThreadNo,
    /// Its place in that thread's count, from 1.
    pub n: NonZeroU32,
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "o{}.{}", self.thread.0, self.n)
    }
}

impl FromStr for ObjectId {
    type Err = BadName;

    fn from_str(text: &str) -> Result<Self, BadName> {
        let bad = || BadName(text.to_owned());
        let (thread, n) = text
            .strip_prefix('o')
            .and_then(|rest| rest.split_once('.'))
            .ok_or_else(bad)?;
        Ok(Self {
            thread: ThreadNo(number(text, thread)?),
            n: number(text, n)?,
        })
    }
}

/// Why a name could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadName(pub String);

impl fmt::Display for BadName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} is not a recording's name of its kind", self.0)
    }
}

impl std::error::Error for BadName {}

/// The number `part` of the name `text` holds: decimal digits only, since
/// Rust's parse of a number also takes a leading `+`.
///
/// # Errors
///
/// [`BadName`] for a part that is not decimal digits or does not fit `T`.
pub fn number<T>(text: &str, part: &str) -> Result<T, BadName>
where
    T: FromStr,
    T::Err: fmt::Display,
{
    if !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(BadName(format!("{text} ({part}: not decimal digits)")));
    }
    part.parse()
        .map_err(|error| BadName(format!("{text} ({part}: {error})")))
}

/// Serializes `value` as its text.
///
/// # Errors
///
/// The serializer's own.
pub fn as_text<T: fmt::Display, S: Serializer>(
    value: &T,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

/// Deserializes a value from its text.
///
/// # Errors
///
/// The deserializer's own, or a text that is no name of `T`'s.
pub fn from_text<'de, T, D>(deserializer: D) -> Result<T, D::Error>
where
    T: FromStr<Err = BadName>,
    D: Deserializer<'de>,
{
    let text = String::deserialize(deserializer)?;
    text.parse().map_err(de::Error::custom)
}

impl Serialize for ObjectId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        as_text(self, serializer)
    }
}

impl<'de> Deserialize<'de> for ObjectId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        from_text(deserializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_id_reads_back_from_its_text() {
        let id: ObjectId = "o3.17".parse().unwrap();
        assert_eq!(id.thread.0.get(), 3);
        assert_eq!(id.n.get(), 17);
        assert_eq!(id.to_string(), "o3.17");
        for text in ["3.17", "o0.1", "o1.0", "o1", "o+1.1", "o1.+1"] {
            assert!(text.parse::<ObjectId>().is_err(), "{text}");
        }
    }
}
