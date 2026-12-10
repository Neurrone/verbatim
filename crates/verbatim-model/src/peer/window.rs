//! The window a tell is judged by, with the facts the acceptance test reads
//! (`docs/nvda/events.md`, "Acceptance filtering"), each miss a variant of
//! its own: Windows' null handle and an empty class are parsed once, at the
//! reader, into `None`.

use serde::{Deserialize, Serialize};

use super::Relation;
use super::failure::NoAnswer;
use super::program::ThreadId;
use crate::{Pid, WindowHandle};

/// The facts about the window a tell is judged by, gathered by the reader
/// with calls that cannot hang as it places the tell. No relation is held
/// without the window it relates to.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WindowFacts {
    /// The window itself.
    pub window: Facet,
    /// Its parent's class, `None` when it has no parent, or its parent has
    /// gone.
    pub parent_class: Option<Class>,
    /// Its top-level window.
    pub root: Facet,
    /// The top of its owner chain.
    pub root_owner: Facet,
    /// Which of it and its top-level window are topmost.
    pub topmost: Topmost,
    /// The system's foreground window, live, and how the window stands to
    /// it; `None` when Windows names no foreground window.
    pub foreground: Option<InFront>,
    /// The foreground thread's active window, and how the window stands to
    /// it; `None` when it has none.
    pub active: Option<Active>,
    /// Whether the window is the desktop window.
    pub desktop: bool,
}

/// One window of the facts.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Facet {
    /// The window.
    pub handle: WindowHandle,
    /// Its class.
    pub class: Class,
    /// The process that serves it, a console window's being its console
    /// host.
    pub process: ServingProcess,
    /// The thread that owns it.
    pub thread: ThreadId,
}

/// The process that serves a window that is there, as Windows' reads
/// name it. It cannot be compared, since an unread console host is no
/// process the same as another: [`Self::same_process`] is the one rule.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum ServingProcess {
    /// This process serves it.
    Process(Pid),
    /// A console window whose console host could not be read from its
    /// client: never the client, which would then connect into the host.
    UnreadConsole,
}

impl ServingProcess {
    /// Whether `self` and `other` name the same process: unknown when
    /// either is an unread console host.
    #[must_use]
    pub const fn same_process(self, other: Self) -> Same {
        match (self, other) {
            (Self::Process(one), Self::Process(another)) => {
                if one.0 == another.0 {
                    Same::Yes
                } else {
                    Same::No
                }
            }
            (Self::UnreadConsole, Self::Process(_) | Self::UnreadConsole)
            | (Self::Process(_), Self::UnreadConsole) => Same::Unknown,
        }
    }
}

/// Whether two reads name the same thing, when either may be a miss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Same {
    /// Both were read, and they name the same.
    Yes,
    /// Both were read, and they differ.
    No,
    /// One or both could not be read, so it is not known.
    Unknown,
}

/// A window's class, parsed at the reader: Windows' empty name, or a read
/// that failed, is `Unnamed`, never an empty string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Class {
    /// The class of this name.
    Named(NonEmptyString),
    /// Windows gave no name.
    Unnamed,
}

impl Class {
    /// The class Windows names `name`, `Unnamed` when it is empty.
    #[must_use]
    pub fn of(name: impl Into<String>) -> Self {
        NonEmptyString::new(name.into()).map_or(Self::Unnamed, Self::Named)
    }

    /// Its name, `None` when it has none.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Named(name) => Some(name.as_str()),
            Self::Unnamed => None,
        }
    }

    /// Whether its name is `name`.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        self.name() == Some(name)
    }
}

/// A string that is never empty; on the wire a string, whose empty form
/// does not decode.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NonEmptyString(String);

impl NonEmptyString {
    /// `text`, `None` when it is empty.
    #[must_use]
    pub fn new(text: String) -> Option<Self> {
        (!text.is_empty()).then_some(Self(text))
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for NonEmptyString {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(text).ok_or("an empty string where one is required")
    }
}

impl From<NonEmptyString> for String {
    fn from(text: NonEmptyString) -> Self {
        text.0
    }
}

/// Which of a window and its top-level window are topmost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Topmost {
    /// Neither.
    Neither,
    /// The window, and not its top-level window.
    Window,
    /// Its top-level window, and not the window.
    Root,
    /// Both.
    Both,
}

impl Topmost {
    /// From whether the window and its top-level window are each topmost.
    #[must_use]
    pub const fn of(window: bool, root: bool) -> Self {
        match (window, root) {
            (false, false) => Self::Neither,
            (true, false) => Self::Window,
            (false, true) => Self::Root,
            (true, true) => Self::Both,
        }
    }
}

/// The foreground window, and how a window stands to it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InFront {
    /// The foreground window.
    pub window: WindowHandle,
    /// Its class.
    pub class: Class,
    /// The process that serves it.
    pub process: ServingProcess,
    /// How the window stands to it.
    pub window_is: Relation,
    /// How the window's root owner stands to it.
    pub root_owner_is: Relation,
    /// Whether the window's root owner is the foreground window's.
    pub same_root_owner: bool,
}

/// The foreground thread's active window, and how a window stands to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Active {
    /// The active window.
    pub window: WindowHandle,
    /// How the window stands to it.
    pub window_is: Relation,
}

/// The window a tell is judged by, parsed at the boundary: found with its
/// facts, `Ok(None)` when the walk found no window, or why the walk has no
/// answer. For a UI Automation event it is the nearest window the check's
/// walk found; for a `WinEvent`, the event's window, which the listener
/// makes the desktop window when the event names none.
pub type TellWindow = Result<Option<Box<WindowFacts>>, NoAnswer>;
