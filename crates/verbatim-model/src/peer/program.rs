//! A program as every message names it: by its run, read once by the reader
//! that names it (`docs/design/protocol.md`, change 19).

use serde::{Deserialize, Serialize};

use super::ids::names_no_ids;
use crate::{Pid, WindowHandle};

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

/// An executable's name without its folder or extension, lower-cased, never
/// empty, as an application profile's trigger names a program.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Executable(String);

impl Executable {
    /// `name` lower-cased, `None` when it is empty.
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        (!name.is_empty()).then(|| Self(name.to_lowercase()))
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Executable {
    type Error = &'static str;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::new(&name).ok_or("an executable's name is never empty")
    }
}

impl From<Executable> for String {
    fn from(name: Executable) -> Self {
        name.0
    }
}

/// A program's name, as its reader read it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AppName {
    /// Its executable's.
    Read(Executable),
    /// None was read: its process is one Windows lets no one open, its name
    /// was empty, or the window it names was made by Core and not read.
    NotRead,
}

impl AppName {
    /// The name of the executable `identity`, `NotRead` for an empty one.
    #[must_use]
    pub fn of(identity: &str) -> Self {
        Executable::new(identity).map_or(Self::NotRead, Self::Read)
    }
}

/// A program as an answer names it: its key and its name, read together.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Program {
    /// Which run it is.
    pub key: ProcessKey,
    /// Its name, `NotRead` for an `Unopenable` key.
    pub name: AppName,
}

/// The process that serves a window, whose outpost a request on a node in it
/// is asked of: its owner, or for a console window its console host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ServedBy {
    /// This one.
    Process(ProcessKey),
    /// It cannot be read, as for a console whose client runs as another user,
    /// or one that has ended: no reader serves a request on the node.
    Unreadable,
}

impl ServedBy {
    /// The serving process's key, `None` when it cannot be read.
    #[must_use]
    pub const fn key(self) -> Option<ProcessKey> {
        match self {
            Self::Process(key) => Some(key),
            Self::Unreadable => None,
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

/// The nearest window of a node an answer read, with the facts a request on
/// the node names it by: the reader reads them from Windows, with no call
/// into the application.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    pub thread: u32,
    /// Whether the window is the desktop window (`GetDesktopWindow`), so
    /// the node is the desktop's own. Left out of the message when `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub desktop: bool,
}

names_no_ids!(NodeWindow);

/// A list with at least one item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<T>", into = "Vec<T>")]
pub struct NonEmpty<T: Clone>(Vec<T>);

impl<T: Clone> NonEmpty<T> {
    /// `items`, `None` when there are none.
    #[must_use]
    pub fn new(items: Vec<T>) -> Option<Self> {
        (!items.is_empty()).then_some(Self(items))
    }

    /// The items.
    #[must_use]
    pub fn items(&self) -> &[T] {
        &self.0
    }
}

impl<T: Clone> TryFrom<Vec<T>> for NonEmpty<T> {
    type Error = &'static str;

    fn try_from(items: Vec<T>) -> Result<Self, Self::Error> {
        Self::new(items).ok_or("the list is never empty")
    }
}

impl<T: Clone> From<NonEmpty<T>> for Vec<T> {
    fn from(list: NonEmpty<T>) -> Self {
        list.0
    }
}
