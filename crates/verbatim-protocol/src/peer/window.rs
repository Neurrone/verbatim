//! The window a tell is judged by, with the facts the acceptance test reads
//! (`eventHandler.py` 481 to 599), each miss a variant of
//! its own: Windows' null handle and an empty class are parsed once, at the
//! reader, into `None`.

use serde::{Deserialize, Serialize};

use super::failure::NoAnswer;
use verbatim_model::ThreadId;
use verbatim_model::WindowHandle;
use verbatim_model::class::Class;
use verbatim_model::objects::WindowRelation;
use verbatim_model::window::ServingProcess;

/// The facts about the window a tell is judged by, gathered by the reader
/// with calls that cannot hang as it places the tell. No relation is held
/// without the window it relates to.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WindowFacts {
    /// The window itself.
    pub window: Facet,
    /// Its parent, `None` when it has none, or its parent has gone.
    pub parent: Option<ParentWindow>,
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

/// What the rules of extensions tell a window's parent apart by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentWindow {
    /// Its class.
    pub class: Class,
    /// Its control id, 0 for a window with none.
    pub control_id: i32,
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
    /// Its control id, by `GetDlgCtrlID`: 0 for a window with none.
    pub control_id: i32,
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
    pub window_is: WindowRelation,
    /// How the window's root owner stands to it.
    pub root_owner_is: WindowRelation,
    /// Whether the window's root owner is the foreground window's.
    pub same_root_owner: bool,
}

/// The foreground thread's active window, and how a window stands to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Active {
    /// The active window.
    pub window: WindowHandle,
    /// How the window stands to it.
    pub window_is: WindowRelation,
}

/// The window a tell is judged by, parsed at the boundary: found with its
/// facts, `Ok(None)` when the walk found no window, or why the walk has no
/// answer. For a UI Automation event it is the nearest window the check's
/// walk found; for a `WinEvent`, the event's window, which the listener
/// makes the desktop window when the event names none.
pub type TellWindow = Result<Option<Box<WindowFacts>>, NoAnswer>;
