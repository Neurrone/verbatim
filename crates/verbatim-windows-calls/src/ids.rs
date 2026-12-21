//! The names a recording gives its processes, threads, objects and pipes, each parsed
//! once from its text into a type that holds only a valid name. They are
//! here because a turn writes a pipe's lines (`api::Sends`).

use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};
use std::str::FromStr;

use serde::de::Deserializer;
use serde::{Deserialize, Serialize, Serializer};

pub use crate::object::{BadName, ObjectId, RefId, ThreadNo};
use crate::object::{as_text, from_text, number};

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

/// One process's log in one recording, named so that no two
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
/// alike by both ends: the child's log and the direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PipeId {
    /// The child at the pipe's other end from Core.
    pub child: LogId,
    /// Which way.
    pub dir: Dir,
}

/// A message's place on one direction of a pipe, counted from 1 by the
/// thread that writes it and by the thread that reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PipePlace {
    /// The pipe's direction.
    pub pipe: PipeId,
    /// The place.
    pub place: NonZeroU32,
}

/// The places of one direction of a pipe, counted from 1 by its one
/// writer or its one reader as each message is written or read.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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

    /// The count of `pipe` whose next message takes the place `next`.
    #[must_use]
    pub const fn from_next(pipe: PipeId, next: NonZeroU32) -> Self {
        Self { pipe, next }
    }

    /// Its pipe's direction.
    #[must_use]
    pub const fn pipe(&self) -> PipeId {
        self.pipe
    }

    /// The place the next message takes.
    #[must_use]
    pub const fn next(&self) -> NonZeroU32 {
        self.next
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

    /// A Core's or a reader's log names its process and its Core
    /// generation; the guardian's, which outlives every generation and
    /// names its process in its `process` line, names neither.
    #[test]
    fn a_log_names_its_process_and_generation_but_the_guardians() {
        let n = |n: u32| NonZeroU32::new(n).unwrap();
        let core = LogId::Core {
            pid: n(40),
            generation: n(2),
        };
        let reader = LogId::Reader {
            role: ReaderRole::Outpost,
            pid: n(41),
            generation: n(3),
            peer: NonZeroU64::MIN,
        };
        assert_eq!(
            [LogId::Guardian, core, reader].map(|log| (log.pid(), log.generation())),
            [
                (None, None),
                (Some(n(40)), Some(n(2))),
                (Some(n(41)), Some(n(3)))
            ]
        );
    }

    /// A pipe's messages are placed from 1, one after another, on that
    /// pipe.
    #[test]
    fn a_pipes_messages_are_placed_from_one_in_turn() {
        let pipe = PipeId {
            child: LogId::Guardian,
            dir: Dir::ToCore,
        };
        let mut places = Places::new(pipe);
        let given = [(); 3].map(|()| places.next_place());
        assert_eq!(
            given.map(|at| (at.pipe, at.place.get())),
            [(pipe, 1), (pipe, 2), (pipe, 3)]
        );
    }
}
