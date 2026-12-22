//! A line's JSON text: each kind's key and content, written after the line's
//! envelope, and read back straight from the text.

use std::fmt;
use std::num::NonZeroU32;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};

use super::{Header, HeaderLine, Kind, Line, Origin, VERSION};
use crate::ids::{LogId, ThreadNo};

impl Kind {
    /// The kind's full name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Process(_) => "process",
            Self::Thread(_) => "thread",
            Self::Call(_) => "call",
            Self::Answer(_) => "answer",
            Self::Release(_) => "release",
            Self::Send(_) => "send",
            Self::Take(_) => "take",
            Self::Receive(_) => "receive",
            Self::Clock(_) => "clock",
            Self::Panic(_) => "panic",
            Self::Gap(_) => "gap",
            Self::Stopped(_) => "stopped",
            Self::Cut(_) => "cut",
            Self::End(_) => "end",
            Self::Key(_) => "key",
            Self::Speech(_) => "speech",
            Self::Synth(_) => "synth",
            Self::Device(_) => "device",
            Self::Pass(_) => "pass",
            Self::Generation(_) => "generation",
            Self::Exit(_) => "exit",
            Self::Typed(_) => "typed",
            Self::Returned(_) => "returned",
            Self::Copy(_) => "copy",
            Self::Delivered(_) => "delivered",
            Self::Refused(_) => "refused",
            Self::Unwritten(_) => "unwritten",
            Self::Checkpoint(_) => "checkpoint",
            Self::Halt(_) => "halt",
            Self::Due(_) => "due",
            Self::Ended(_) => "ended",
            Self::Over(_) => "over",
        }
    }

    /// The kind's key in its line: short, since every line names one;
    /// the kind keeps its full
    /// name, [`Kind::name`], in the code and in a sealed recording.
    #[must_use]
    pub fn key(&self) -> &'static str {
        match self {
            Self::Process(_) => "pr",
            Self::Thread(_) => "th",
            Self::Call(_) => "call",
            Self::Answer(_) => "answer",
            Self::Release(_) => "rl",
            Self::Send(_) => "sd",
            Self::Take(_) => "tk",
            Self::Receive(_) => "rc",
            Self::Clock(_) => "ck",
            Self::Panic(_) => "pn",
            Self::Gap(_) => "gp",
            Self::Stopped(_) => "st",
            Self::Cut(_) => "ct",
            Self::End(_) => "en",
            Self::Key(_) => "ky",
            Self::Speech(_) => "sp",
            Self::Synth(_) => "sy",
            Self::Device(_) => "dv",
            Self::Pass(_) => "ps",
            Self::Generation(_) => "gn",
            Self::Exit(_) => "ex",
            Self::Typed(_) => "c",
            Self::Returned(_) => "a",
            Self::Copy(_) => "cp",
            Self::Delivered(_) => "cb",
            Self::Refused(_) => "rf",
            Self::Unwritten(_) => "uw",
            Self::Checkpoint(_) => "kp",
            Self::Halt(_) => "ha",
            Self::Due(_) => "du",
            Self::Ended(_) => "ed",
            Self::Over(_) => "ov",
        }
    }

    /// The kind's content as JSON.
    ///
    /// # Errors
    ///
    /// `serde_json` refused a value in it. No kind holds such a value: a
    /// float is written as its bits, a string from outside as its code
    /// units and a hand-off's item as the text it was given as, so this
    /// names a defect in a kind's `Serialize`.
    pub fn content(&self) -> Result<String, serde_json::Error> {
        match self {
            Self::Process(content) => serde_json::to_string(content),
            Self::Thread(content) => serde_json::to_string(content),
            Self::Call(content) => serde_json::to_string(content),
            Self::Answer(content) => serde_json::to_string(content),
            Self::Release(content) => serde_json::to_string(content),
            Self::Send(content) => serde_json::to_string(content),
            Self::Take(content) => serde_json::to_string(content),
            Self::Receive(content) => serde_json::to_string(content),
            Self::Clock(content) => serde_json::to_string(content),
            Self::Panic(content) => serde_json::to_string(content),
            Self::Gap(content) => serde_json::to_string(content),
            Self::Stopped(content) => serde_json::to_string(content),
            Self::Cut(content) => serde_json::to_string(content),
            Self::End(content) => serde_json::to_string(content),
            Self::Key(content) => serde_json::to_string(content),
            Self::Speech(content) | Self::Device(content) => serde_json::to_string(content),
            Self::Synth(content) => serde_json::to_string(content),
            Self::Pass(content) => serde_json::to_string(content),
            Self::Generation(content) => serde_json::to_string(content),
            Self::Exit(content) => serde_json::to_string(content),
            Self::Typed(content) => serde_json::to_string(content),
            Self::Returned(content) => serde_json::to_string(content),
            Self::Copy(content) => serde_json::to_string(content),
            Self::Delivered(content) => serde_json::to_string(content),
            Self::Refused(content) => serde_json::to_string(content),
            Self::Unwritten(content) => serde_json::to_string(content),
            Self::Checkpoint(content) => serde_json::to_string(content),
            Self::Halt(content) => serde_json::to_string(content),
            Self::Due(content) => serde_json::to_string(content),
            Self::Ended(content) => serde_json::to_string(content),
            Self::Over(content) => serde_json::to_string(content),
        }
    }
}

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

