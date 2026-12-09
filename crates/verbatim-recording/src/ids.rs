//! The names a recording gives its processes, threads, objects and pipes
//! (`docs/design/recording.md`, sections 3.1, 3.3 and 6.1), each parsed
//! once from its text into a type that holds only a valid name.

use std::fmt;
use std::num::NonZeroU32;
use std::str::FromStr;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

/// What a process that writes a log is. The guardian and the recording
/// process write no log of segments: their files, `guardian.jsonl` and
/// `recorder.jsonl`, are no process's log (`docs/design/recording.md`,
/// section 6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// Core's process.
    Core,
    /// The focus listener.
    Listener,
    /// An outpost, the reader of one application.
    Outpost,
    /// An extension host.
    ExtensionHost,
    /// A synthesizer host.
    SynthHost,
}

impl Role {
    /// Every role, for parsing.
    const ALL: [Self; 5] = [
        Self::Core,
        Self::Listener,
        Self::Outpost,
        Self::ExtensionHost,
        Self::SynthHost,
    ];

    /// The role's name in a log's file name and its lines.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Listener => "listener",
            Self::Outpost => "outpost",
            Self::ExtensionHost => "extension_host",
            Self::SynthHost => "synth_host",
        }
    }
}

/// One process's log in one recording: its role, its process id and the
/// Core generation it belongs to (section 6.1). A process id names one
/// process while it lives; the generation and the role keep a later
/// process given the same id apart, which Windows reuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogId {
    /// What the process is.
    pub role: Role,
    /// Its process id.
    pub pid: NonZeroU32,
    /// The Core generation it belongs to, counted from 1.
    pub generation: NonZeroU32,
}

impl fmt::Display for LogId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}-{}", self.role.name(), self.pid, self.generation)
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
fn number<T>(text: &str, part: &str) -> Result<T, BadName>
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

impl FromStr for LogId {
    type Err = BadName;

    fn from_str(text: &str) -> Result<Self, BadName> {
        let bad = || BadName(text.to_owned());
        let mut parts = text.split('-');
        let (Some(role), Some(pid), Some(generation), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(bad());
        };
        let role = Role::ALL
            .into_iter()
            .find(|candidate| candidate.name() == role)
            .ok_or_else(bad)?;
        Ok(Self {
            role,
            pid: number(text, pid)?,
            generation: number(text, generation)?,
        })
    }
}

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

/// Which way a message goes on a child's pipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dir {
    /// From Core's process to the child.
    ToChild,
    /// From the child to Core's process.
    ToCore,
}

/// One direction of the pipe between Core's process and a child, named
/// alike by both ends: the child's log and the direction (section 3.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PipeId {
    /// The child at the pipe's other end from Core.
    pub child: LogId,
    /// Which way.
    pub dir: Dir,
}

/// A message's place on one direction of a pipe, counted from 1 by the
/// thread that writes it and by the thread that reads it (section 3.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PipePlace {
    /// The pipe's direction.
    pub pipe: PipeId,
    /// The place.
    pub place: NonZeroU32,
}

/// Serializes `value` as its text.
fn as_text<T: fmt::Display, S: Serializer>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

/// Deserializes a value from its text.
fn from_text<'de, T, D>(deserializer: D) -> Result<T, D::Error>
where
    T: FromStr<Err = BadName>,
    D: Deserializer<'de>,
{
    let text = String::deserialize(deserializer)?;
    text.parse().map_err(de::Error::custom)
}

impl Serialize for LogId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        as_text(self, serializer)
    }
}

impl<'de> Deserialize<'de> for LogId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        from_text(deserializer)
    }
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
    fn a_log_id_reads_back_from_its_text() {
        let id = LogId {
            role: Role::ExtensionHost,
            pid: NonZeroU32::new(4321).unwrap(),
            generation: NonZeroU32::new(2).unwrap(),
        };
        assert_eq!(id.to_string(), "extension_host-4321-2");
        assert_eq!("extension_host-4321-2".parse::<LogId>(), Ok(id));
    }

    #[test]
    fn a_malformed_log_id_is_refused() {
        for text in [
            "core-1",
            "core-0-1",
            "core-1-1-1",
            "shell-1-1",
            "core-x-1",
            "core-+1-1",
            "core-1-+1",
            "guardian-1-1",
        ] {
            assert!(text.parse::<LogId>().is_err(), "{text}");
        }
    }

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
