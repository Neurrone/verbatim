//! A program as every message names it: by its run, read once by the reader
//! that names it.

use std::num::NonZeroUsize;

use serde::{Deserialize, Serialize};

use super::ids::{NamesIds, SeenRef, names_no_ids};
use verbatim_model::window::Same;
use verbatim_model::{Pid, ThreadId, WindowHandle};
use verbatim_rule_types::ProgramName;

/// One run of a process: its id and its creation time, which tells it from a
/// later process Windows gives the same id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ProcessRun {
    /// Its id.
    pub pid: Pid,
    /// When Windows says it was created, in Windows' own count.
    pub created: u64,
}

/// A program, as every message and record names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ProcessKey {
    /// One the reader could open.
    Run(ProcessRun),
    /// One Windows lets no one open: no creation time is read, and none is
    /// guessed. Two such runs of one id share the key.
    Unopenable(Pid),
}

impl ProcessKey {
    /// Its id.
    #[must_use]
    pub const fn pid(self) -> Pid {
        match self {
            Self::Run(run) => run.pid,
            Self::Unopenable(pid) => pid,
        }
    }

    /// Its run, `None` for one no one can open.
    #[must_use]
    pub const fn run(self) -> Option<ProcessRun> {
        match self {
            Self::Run(run) => Some(run),
            Self::Unopenable(_) => None,
        }
    }
}

/// A program's name, as its reader read it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AppName {
    /// Its executable's, as a rule and a profile's trigger name a program.
    Read(ProgramName),
    /// None was read: its process is one Windows lets no one open or had ended,
    /// its name is empty, Windows named no owner of its window, or that window was
    /// made by Core and not read.
    NotRead,
}

impl AppName {
    /// `name`, whatever its case, `NotRead` for an empty one.
    #[must_use]
    pub fn of(name: &str) -> Self {
        ProgramName::new(name).map_or(Self::NotRead, Self::Read)
    }

    /// The name, `None` for one not read.
    #[must_use]
    pub const fn read(&self) -> Option<&ProgramName> {
        match self {
            Self::Read(name) => Some(name),
            Self::NotRead => None,
        }
    }
}

/// A program as an answer names it: its key and its name, read together.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Program {
    /// Which run it is.
    pub key: ProcessKey,
    /// Its name, `NotRead` for an `Unopenable` key.
    pub name: AppName,
}

/// The process that serves a window, whose outpost a request on a node in it
/// is asked of: its owner, or for a console window its console host.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum ServedBy {
    /// This one.
    Process(ProcessKey),
    /// It cannot be read, as for a console whose client runs as another user,
    /// or one that has ended: no reader serves a request on the node.
    Unreadable,
    /// No program serves it: a window read as NVDA's plain `Window`, from
    /// Windows' facts alone, by the focus listener's plain slot, or by an
    /// outpost that could not fetch the window's own object.
    /// Whether it is the desktop's is its class's,
    /// `#32769`, which its read gives.
    Plain,
}

impl ServedBy {
    /// Whether two windows are served by one process: unknown when either
    /// cannot be read, since two unread processes may be two. Two windows
    /// no program serves are alike.
    #[must_use]
    pub fn same_process(self, other: Self) -> Same {
        match (self, other) {
            (Self::Process(one), Self::Process(other)) => {
                if one == other {
                    Same::Yes
                } else {
                    Same::No
                }
            }
            (Self::Plain, Self::Plain) => Same::Yes,
            (Self::Process(_), Self::Plain) | (Self::Plain, Self::Process(_)) => Same::No,
            (Self::Unreadable, Self::Process(_) | Self::Plain | Self::Unreadable)
            | (Self::Process(_) | Self::Plain, Self::Unreadable) => Same::Unknown,
        }
    }

    /// Whether `key`'s process serves it.
    #[must_use]
    pub fn is(self, key: ProcessKey) -> bool {
        match self {
            Self::Process(process) => process == key,
            Self::Unreadable | Self::Plain => false,
        }
    }

    /// Whether no program serves it.
    #[must_use]
    pub const fn is_plain(self) -> bool {
        match self {
            Self::Plain => true,
            Self::Process(_) | Self::Unreadable => false,
        }
    }
}

impl ServedBy {
    /// The serving process's key, `None` when it cannot be read or no
    /// program serves it.
    #[must_use]
    pub const fn key(self) -> Option<ProcessKey> {
        match self {
            Self::Process(key) => Some(key),
            Self::Unreadable | Self::Plain => None,
        }
    }
}

/// The program a window is of, as its reader read it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProgramOf {
    /// The process Windows names as the window's owner, which for a console
    /// window is its client, not its console host. Core names a program's
    /// profiles by it.
    Owner(Program),
    /// Windows names none, as for a window that has gone, or its owner had
    /// ended when it was read.
    Unreadable,
    /// It was not read: a window Core makes from a tell's facts, which only
    /// routes a request.
    NotRead,
}

