//! A list that holds something.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

/// A list that is never empty; on the wire a list, whose empty form does not
/// decode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OneOrMore<T> {
    // Boxed, so that a matcher can hold matchers.
    first: Box<T>,
    rest: Vec<T>,
}

impl<T> OneOrMore<T> {
    /// The list, or `None` if there is nothing to hold.
    pub fn new(items: impl IntoIterator<Item = T>) -> Option<Self> {
        let mut items = items.into_iter();
        let first = Box::new(items.next()?);
        Some(Self {
            first,
            rest: items.collect(),
        })
    }

    /// The list of this alone.
    pub fn one(item: T) -> Self {
        Self {
            first: Box::new(item),
            rest: Vec::new(),
        }
    }

    /// Every item through `read`, which is given the others too after one
    /// fails.
    ///
    /// # Errors
    ///
    /// The first item's that failed.
    pub fn try_map<U, E>(self, mut read: impl FnMut(T) -> Result<U, E>) -> Result<OneOrMore<U>, E> {
        let first = read(*self.first);
        let rest: Vec<Result<U, E>> = self.rest.into_iter().map(read).collect();
        Ok(OneOrMore {
            first: Box::new(first?),
            rest: rest.into_iter().collect::<Result<_, E>>()?,
        })
    }

    /// The first of them.
    #[must_use]
    pub fn into_first(self) -> T {
        *self.first
    }

    /// Each of them: a list's in the file's order, and the facts of one table by
    /// their names' alphabetical order, since `toml` keeps no other.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        std::iter::once(&*self.first).chain(&self.rest)
    }
}

impl<T: Serialize> Serialize for OneOrMore<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for OneOrMore<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(Vec::deserialize(deserializer)?)
            .ok_or_else(|| D::Error::custom("an empty list where one item is required"))
    }
}
