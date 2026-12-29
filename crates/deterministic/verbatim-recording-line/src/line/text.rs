//! A line's JSON text: its kind's key and content, written after the line's
//! envelope, and read back straight from the text.

use std::fmt;
use std::num::NonZeroU32;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};

use super::{Header, HeaderLine, Kind, Line, Origin};
use crate::ids::{LogId, ThreadNo};

/// A line's text, newline included, from its envelope and its kind's
/// `name` and `content`: the one function every writer uses, so a log and
/// a sealed recording write lines alike.
#[must_use]
pub fn assemble(p: LogId, th: Origin, t: u64, key: &str, content: &str) -> String {
    String::from_utf8_lossy(Untimed::new(p, th, key, content).at(t)).into_owned()
}

/// The most digits a time has.
const DIGITS: usize = 20;

/// A line's text, all but its time, which a recorder makes before it takes its
/// lock: under the lock, [`Self::at`] allocates nothing and copies no content.
#[derive(Debug)]
pub struct Untimed {
    /// What comes before the time; room for it once more and for the time's
    /// digits; then what comes after the time.
    bytes: Vec<u8>,
    /// The bytes before the time.
    head: usize,
    /// Where the time ends.
    end: usize,
}

impl Untimed {
    /// The line of an envelope and its kind's `key` and `content`.
    #[must_use]
    pub fn new(p: LogId, th: Origin, key: &str, content: &str) -> Self {
        let head = match th {
            Origin::Thread(number) => format!("{{\"p\":\"{p}\",\"h\":{},\"t\":", number.0),
            Origin::Finalizer => format!("{{\"p\":\"{p}\",\"h\":\"finalizer\",\"t\":"),
        };
        let end = head.len().saturating_mul(2).saturating_add(DIGITS);
        let after = [",\"", key, "\":", content, "}\n"];
        let len = after.iter().map(|part| part.len()).sum::<usize>();
        let mut bytes = Vec::with_capacity(end.saturating_add(len));
        bytes.extend_from_slice(head.as_bytes());
        bytes.resize(end, 0);
        for part in after {
            bytes.extend_from_slice(part.as_bytes());
        }
        let head = head.len();
        Self { bytes, head, end }
    }

    /// The line's text, newline included, at the time `t`.
    pub fn at(&mut self, t: u64) -> &[u8] {
        let (mut from, mut left) = (self.end, t);
        loop {
            from = from.saturating_sub(1);
            if let Some(byte) = self.bytes.get_mut(from) {
                *byte = b'0' | (left % 10).to_le_bytes()[0];
            }
            left /= 10;
            if left == 0 {
                break;
            }
        }
        from = from.saturating_sub(self.head);
        self.bytes.copy_within(..self.head, from);
        self.bytes.get(from..).unwrap_or_default()
    }
}

impl Line {
    /// The line's text, newline included.
    ///
    /// # Errors
    ///
    /// Its content cannot be written as JSON.
    pub fn text(&self) -> Result<String, serde_json::Error> {
        Ok(assemble(
            self.p,
            self.th,
            self.t,
            self.kind.key(),
            &self.kind.content()?,
        ))
    }
}

/// The header's text, newline included.
///
/// # Errors
///
/// It cannot be written as JSON.
pub fn header_text(header: &Header) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string(&HeaderLine {
        header: header.clone(),
    })?;
    text.push('\n');
    Ok(text)
}

/// `th` as it is written: a thread's number, or `"finalizer"`.
#[derive(Deserialize)]
#[serde(untagged)]
enum OriginText {
    /// A thread's number.
    Thread(NonZeroU32),
    /// The finalizing's name.
    Name(String),
}

impl<'de> Deserialize<'de> for Line {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(LineVisitor)
    }
}

/// Reads a line's envelope and its one kind.
struct LineVisitor;

impl<'de> Visitor<'de> for LineVisitor {
    type Value = Line;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a recording's line")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Line, A::Error> {
        let mut p = None;
        let mut th = None;
        let mut t = None;
        let mut kind = None;
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "p" => set(&mut p, map.next_value()?, "p")?,
                "h" => {
                    let origin = match map.next_value::<OriginText>()? {
                        OriginText::Thread(number) => Origin::Thread(ThreadNo(number)),
                        OriginText::Name(name) if name == "finalizer" => Origin::Finalizer,
                        OriginText::Name(name) => {
                            return Err(de::Error::custom(format!(
                                "`h` is {name:?}, neither a thread's number nor \"finalizer\""
                            )));
                        }
                    };
                    set(&mut th, origin, "h")?;
                }
                "t" => set(&mut t, map.next_value()?, "t")?,
                name => {
                    let read = Kind::keyed(name, &mut map)?;
                    set(&mut kind, read, "a kind")?;
                }
            }
        }
        Ok(Line {
            p: p.ok_or_else(|| de::Error::missing_field("p"))?,
            th: th.ok_or_else(|| de::Error::missing_field("h"))?,
            t: t.ok_or_else(|| de::Error::missing_field("t"))?,
            kind: kind.ok_or_else(|| de::Error::custom("a line names no kind"))?,
        })
    }
}

/// Fills `slot` with `value` once; a second time is an error.
fn set<T, E: de::Error>(slot: &mut Option<T>, value: T, what: &str) -> Result<(), E> {
    if slot.replace(value).is_some() {
        return Err(E::custom(format!("a line holds {what} twice")));
    }
    Ok(())
}