impl ProgramOf {
    /// Its key, `None` for one that was not read, or that Windows names none of.
    #[must_use]
    pub const fn key(&self) -> Option<ProcessKey> {
        match self {
            Self::Owner(program) => Some(program.key),
            Self::Unreadable | Self::NotRead => None,
        }
    }

    /// Its name alone, for a message that has no use for its key: `NotRead` also for a
    /// program that was not read.
    #[must_use]
    pub fn into_name(self) -> AppName {
        match self {
            Self::Owner(program) => program.name,
            Self::Unreadable | Self::NotRead => AppName::NotRead,
        }
    }

    /// Its name, by which rules are narrowed to it: `None` for one that was not
    /// read, or has none.
    #[must_use]
    pub const fn name(&self) -> Option<&ProgramName> {
        match self {
            Self::Owner(program) => program.name.read(),
            Self::Unreadable | Self::NotRead => None,
        }
    }
}

/// The nearest window of a node an answer read, with the facts a request on
/// the node names it by: the reader reads them from Windows, with no call
/// into the application.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeWindow {
    /// The node's own window or its nearest ancestor's.
    pub handle: WindowHandle,
    /// Its top-level window (`GA_ROOT`).
    pub top_level: WindowHandle,
    /// The top of its owner chain (`GA_ROOTOWNER`).
    pub root_owner: WindowHandle,
    /// The process that serves it.
    pub process: ServedBy,
    /// The program it is of.
    pub program: ProgramOf,
    /// The thread Windows names as its owner, which keys its backend
    /// verdict.
    pub thread: ThreadId,
}

names_no_ids!(NodeWindow);

/// A list with at least one item. On the wire it is a list, whose empty form
/// does not decode.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<T>")]
pub struct NonEmpty<T> {
    first: T,
    rest: Vec<T>,
}

impl<T> NonEmpty<T> {
    /// `items`, `None` when there are none.
    #[must_use]
    pub fn new(items: Vec<T>) -> Option<Self> {
        let mut items = items.into_iter();
        let first = items.next()?;
        Some(Self {
            first,
            rest: items.collect(),
        })
    }

    /// `first`, then `rest`.
    #[must_use]
    pub fn of(first: T, rest: impl IntoIterator<Item = T>) -> Self {
        Self {
            first,
            rest: rest.into_iter().collect(),
        }
    }

    /// The one item of a list of one.
    #[must_use]
    pub const fn one(first: T) -> Self {
        Self {
            first,
            rest: Vec::new(),
        }
    }

    /// The first item.
    #[must_use]
    pub const fn first(&self) -> &T {
        &self.first
    }

    /// The items, in order.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        std::iter::once(&self.first).chain(&self.rest)
    }

    /// The last item.
    #[must_use]
    pub fn last(&self) -> &T {
        self.rest.last().unwrap_or(&self.first)
    }

    /// The last item, taken.
    #[must_use]
    pub fn into_last(mut self) -> T {
        self.rest.pop().unwrap_or(self.first)
    }

    /// Each item as `map` gives it, or the first failure.
    ///
    /// # Errors
    ///
    /// What `map` fails with.
    pub fn try_map<U, E>(self, mut map: impl FnMut(T) -> Result<U, E>) -> Result<NonEmpty<U>, E> {
        Ok(NonEmpty {
            first: map(self.first)?,
            rest: self.rest.into_iter().map(map).collect::<Result<_, _>>()?,
        })
    }

    /// Each item mapped by `map`, in order.
    pub fn map<U>(self, mut map: impl FnMut(T) -> U) -> NonEmpty<U> {
        NonEmpty {
            first: map(self.first),
            rest: self.rest.into_iter().map(map).collect(),
        }
    }

    /// The items, in order, to change.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        std::iter::once(&mut self.first).chain(&mut self.rest)
    }

    /// How many items it has, at least 1.
    #[must_use]
    pub fn len(&self) -> NonZeroUsize {
        NonZeroUsize::MIN.saturating_add(self.rest.len())
    }
}

impl<T> TryFrom<Vec<T>> for NonEmpty<T> {
    type Error = &'static str;

    fn try_from(items: Vec<T>) -> Result<Self, Self::Error> {
        Self::new(items).ok_or("the list is never empty")
    }
}

impl<T> From<NonEmpty<T>> for Vec<T> {
    fn from(list: NonEmpty<T>) -> Self {
        let mut items = Vec::with_capacity(list.rest.len().saturating_add(1));
        items.push(list.first);
        items.extend(list.rest);
        items
    }
}

impl<T: Serialize> Serialize for NonEmpty<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<T: NamesIds> NamesIds for NonEmpty<T> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        self.first.names_ids(seen);
        self.rest.names_ids(seen);
    }
}

names_no_ids!(ThreadId);
