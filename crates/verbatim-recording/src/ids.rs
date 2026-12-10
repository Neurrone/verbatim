//! The names a recording gives its processes, threads, objects and pipes
//! (`docs/design/recording.md`, sections 3.1, 3.3 and 6.1), each parsed
//! once from its text into a type that holds only a valid name.

use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};
use std::str::FromStr;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

/// What a reader is: the two processes Core's shell launches that read
/// applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReaderRole {
    /// The focus listener.
    Listener,
    /// An outpost, the reader of one application.
    Outpost,
}

impl ReaderRole {
    /// Every reader's role, for parsing.
    const ALL: [Self; 2] = [Self::Listener, Self::Outpost];

    /// The role's name in a log's file name and its lines.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Listener => "listener",
            Self::Outpost => "outpost",
        }
    }
}

/// One process's log in one recording (section 6.1), named so that no two
/// logs of a folder share a name: the guardian, one per folder; Core, one
/// per generation, which the guardian numbers; and a reader, which Core's
/// reducer numbers once per launch by its peer generation, since Windows
/// may give a later reader of one generation an ended reader's process id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogId {
    /// The guardian's log, written `guardian`.
    Guardian,
    /// A Core generation's, written `core-<pid>-<generation>`.
    Core {
        /// Its process id.
        pid: NonZeroU32,
        /// The guardian's count of the Core generations it started, from 1.
        generation: NonZeroU32,
    },
    /// A reader's, written `<role>-<pid>-<generation>-<peer>`.
    Reader {
        /// What reader it is.
        role: ReaderRole,
        /// Its process id.
        pid: NonZeroU32,
        /// The Core generation that launched it.
        generation: NonZeroU32,
        /// Its launch's peer generation, minted by Core's reducer.
        peer: NonZeroU64,
    },
}

impl LogId {
    /// The Core generation the log belongs to; none for the guardian's,
    /// which outlives every generation.
    #[must_use]
    pub fn generation(self) -> Option<NonZeroU32> {
        match self {
            Self::Guardian => None,
            Self::Core { generation, .. } | Self::Reader { generation, .. } => Some(generation),
        }
    }

    /// The process id its name holds; none for the guardian's, whose
    /// `process` line holds it.
    #[must_use]
    pub fn pid(self) -> Option<NonZeroU32> {
        match self {
            Self::Guardian => None,
            Self::Core { pid, .. } | Self::Reader { pid, .. } => Some(pid),
        }
    }
}

impl fmt::Display for LogId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Guardian => f.write_str("guardian"),
            Self::Core { pid, generation } => write!(f, "core-{pid}-{generation}"),
            Self::Reader {
                role,
                pid,
                generation,
                peer,
            } => write!(f, "{}-{pid}-{generation}-{peer}", role.name()),
        }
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
        let parts: Vec<&str> = text.split('-').collect();
        match parts.as_slice() {
            ["guardian"] => Ok(Self::Guardian),
            ["core", pid, generation] => Ok(Self::Core {
                pid: number(text, pid)?,
                generation: number(text, generation)?,
            }),
            [role, pid, generation, peer] => {
                let role = ReaderRole::ALL
                    .into_iter()
                    .find(|candidate| candidate.name() == *role)
                    .ok_or_else(bad)?;
                Ok(Self::Reader {
                    role,
                    pid: number(text, pid)?,
                    generation: number(text, generation)?,
                    peer: number(text, peer)?,
                })
            }
            [..] => Err(bad()),
        }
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

/// The places of one direction of a pipe, counted from 1 by its one
/// writer or its one reader as each message is written or read
/// (section 3.10).
#[derive(Debug)]
pub struct Places {
    pipe: PipeId,
    next: NonZeroU32,
}

impl Places {
    /// The count of `pipe`, before its first message.
    #[must_use]
    pub const fn new(pipe: PipeId) -> Self {
        Self {
            pipe,
            next: NonZeroU32::MIN,
        }
    }

    /// The next message's place.
    pub fn next_place(&mut self) -> PipePlace {
        let place = PipePlace {
            pipe: self.pipe,
            place: self.next,
        };
        self.next = self.next.saturating_add(1);
        place
    }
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
        let n = |n: u32| NonZeroU32::new(n).unwrap();
        for (id, text) in [
            (LogId::Guardian, "guardian"),
            (
                LogId::Core {
                    pid: n(4321),
                    generation: n(2),
                },
                "core-4321-2",
            ),
            (
                LogId::Reader {
                    role: ReaderRole::Outpost,
                    pid: n(812),
                    generation: n(1),
                    peer: NonZeroU64::new(3).unwrap(),
                },
                "outpost-812-1-3",
            ),
        ] {
            assert_eq!(id.to_string(), text);
            assert_eq!(text.parse::<LogId>(), Ok(id));
        }
    }

    /// Two readers of one generation given one process id are two logs,
    /// told apart by their peer generations.
    #[test]
    fn readers_with_one_pid_and_generation_have_two_names() {
        let n = |n: u32| NonZeroU32::new(n).unwrap();
        let reader = |peer| LogId::Reader {
            role: ReaderRole::Outpost,
            pid: n(812),
            generation: n(1),
            peer: NonZeroU64::new(peer).unwrap(),
        };
        assert_ne!(reader(1).to_string(), reader(2).to_string());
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
            "guardian-1",
            "listener-1-1",
            "outpost-1-1-0",
            "synth_host-1-1-1",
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
