//! A large value a recording keeps once, by its hash, in its folder's blob
//! store, never in a line (`docs/design/recording.md`, section 6.6): a
//! file's bytes today. A line names a blob by its [`Hash`]; the live run
//! holds its bytes with what the recorder made of them, a [`Kept`]; and a
//! replay holds the bytes the store gave back.

use std::fmt;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

/// A blob's name: the SHA-256 of its bytes, written as 64 lowercase
/// hexadecimal digits, which is also its store file's name.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hash([u8; 32]);

impl Hash {
    /// The hash whose digest is `digest`.
    #[must_use]
    pub const fn new(digest: [u8; 32]) -> Self {
        Self(digest)
    }

    /// Its digest.
    #[must_use]
    pub const fn digest(&self) -> &[u8; 32] {
        &self.0
    }

    /// The hash `text` names: none unless it is 64 lowercase hexadecimal
    /// digits, so that a store file's name has one spelling.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (pairs, []) = text.as_bytes().as_chunks::<2>() else {
            return None;
        };
        if pairs.len() != 32 {
            return None;
        }
        let mut digest = [0_u8; 32];
        for (byte, [high, low]) in digest.iter_mut().zip(pairs) {
            *byte = digit(*high)?.checked_mul(16)?.checked_add(digit(*low)?)?;
        }
        Some(Self(digest))
    }
}

/// The value of one lowercase hexadecimal digit.
const fn digit(character: u8) -> Option<u8> {
    match character {
        b'0'..=b'9' => character.checked_sub(b'0'),
        b'a'..=b'f' => match character.checked_sub(b'a') {
            Some(value) => value.checked_add(10),
            None => None,
        },
        _ => None,
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hash({self})")
    }
}

impl Serialize for Hash {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Hash {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| {
            de::Error::custom(format!(
                "{text:?} is no blob's hash, 64 lowercase hexadecimal digits"
            ))
        })
    }
}

/// What the recorder made of a blob: stored under its hash, or not
/// stored, since its process does not record or its recording stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlobRef {
    /// Not stored: no line can name it.
    Off,
    /// Stored, its store file whole under this name.
    Stored(Hash),
}

/// A blob as a recorded API answers it: the live bytes, and what the
/// recorder made of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    bytes: Vec<u8>,
    stored: BlobRef,
}

impl Kept {
    /// `bytes`, which the recorder made `stored`. Only the API module makes
    /// one, from the recorder's store.
    pub(crate) const fn new(bytes: Vec<u8>, stored: BlobRef) -> Self {
        Self { bytes, stored }
    }

    /// The bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// What the recorder made of them.
    #[must_use]
    pub const fn stored(&self) -> BlobRef {
        self.stored
    }

    /// The bytes, taken.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

impl AsRef<[u8]> for Kept {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::Hash;

    /// A hash is written as its 64 digits and read back as itself; any
    /// other spelling, upper case, short or not hexadecimal, is refused.
    #[test]
    fn a_hash_reads_back_only_in_its_one_spelling() {
        let mut digest = [0_u8; 32];
        digest[0] = 0xab;
        digest[31] = 0x09;
        let hash = Hash::new(digest);
        let text = hash.to_string();
        assert_eq!(text.len(), 64);
        assert!(text.starts_with("ab00") && text.ends_with("0009"), "{text}");
        assert_eq!(Hash::parse(&text), Some(hash));
        let json = serde_json::to_string(&hash).unwrap();
        assert_eq!(serde_json::from_str::<Hash>(&json).unwrap(), hash);
        assert_eq!(Hash::parse(&text.to_uppercase()), None);
        let short: String = text.chars().take(62).collect();
        assert_eq!(Hash::parse(&short), None);
        let odd: String = text.chars().take(63).chain(['g']).collect();
        assert_eq!(Hash::parse(&odd), None);
        let long = format!("{text}0");
        assert_eq!(Hash::parse(&long), None);
        assert!(serde_json::from_str::<Hash>("\"ab\"").is_err());
    }
}
