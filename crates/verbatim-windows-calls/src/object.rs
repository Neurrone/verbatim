//! An object's recording id, a reference's own number and the thread
//! number in both, and the parse of a recording's names they share with the
//! recording's other ids.

use std::fmt;
use std::num::NonZeroU32;
use std::str::FromStr;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

/// A process's own number for one of its threads, given in the order its
/// threads first record, counted from 1; never Windows' thread id, which
/// Windows reuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ThreadNo(pub NonZeroU32);

/// An object's recording id, `o<thread>.<n>`: given by the thread that
/// received the object from a call, from its own counter, so no id is
/// shared between threads. Every clone of the object keeps it, on whatever
/// thread, so every line names the object by it.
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
        let (thread, n) = counted(text, 'o')?;
        Ok(Self { thread, n })
    }
}

/// The number of one reference to an object, `r<thread>.<n>`, which only
/// its `copy` and `release` lines hold: from the same counter as
/// [`ObjectId`]'s, that of the thread that made the reference, so it is
/// unique in its log. An object's first reference takes the object's own
/// number, and each clone the next of the thread that clones.
///
/// It is no [`ObjectId`], so no call can name one:
///
/// ```compile_fail,E0308
/// use verbatim_windows_calls::api::ProcessCall;
/// use verbatim_windows_calls::object::{ObjectId, RefId};
/// fn named(object: ObjectId) -> ProcessCall {
///     ProcessCall::Created { process: RefId::first(object) }
/// }
/// ```
///
/// nor can it be compared with one:
///
/// ```compile_fail,E0308
/// use verbatim_windows_calls::object::{ObjectId, RefId};
/// fn same(object: ObjectId, reference: RefId) -> bool {
///     object == reference
/// }
/// ```
///
/// and it does not serialize, so no hand-off's or saved part's content can
/// hold one; its two lines write it as its text:
///
/// ```compile_fail,E0277
/// use verbatim_windows_calls::json::Json;
/// use verbatim_windows_calls::object::RefId;
/// fn content(reference: RefId) -> Json {
///     Json::of(&reference).unwrap()
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RefId {
    thread: ThreadNo,
    n: NonZeroU32,
}

impl RefId {
    /// The number of `object`'s first reference, the object's own.
    #[must_use]
    pub const fn first(object: ObjectId) -> Self {
        Self {
            thread: object.thread,
            n: object.n,
        }
    }

    /// The number of a clone made by `thread`, the `n`-th of its count.
    #[must_use]
    pub const fn copied(thread: ThreadNo, n: NonZeroU32) -> Self {
        Self { thread, n }
    }

    /// Its place in `thread`'s count; none when another thread gave it.
    #[must_use]
    pub fn given_by(self, thread: ThreadNo) -> Option<NonZeroU32> {
        (self.thread == thread).then_some(self.n)
    }
}

impl fmt::Display for RefId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "r{}.{}", self.thread.0, self.n)
    }
}

impl FromStr for RefId {
    type Err = BadName;

    fn from_str(text: &str) -> Result<Self, BadName> {
        let (thread, n) = counted(text, 'r')?;
        Ok(Self { thread, n })
    }
}

/// The thread and the place in its count that the name `text`,
/// `<prefix><thread>.<n>`, holds.
fn counted(text: &str, prefix: char) -> Result<(ThreadNo, NonZeroU32), BadName> {
    let (thread, n) = text
        .strip_prefix(prefix)
        .and_then(|rest| rest.split_once('.'))
        .ok_or_else(|| BadName(text.to_owned()))?;
    Ok((ThreadNo(number(text, thread)?), number(text, n)?))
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

    /// A reference's number reads back from its own text, never from an
    /// object's, nor an object's id from it.
    #[test]
    fn a_references_number_is_told_from_an_objects_id() {
        let object: ObjectId = "o3.17".parse().unwrap();
        let first = RefId::first(object);
        assert_eq!(first.to_string(), "r3.17");
        assert_eq!("r3.17".parse(), Ok(first));
        assert_eq!(first, RefId::copied(object.thread, object.n));
        assert!("o3.17".parse::<RefId>().is_err());
        assert!("r3.17".parse::<ObjectId>().is_err());
    }
}