/// The key a line writes for the kind whose full name is `name`
/// ([`Kind::name`], [`Kind::key`]); none for a name no kind has.
#[must_use]
pub fn key_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "process" => "pr",
        "thread" => "th",
        "call" => "call",
        "answer" => "answer",
        "release" => "rl",
        "send" => "sd",
        "take" => "tk",
        "receive" => "rc",
        "clock" => "ck",
        "panic" => "pn",
        "gap" => "gp",
        "stopped" => "st",
        "cut" => "ct",
        "end" => "en",
        "key" => "ky",
        "speech" => "sp",
        "synth" => "sy",
        "device" => "dv",
        "pass" => "ps",
        "generation" => "gn",
        "exit" => "ex",
        "typed" => "c",
        "returned" => "a",
        "copy" => "cp",
        "delivered" => "cb",
        "refused" => "rf",
        "unwritten" => "uw",
        "checkpoint" => "kp",
        "halt" => "ha",
        "due" => "du",
        "ended" => "ed",
        "over" => "ov",
        _ => return None,
    })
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
                    let read = read_kind(name, &mut map)?;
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

/// The kind `name` names, read from the map's next value.
fn read_kind<'de, A: MapAccess<'de>>(name: &str, map: &mut A) -> Result<Kind, A::Error> {
    Ok(match name {
        "pr" => Kind::Process(map.next_value()?),
        "th" => Kind::Thread(map.next_value()?),
        "call" => Kind::Call(map.next_value()?),
        "answer" => Kind::Answer(map.next_value()?),
        "rl" => Kind::Release(map.next_value()?),
        "sd" => Kind::Send(map.next_value()?),
        "tk" => Kind::Take(map.next_value()?),
        "rc" => Kind::Receive(map.next_value()?),
        "ck" => Kind::Clock(map.next_value()?),
        "pn" => Kind::Panic(map.next_value()?),
        "gp" => Kind::Gap(map.next_value()?),
        "st" => Kind::Stopped(map.next_value()?),
        "ct" => Kind::Cut(map.next_value()?),
        "en" => Kind::End(map.next_value()?),
        "ky" => Kind::Key(map.next_value()?),
        "sp" => Kind::Speech(map.next_value()?),
        "sy" => Kind::Synth(map.next_value()?),
        "dv" => Kind::Device(map.next_value()?),
        "ps" => Kind::Pass(map.next_value()?),
        "gn" => Kind::Generation(map.next_value()?),
        "ex" => Kind::Exit(map.next_value()?),
        "c" => Kind::Typed(map.next_value()?),
        "a" => Kind::Returned(map.next_value()?),
        "cp" => Kind::Copy(map.next_value()?),
        "cb" => Kind::Delivered(map.next_value()?),
        "rf" => Kind::Refused(map.next_value()?),
        "uw" => Kind::Unwritten(map.next_value()?),
        "kp" => Kind::Checkpoint(map.next_value()?),
        "ha" => Kind::Halt(map.next_value()?),
        "du" => Kind::Due(map.next_value()?),
        "ed" => Kind::Ended(map.next_value()?),
        "ov" => Kind::Over(map.next_value()?),
        unknown => {
            return Err(de::Error::custom(format!(
                "{unknown:?} is no line kind of format version {VERSION}"
            )));
        }
    })
}
